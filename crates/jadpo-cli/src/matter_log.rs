//! `jadpo matter log` and `jadpo matter simulate` (area 14, "`jadpo
//! matter`"; area 11, "Every command is kept" and "Matter in development
//! and tests"; chunk MT5). Both ask the running app through its Matter
//! socket, as the other actions do.
//!
//! Designed before it was built (impeccable's shape pass against the CLI
//! design language, run unattended, so its assumptions are marked):
//!
//! - *Job.* `log`: someone, or their agent, asks what the app told a device
//!   to do, who asked and how it went: "who switched the lamp off, and did
//!   the heating command arrive?" Mode: operate. `simulate`: someone with
//!   no hardware to hand adds a device to `jadpo dev`'s fabric and carries
//!   on building.
//! - `log` is the table area 14 shows, newest first: `sent`, `by`,
//!   `action`, `endpoint` (right-aligned), `command` as
//!   `cluster.command`, `outcome` as symbol and word. `sent` is the time in
//!   UTC, `18:22:04`, with the date before it for an entry from before
//!   today (*assumption*: UTC, since `--since` takes a time in UTC). `by`
//!   is `user` or `service` and the id's first eight characters, `system`
//!   for a command no caller made, or `<erased>`. Outcomes: `✓ done`, `▲
//!   unreachable` and `▲ rate_limited` (alerts, since trying again later
//!   works), `◆ outcome unknown` (a person decides whether it acted), `●
//!   sending` for one still out, and `✗` with the device's status or the
//!   failure for the rest. The footer is `✓ 3 commands  Desk lamp · since
//!   24 h ago`, the device's label with `--device` and `by <who>` with
//!   `--by`; with none, `✓ No commands  since 24 h ago`. The app answers
//!   with the newest 1,000, so a footer for more says `the newest of more`.
//!   The action and
//!   command columns cut with `…`; `--json` has each whole.
//! - `--follow` prints the table, then each entry once it has ended, one
//!   line in the table's columns and append-only, until it is stopped: an
//!   entry still `sending` waits for its outcome, since a line once printed
//!   never changes (*assumption*: entries are read again each second). With
//!   `--json`, one entry a line.
//! - `simulate <device type>` adds the device and says so: `✓ simulated
//!   Desk plug · 4c1e77a0 · on_off_plug_in_unit`, then the hint `→ jadpo
//!   matter devices show 4c1e77a0  shows its endpoints and clusters`. A
//!   device type Jadpo doesn't know is `cli.matter_arguments`, naming the
//!   nearest. It takes `--label` and no `--deployable`.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::time::{Duration, SystemTime};

use jadpo_term::{Block, Cell, Environment, Fact, Outcome, Screen, Stream, Style, Symbol, Table};
use serde_json::{Value, json};

use crate::matter_devices::{Doing, MatterArgs, answer, app, arguments, given_flags};
use crate::run::{Call, Reply, Session};

/// The fields of an entry `--json` gives (area 14).
const ENTRY_FIELDS: [&str; 10] = [
    "sent_at",
    "principal",
    "action",
    "request_id",
    "device_id",
    "endpoint",
    "cluster",
    "command",
    "fields",
    "outcome",
];

/// How far back `log` looks by default: a day.
const DAY_MS: i64 = 86_400_000;

/// `jadpo matter log [--since <when>] [--device <device>] [--by <id>]
/// [--follow]`.
pub fn log(call: &Call) -> Reply {
    if let Some(given) = given_flags(call)
        .find(|given| !["--since", "--device", "--by", "--follow", "--deployable"].contains(given))
    {
        return Reply::failed(arguments(
            format!("`jadpo matter log` takes no `{given}`"),
            "It takes `--since`, `--device`, `--by`, `--follow` and `--deployable`.".to_string(),
            format!("Run `jadpo matter log` without `{given}`"),
        ));
    }
    if call.arguments.len() > 1 {
        return Reply::failed(arguments(
            "`jadpo matter log` takes no device as an argument".to_string(),
            format!("It was given `{}`.", call.arguments[1..].join(" ")),
            format!("Run `jadpo matter log --device {}`", call.arguments[1]),
        ));
    }
    let now = now_ms();
    let since = match call.value("--since") {
        None => now - DAY_MS,
        Some(written) => match crate::services::since_seconds(written, SystemTime::now()) {
            #[allow(clippy::cast_possible_truncation)]
            Some(seconds) => (seconds * 1000.0) as i64,
            None => {
                return Reply::failed(arguments(
                    format!("`{written}` isn't a time `--since` reads"),
                    "`--since` takes a while ago, a number and a unit (`30s`, `10m`, `2h` or `1d`), or a time in UTC (`2026-12-03T09:30:00Z`).".to_string(),
                    "Give one such as `--since 2h`".to_string(),
                ));
            }
        },
    };
    let app = match app(call, "log") {
        Ok(app) => app,
        Err(reply) => return *reply,
    };
    let query = Query {
        since,
        written_since: call.value("--since").map(str::to_string),
        device: call.value("--device").map(str::to_string),
        by: call.value("--by").map(str::to_string),
    };
    if call.flag("--follow") {
        return Reply::Session(Session::Matter(Box::new(MatterArgs {
            app,
            doing: Doing::Follow(query),
            json: call.json,
            choice: jadpo_term::ColorChoice::Auto,
        })));
    }
    match answer(&app, "log", &query.request(since)) {
        Ok(answer) => {
            let entries = answer["entries"].as_array().cloned().unwrap_or_default();
            let more = answer["more"] == true;
            let data = crate::telemetry::to_json(&json!({
                "entries": entries.iter().map(shown_entry).collect::<Vec<_>>(),
                "more": more,
            }));
            Reply::screen(log_screen(&entries, more, &query, now), data)
        }
        Err(problem) => Reply::failed(*problem),
    }
}

