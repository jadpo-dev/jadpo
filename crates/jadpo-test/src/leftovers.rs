//! What runs leave on a server that outlives them, the one
//! `JADPO_TEST_DATABASE_URL` names (docs/compiler-runtime.md §2.7): the
//! templates and emptied copies later runs start from, a failed test's
//! database that was kept, and what a run that was stopped never cleaned
//! up. Each is dropped once it is old: a template or an emptied copy a day
//! after its last use, since either is made again in moments, and anything
//! else after a week. Many runs in a day leave thousands before the first
//! is a day old, so only so many spares stay however new they are, those
//! used last.
//!
//! A database's age is in its name ([`crate::postgres::process_tag`]). A
//! template's name is the digest of its migrations instead, so each process
//! that uses one says when in the database's comment. One process at a time
//! sweeps, in the background, so no test waits for it, and one that ends
//! first leaves the rest for the next.

use std::sync::{Arc, Once};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use jadpo_runtime::{Database, SqlValue};

use crate::postgres::{ADMIN_DATABASE, Server, tagged_at};

/// How long a template or an emptied copy stays unused, in seconds.
const SPARE_FOR: u64 = 24 * 60 * 60;

/// How many emptied copies stay, and how many templates: about 2 GB of
/// each.
const SPARES: usize = 256;

/// How long a sweep spends on spares beyond [`SPARES`]: each drop waits for
/// a checkpoint, half a second on a busy server, and the others wait their
/// turn meanwhile.
const CROWD_FOR: Duration = Duration::from_secs(5);

/// How long a template stays however many there are, in seconds: a process
/// may still copy one it used within [`STAMPED_FOR`].
const COPIED_FOR: u64 = 2 * STAMPED_FOR;

/// How long anything else stays, in seconds.
const LEFT_FOR: u64 = 7 * SPARE_FOR;

/// How long a process trusts that a template it used is still there, in
/// seconds: far less than [`SPARE_FOR`].
pub(crate) const STAMPED_FOR: u64 = 60 * 60;

/// How many templates a sweep dates in one go: a few, since none can be
/// copied until they all are.
const STAMPED_AT_ONCE: usize = 32;

/// How a template's comment starts, before when it was last used in seconds
/// since 1970.
const LAST_USED: &str = "a jadpo test template, last used ";

/// The lock a sweep holds, so processes sharing a server take turns: the
/// bytes of `jadpo-db`.
const LOCK: i64 = i64::from_be_bytes(*b"jadpo-db");

/// What a sweep does with a database.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Keep,
    Drop,
    /// A template whose last use nobody wrote down, as an older Jadpo made
    /// them: it counts from now.
    Stamp,
}

/// When the template whose comment is `comment` was last used.
fn used_at(comment: Option<&str>) -> Option<u64> {
    comment
        .and_then(|comment| comment.strip_prefix(LAST_USED))
        .and_then(|at| at.parse().ok())
}

/// What to do at `now` with the database called `name`, whose comment is
/// `comment`.
fn verdict(name: &str, comment: Option<&str>, now: u64) -> Verdict {
    let (since, keep_for) = if name.starts_with("jadpo_tpl_") {
        match used_at(comment) {
            Some(at) => (at, SPARE_FOR),
            None => return Verdict::Stamp,
        }
    } else {
        match tagged_at(name) {
            Some(at) if name.starts_with("jadpo_free_") => (at, SPARE_FOR),
            Some(at) => (at, LEFT_FOR),
            None => return Verdict::Keep,
        }
    };
    if now.saturating_sub(since) > keep_for {
        Verdict::Drop
    } else {
        Verdict::Keep
    }
}

/// The spares among `kept`, databases' names and comments, that go at `now`
/// because there are more than [`SPARES`] of their kind, longest unused
/// first.
fn crowded(kept: &[(String, String)], now: u64) -> Vec<&str> {
    let mut copies = Vec::new();
    let mut templates = Vec::new();
    for (name, comment) in kept {
        if name.starts_with("jadpo_free_") {
            copies.extend(tagged_at(name).map(|at| (at, name.as_str())));
        } else if name.starts_with("jadpo_tpl_") {
            templates.extend(used_at(Some(comment)).map(|at| (at, name.as_str())));
        }
    }
    let mut out = Vec::new();
    for (mut spares, stays_for) in [(copies, 0), (templates, COPIED_FOR)] {
        spares.sort_unstable();
        let extra = spares.len().saturating_sub(SPARES);
        out.extend(
            spares
                .into_iter()
                .take(extra)
                .filter(|(at, _)| now.saturating_sub(*at) >= stays_for)
                .map(|(_, name)| name),
        );
    }
    out
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or_default()
}

/// Says that `template` is used now, on a server that outlives the process.
/// A server that refuses leaves it as it was.
pub(crate) fn stamp(server: &Server, template: &str) {
    if server.outlives_the_process() {
        let _ = server.admin(&stamped(template, now()));
    }
}

/// The statement saying that `template` was used at `at`.
fn stamped(template: &str, at: u64) -> String {
    format!("COMMENT ON DATABASE \"{template}\" IS '{LAST_USED}{at}'")
}

/// Starts [`sweep`] in the background, once per process, when the server
/// outlives it.
pub(crate) fn sweep_once(server: &Arc<Server>) {
    static STARTED: Once = Once::new();
    if server.outlives_the_process() {
        STARTED.call_once(|| {
            let server = Arc::clone(server);
            let _ = std::thread::Builder::new()
                .name("jadpo-test-leftovers".into())
                .spawn(move || sweep(&server));
        });
    }
}

/// Drops the databases runs left on `server` that are old, or spares beyond
/// how many stay, and that nobody is connected to, unless another process is doing so. What can't be dropped is left.
/// A server's own workers don't count: TimescaleDB can have one in a
/// database, and stops it for the drop.
pub fn sweep(server: &Server) {
    let Ok(runtime) = jadpo_host_native::Runtime::new() else {
        return;
    };
    let Ok(store) = jadpo_host_native::postgres(&server.url(ADMIN_DATABASE)) else {
        return;
    };
    runtime.block_on(async {
        // Open until the sweep ends, since the lock goes with it.
        let Ok(mut turn) = store.begin().await else {
            return;
        };
        let taken = turn
            .query(
                "SELECT pg_try_advisory_xact_lock($1)",
                &[SqlValue::Int8(LOCK)],
            )
            .await;
        if !matches!(
            taken.as_deref(),
            Ok([row]) if matches!(row.as_slice(), [SqlValue::Bool(true)])
        ) {
            let _ = turn.rollback().await;
            return;
        }
        let Ok(found) = turn
            .query(
                "SELECT d.datname::text, coalesce(shobj_description(d.oid, 'pg_database'), '') \
                 FROM pg_database d WHERE starts_with(d.datname, 'jadpo_') \
                 AND NOT EXISTS (SELECT 1 FROM pg_stat_activity a WHERE a.datid = d.oid \
                 AND coalesce(a.backend_type, 'client backend') = 'client backend')",
                &[],
            )
            .await
        else {
            return;
        };
        let mut undated = Vec::new();
        let mut kept = Vec::new();
        for row in found {
            let [SqlValue::Text(name), SqlValue::Text(comment)] = row.as_slice() else {
                continue;
            };
            match verdict(name, Some(comment), now()) {
                Verdict::Keep => kept.push((name.clone(), comment.clone())),
                // Without `FORCE`: one somebody has connected to since is
                // refused, and stays.
                Verdict::Drop => {
                    let _ = server.admin(&format!("DROP DATABASE IF EXISTS \"{name}\""));
                }
                Verdict::Stamp => undated.push(stamped(name, now())),
            }
        }
        // A server an older Jadpo used can have hundreds, and the others
        // wait their turn meanwhile, so many go together; one dropped
        // since leaves its few for the next sweep.
        for batch in undated.chunks(STAMPED_AT_ONCE) {
            let _ = server.admin(&batch.join(";\n"));
        }
        let until = Instant::now() + CROWD_FOR;
        for name in crowded(&kept, now()) {
            if Instant::now() > until {
                break;
            }
            let _ = server.admin(&format!("DROP DATABASE IF EXISTS \"{name}\""));
        }
        let _ = turn.rollback().await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 0x6950_0000;

    fn named(kind: &str, age: u64) -> String {
        format!("jadpo_{kind}_{:08x}0a1b2c3d_4", NOW - age)
    }

    #[test]
    fn spares_go_after_a_day_and_the_rest_after_a_week() {
        let hour = 60 * 60;
        let day = 24 * hour;
        for (name, expected) in [
            (
                named("free_b489b64a3cd0_jadpo_left", 23 * hour),
                Verdict::Keep,
            ),
            (
                named("free_b489b64a3cd0_jadpo_left", 25 * hour),
                Verdict::Drop,
            ),
            (named("test", 6 * day), Verdict::Keep),
            (named("test", 8 * day), Verdict::Drop),
            (named("build", 8 * day), Verdict::Drop),
            // Named by an older Jadpo, or by somebody else.
            ("jadpo_test_077b7a40b8_28".to_string(), Verdict::Keep),
            ("jadpo_production".to_string(), Verdict::Keep),
        ] {
            assert_eq!(verdict(&name, None, NOW), expected, "{name}");
        }
    }

    #[test]
    fn a_template_goes_a_day_after_its_last_use() {
        let name = "jadpo_tpl_main_1cc2c53c8da773e5";
        let used = |ago: u64| format!("{LAST_USED}{}", NOW - ago);
        assert_eq!(verdict(name, Some(&used(60)), NOW), Verdict::Keep);
        assert_eq!(verdict(name, Some(&used(90_000)), NOW), Verdict::Drop);
        assert_eq!(verdict(name, Some(""), NOW), Verdict::Stamp);
        assert_eq!(verdict(name, None, NOW), Verdict::Stamp);
    }

    #[test]
    fn only_so_many_spares_stay_and_those_used_last() {
        let mut kept: Vec<(String, String)> = (0..SPARES as u64 + 2)
            .map(|ago| (named("free_b489b64a3cd0_jadpo_left", ago), String::new()))
            .collect();
        kept.push((named("test", 6 * SPARE_FOR), String::new()));
        let oldest = |ago| named("free_b489b64a3cd0_jadpo_left", ago);
        assert_eq!(
            crowded(&kept, NOW),
            [oldest(SPARES as u64 + 1), oldest(SPARES as u64)]
        );
        assert!(crowded(&kept[..SPARES], NOW).is_empty());
    }

    #[test]
    fn a_template_a_run_may_still_copy_stays_however_many_there_are() {
        let templates = |newest: u64| -> Vec<(String, String)> {
            (0..SPARES as u64 + 1)
                .map(|n| {
                    let used = format!("{LAST_USED}{}", NOW - newest - n);
                    (format!("jadpo_tpl_main_{n:016x}"), used)
                })
                .collect()
        };
        assert!(crowded(&templates(60), NOW).is_empty());
        assert_eq!(
            crowded(&templates(COPIED_FOR), NOW),
            [format!("jadpo_tpl_main_{SPARES:016x}")]
        );
    }

    #[test]
    fn a_name_this_process_gives_says_when() {
        let name = format!("jadpo_test_{}_0", crate::postgres::process_tag());
        let at = tagged_at(&name).expect("a time");
        assert!(now().abs_diff(at) < 24 * 60 * 60, "{at}");
    }
}