/// What `log` was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    /// From when, in milliseconds since 1970.
    pub since: i64,
    /// `--since` as it was written.
    pub written_since: Option<String>,
    pub device: Option<String>,
    pub by: Option<String>,
}

impl Query {
    fn request(&self, since: i64) -> Value {
        json!({"do": "log", "since": since, "device": self.device, "by": self.by})
    }

    /// The footer's facts after the count.
    fn facts(&self, entries: &[Value]) -> Vec<Fact> {
        let mut facts = Vec::new();
        if self.device.is_some() {
            let label = entries
                .iter()
                .find_map(|entry| entry["label"].as_str())
                .map_or_else(|| self.device.clone().unwrap_or_default(), str::to_string);
            facts.push(Fact::plain(label));
        }
        if let Some(by) = &self.by {
            facts.push(Fact::plain(format!("by {}", by_cell_text(by))));
        }
        facts.push(Fact::plain(match &self.written_since {
            None => "since 24 h ago".to_string(),
            Some(written) if written.contains('T') => format!("since {written}"),
            Some(written) => format!("since {} ago", spaced(written)),
        }));
        facts
    }
}

/// `2h` as `2 h`.
fn spaced(written: &str) -> String {
    let split = written.len().saturating_sub(1);
    let (amount, unit) = written.split_at(split);
    let unit = match unit {
        "m" => "min",
        "s" => "s",
        "h" => "h",
        _ => "d",
    };
    format!("{amount} {unit}")
}

/// An entry as `--json` gives it: the fields area 14 names.
fn shown_entry(entry: &Value) -> Value {
    let mut shown = serde_json::Map::new();
    for field in ENTRY_FIELDS {
        shown.insert(field.to_string(), entry[field].clone());
    }
    Value::Object(shown)
}

/// The log's table of `entries`, as `jadpo matter log` prints it at `now`,
/// `more` when there are older ones the app left out.
pub fn log_screen(entries: &[Value], more: bool, query: &Query, now: i64) -> Screen {
    if entries.is_empty() {
        return Screen::new().with(Block::summary(
            Outcome::Success,
            "No commands",
            query.facts(entries),
        ));
    }
    let mut table = log_table();
    for entry in entries {
        table = table.row(entry_cells(entry, now));
    }
    let mut facts = query.facts(entries);
    if more {
        facts.insert(0, Fact::plain("the newest of more"));
    }
    Screen::new().with(Block::Table(table)).with(Block::summary(
        Outcome::Success,
        crate::package::plural(entries.len(), "command", "commands"),
        facts,
    ))
}

fn log_table() -> Table {
    Table::new(["sent", "by", "action", "endpoint", "command", "outcome"])
        .cut(2)
        .cut(4)
        .right(3)
}

fn entry_cells(entry: &Value, now: i64) -> Vec<Cell> {
    let sent = entry["sent_at"]
        .as_str()
        .and_then(jadpo_std::instant_millis)
        .map_or_else(|| "–".to_string(), |at| shown_time(at, now));
    vec![
        Cell::muted(sent),
        Cell::text(by_cell_text(entry["principal"].as_str().unwrap_or("–"))),
        Cell::text(entry["action"].as_str().unwrap_or("–")),
        Cell::text(
            entry["endpoint"]
                .as_i64()
                .map_or_else(|| "–".to_string(), |n| n.to_string()),
        ),
        Cell::text(format!(
            "{}.{}",
            entry["cluster"].as_str().unwrap_or_default(),
            entry["command"].as_str().unwrap_or_default()
        )),
        outcome_cell(entry["outcome"].as_str().unwrap_or_default()),
    ]
}

/// Who sent it: `user 0b3e91c2`, `system` or `<erased>`.
fn by_cell_text(principal: &str) -> String {
    match principal.split_once(' ') {
        Some((kind, id)) => format!("{kind} {}", id.chars().take(8).collect::<String>()),
        None => principal.to_string(),
    }
}

/// `18:22:04` today, in UTC, else `2026-12-24 18:22`.
fn shown_time(at: i64, now: i64) -> String {
    let shown = jadpo_std::format_instant(at);
    let (date, time) = shown.split_once('T').unwrap_or((&shown, ""));
    let today = jadpo_std::format_instant(now);
    let time = time.trim_end_matches('Z');
    let time = time.split('.').next().unwrap_or(time);
    if today.starts_with(date) {
        time.to_string()
    } else {
        format!("{date} {}", time.get(..5).unwrap_or(time))
    }
}

fn outcome_cell(outcome: &str) -> Cell {
    match outcome {
        "done" => Cell::state(Symbol::Success, "done"),
        "unreachable" | "rate_limited" => Cell::state(Symbol::Warning, outcome),
        "outcome_unknown" => Cell::state(Symbol::Decision, "outcome unknown"),
        "sending" => Cell::state(Symbol::Running, "sending"),
        other => Cell::state(Symbol::Failure, other),
    }
}

/// How far back of the newest entry printed each read of the log reaches:
/// an entry is written before it is sent and ended up to a minute after,
/// by the clock of the server that sent it.
const REACH_MS: i64 = 120_000;

/// What `--follow` has printed: each entry once, when it has ended.
#[derive(Debug, Default)]
struct Followed {
    /// The entries printed that a read may give again: their ids, and when
    /// each was sent.
    printed: BTreeMap<String, i64>,
    newest: Option<i64>,
}

impl Followed {
    /// From when the next read looks, `asked` at the earliest.
    fn since(&self, asked: i64) -> i64 {
        self.newest
            .map_or(asked, |newest| asked.max(newest.saturating_sub(REACH_MS)))
    }

    /// Those of `entries`, newest first as the app gives them, not printed
    /// before that have ended, oldest first.
    fn fresh(&mut self, entries: &[Value], asked: i64) -> Vec<Value> {
        let mut fresh = Vec::new();
        for entry in entries.iter().rev() {
            if entry["outcome"] == "sending" {
                continue;
            }
            let id = entry["id"].as_str().unwrap_or_default().to_string();
            let sent = entry["sent_at"]
                .as_str()
                .and_then(jadpo_std::instant_millis)
                .unwrap_or_default();
            if self.printed.insert(id, sent).is_none() {
                self.newest = self.newest.max(Some(sent));
                fresh.push(entry.clone());
            }
        }
        let since = self.since(asked);
        self.printed.retain(|_, sent| *sent >= since);
        fresh
    }
}

/// `jadpo matter log --follow`: the entries since `--since`, then each
/// once it has ended, until the command is stopped.
pub fn follow(args: &MatterArgs, query: &Query, env: &Environment) -> u8 {
    let style = Style::detect(env, args.json, args.choice, Stream::Stdout);
    let err_style = Style::detect(env, false, args.choice, Stream::Stderr);
    let mut out = std::io::stdout();
    let mut followed = Followed::default();
    let mut first = true;
    loop {
        let request = query.request(followed.since(query.since));
        let answer = match answer(&args.app, "log", &request) {
            Ok(answer) => answer,
            Err(problem) => {
                let screen = Screen::new().with(Block::diagnostic(&problem, &()));
                let _ = std::io::stderr().write_all(screen.render(&err_style).as_bytes());
                return 1;
            }
        };
        let entries = answer["entries"].as_array().cloned().unwrap_or_default();
        let more = answer["more"] == true;
        let fresh = followed.fresh(&entries, query.since);
        let now = now_ms();
        if args.json {
            for entry in &fresh {
                let _ = writeln!(out, "{}", shown_entry(entry));
            }
        } else if first {
            let mut newest = fresh.clone();
            newest.reverse();
            let screen = log_screen(&newest, more, query, now);
            let _ = out.write_all(screen.render(&style).as_bytes());
        } else if !fresh.is_empty() {
            let mut table = log_table();
            for entry in &fresh {
                table = table.row(entry_cells(entry, now));
            }
            let rendered = Screen::new().with(Block::Table(table)).render(&style);
            // The header is printed once, above the first entries.
            for line in rendered.lines().skip(1) {
                let _ = writeln!(out, "{line}");
            }
        }
        let _ = out.flush();
        // Commands come faster than they are read: some were never seen.
        if more && !first && fresh.len() == entries.len() {
            let screen = Screen::new().with(Block::Alerts(vec![
                "More commands than one read gives: some aren't shown. `--device` or `--by` follows fewer".to_string(),
            ]));
            let _ = std::io::stderr().write_all(screen.render(&err_style).as_bytes());
        }
        first = false;
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// `jadpo matter simulate <device type> [--label <label>]`.
pub fn simulate(call: &Call) -> Reply {
    if let Some(given) = given_flags(call).find(|given| *given != "--label") {
        return Reply::failed(arguments(
            format!("`jadpo matter simulate` takes no `{given}`"),
            "It takes `--label`, and adds to `jadpo dev`'s fabric alone.".to_string(),
            format!("Run `jadpo matter simulate` without `{given}`"),
        ));
    }
    let (Some(device_type), 2) = (call.arguments.get(1), call.arguments.len()) else {
        return Reply::failed(arguments(
            "`jadpo matter simulate` needs one device type".to_string(),
            "It adds a simulated device of a `Matter.DeviceType`, such as `dimmable_light`."
                .to_string(),
            "Run `jadpo matter simulate <device type>`".to_string(),
        ));
    };
    if jadpo_std::matter::data::device_type(device_type).is_none() {
        let names = jadpo_std::matter::data::model::DEVICE_TYPES
            .iter()
            .map(|ty| ty.name);
        return Reply::failed(arguments(
            format!("`{device_type}` isn't a device type Jadpo knows"),
            "A simulated device is one of `Matter.DeviceType`'s variants.".to_string(),
            match jadpo_diag::nearest(device_type, names) {
                Some(near) => format!("Use `jadpo matter simulate {near}`"),
                None => "Run `jadpo help Matter.DeviceType` to see them".to_string(),
            },
        ));
    }
    let app = match app(call, "simulate") {
        Ok(app) => app,
        Err(reply) => return *reply,
    };
    let request = json!({
        "do": "simulate",
        "device_type": device_type,
        "label": call.value("--label"),
    });
    match answer(&app, "simulate", &request) {
        Ok(answer) => {
            let device = &answer["simulated"];
            let data = crate::telemetry::to_json(&json!({ "device": device }));
            Reply::screen(simulated_screen(device, device_type), data)
        }
        Err(problem) => Reply::failed(*problem),
    }
}

fn simulated_screen(device: &Value, device_type: &str) -> Screen {
    let short: String = device["id"]
        .as_str()
        .map(|id| id.chars().take(8).collect())
        .unwrap_or_default();
    let mut facts = Vec::new();
    if let Some(label) = device["label"].as_str() {
        facts.push(Fact::plain(label));
    }
    facts.push(Fact::plain(short.clone()));
    facts.push(Fact::plain(device_type));
    Screen::new()
        .with(Block::summary(Outcome::Success, "simulated", facts))
        .with(Block::hint(
            format!("jadpo matter devices show {short}"),
            "shows its endpoints and clusters",
        ))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u32, sent: i64, outcome: &str) -> Value {
        json!({
            "id": id.to_string(),
            "sent_at": jadpo_std::format_instant(sent),
            "outcome": outcome,
        })
    }

    fn ids(entries: &[Value]) -> Vec<&str> {
        entries
            .iter()
            .filter_map(|entry| entry["id"].as_str())
            .collect()
    }

    /// An entry is printed when it ends, and one a slower server wrote
    /// late with an earlier time is printed too.
    #[test]
    fn following_prints_each_command_once_with_how_it_ended() {
        let at = 1_798_340_400_000;
        let mut followed = Followed::default();
        assert_eq!(followed.since(at), at);
        let first = [
            entry(2, at + 2_000, "sending"),
            entry(1, at + 1_000, "done"),
        ];
        assert_eq!(ids(&followed.fresh(&first, at)), ["1"]);
        // Nothing before what was asked for is.
        assert_eq!(followed.since(at), at);
        let second = [
            entry(4, at + 200_000, "done"),
            entry(3, at + 1_500, "unreachable"),
            entry(2, at + 2_000, "outcome_unknown"),
            entry(1, at + 1_000, "done"),
        ];
        assert_eq!(ids(&followed.fresh(&second, at)), ["2", "3", "4"]);
        assert_eq!(followed.since(at), at + 200_000 - REACH_MS);
        assert!(followed.fresh(&second[..1], at).is_empty());
        assert_eq!(followed.printed.len(), 1, "what can't come again is let go");
    }

    #[test]
    fn a_log_cut_at_its_newest_says_so() {
        let query = Query {
            since: 0,
            written_since: None,
            device: None,
            by: None,
        };
        let entries = [entry(1, 1_000, "done")];
        let style = jadpo_term::Style::new(jadpo_term::Mode::Plain);
        let whole = log_screen(&entries, false, &query, 1_000).render(&style);
        assert!(!whole.contains("the newest of more"), "{whole}");
        let cut = log_screen(&entries, true, &query, 1_000).render(&style);
        assert!(cut.contains("the newest of more"), "{cut}");
    }
}
