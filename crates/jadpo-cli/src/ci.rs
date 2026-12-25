//! `jadpo ci` (area 14, "Generated CI" and "`jadpo ci`"): everything a
//! change must pass before it merges, in order, each step with `CI` set,
//! stopping at the first that fails. `jadpo ci init <host>` writes the
//! file that runs it on GitHub or GitLab, which holds no steps of its own,
//! so a release that adds one needs no change to it.
//!
//! The screen is the failing step's own findings as that command shows
//! them, then every step with its state, the footer, and the failing
//! step's own hint:
//!
//! ```text
//! error: `Loaves` …
//!
//! Steps
//!   step         state
//!   check        ✓ passed  12 files
//!   fmt --check  ✗ failed  1 file to format
//!   test         – not run
//!   build        – not run
//!
//! ✗ ci stopped  fmt --check failed · 1 of 4 steps passed
//! → jadpo fmt  formats it
//! ```

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use jadpo_diag::{Diagnostic, rule};
use jadpo_term::{Block, Cell, Fact, Json, Outcome, Screen, Symbol, Table};

use crate::run::{Call, Reply, Text, in_ci, quoted};
use crate::suggest::nearest;

/// One step `jadpo ci` runs: the command as typed after `jadpo`, its
/// arguments and flags, and the function the command table runs for it.
pub(crate) struct Step {
    pub name: &'static str,
    pub arguments: &'static [&'static str],
    pub flags: &'static [&'static str],
    pub run: fn(&Call) -> Reply,
}

/// The steps, in order: `package audit` only when the app has a package
/// from the registry, since it is the one step that goes online.
pub(crate) fn steps(root: &Path) -> Vec<Step> {
    let mut steps = vec![
        Step {
            name: "check",
            arguments: &[],
            flags: &[],
            run: crate::check::check,
        },
        Step {
            name: "fmt --check",
            arguments: &[],
            flags: &["--check"],
            run: crate::fmt::fmt,
        },
        Step {
            name: "test",
            arguments: &[],
            flags: &[],
            run: crate::test::test,
        },
        Step {
            name: "build",
            arguments: &[],
            flags: &[],
            run: crate::build::build,
        },
    ];
    if from_registry(root) {
        steps.push(Step {
            name: "package audit",
            arguments: &["audit"],
            flags: &[],
            run: crate::package::package,
        });
    }
    steps
}

/// Whether the lock holds a package from the registry. A lock that can't
/// be read keeps the audit, which says what is wrong with it.
fn from_registry(root: &Path) -> bool {
    match crate::install::read_lock(root) {
        Ok(lines) => lines
            .iter()
            .any(|line| matches!(line.source, jadpo_db::Source::Registry { .. })),
        Err(_) => true,
    }
}

pub fn ci(call: &Call) -> Reply {
    match call.arguments.as_slice() {
        [] => {
            let root = match crate::install::root_of(call, "ci") {
                Ok(root) => root,
                Err(reply) => return reply,
            };
            run_steps(&steps(&root), call)
        }
        [action] if action == "init" => Reply::failed(
            arguments("`jadpo ci init` needs a host".to_string())
                .reason(format!(
                    "It writes the file one CI service reads: {}.",
                    hosts()
                ))
                .next("Add the host, for example `jadpo ci init github`"),
        ),
        [action, host] if action == "init" => crate::ci_init::init(call, host),
        [action, ..] if action == "init" => Reply::failed(
            arguments("`jadpo ci init` takes one host".to_string())
                .reason("It writes one CI service's file at a time.")
                .next("Run `jadpo ci init github` or `jadpo ci init gitlab`"),
        ),
        [action, ..] => {
            let diagnostic = arguments(format!("`jadpo ci` has no action `{action}`"));
            Reply::failed(match nearest(action, ["init"]) {
                Some(near) => diagnostic
                    .reason(format!(
                        "On its own it runs every step; its one action is `init`. Did you mean `{near}`?"
                    ))
                    .next(format!("Use `{near}` instead of `{action}`")),
                None => diagnostic
                    .reason("On its own it runs every step; its one action is `init`, which writes a CI service's file.")
                    .next("Run `jadpo ci`, or `jadpo ci init github`"),
            })
        }
    }
}

pub(crate) fn arguments(message: String) -> Diagnostic {
    Diagnostic::new(&rule::CLI_CI_ARGUMENTS, message)
}

/// The hosts `init` writes for, for a sentence.
fn hosts() -> String {
    let names: Vec<String> = crate::ci_init::HOSTS
        .iter()
        .map(|host| host.name.to_string())
        .collect();
    crate::run::either(&quoted(&names))
}

/// What one step left: whether it passed, its screen, and what `--json`
/// gives of it.
struct Finished {
    passed: bool,
    blocks: Vec<Block>,
    /// The facts of its summary footer (`12 files`).
    summary: Vec<String>,
    data: Option<Json>,
    diagnostics: Vec<Diagnostic>,
    sources: BTreeMap<String, String>,
    took: Duration,
}

fn finished(reply: Reply, took: Duration) -> Finished {
    let (passed, blocks, data, diagnostics, sources) = match reply {
        Reply::Done { text, data } => {
            let blocks = match text {
                Text::Screen(screen) => screen.into_blocks(),
                Text::Raw(_) => Vec::new(),
            };
            (true, blocks, Some(data), Vec::new(), BTreeMap::new())
        }
        Reply::Failed(diagnostic) => (
            false,
            vec![Block::diagnostic(&diagnostic, &())],
            None,
            vec![*diagnostic],
            BTreeMap::new(),
        ),
        Reply::Report {
            screen,
            data,
            diagnostics,
            sources,
        } => (
            diagnostics.is_empty(),
            screen.into_blocks(),
            Some(data),
            diagnostics,
            sources,
        ),
        // `jadpo call`'s answer, which no step runs: its stderr's blocks.
        Reply::Answered {
            stderr,
            data,
            failed,
            ..
        } => (
            !failed,
            stderr.into_blocks(),
            Some(data),
            Vec::new(),
            BTreeMap::new(),
        ),
        // No step opens a session or writes to a pipe.
        Reply::Session(_) | Reply::Pipe(_) => (true, Vec::new(), None, Vec::new(), BTreeMap::new()),
    };
    let summary = blocks
        .iter()
        .find_map(|block| match block {
            Block::Summary { facts, .. } => {
                Some(facts.iter().map(|fact| fact.text.clone()).collect())
            }
            _ => None,
        })
        .unwrap_or_default();
    Finished {
        passed,
        blocks,
        summary,
        data,
        diagnostics,
        sources,
        took,
    }
}

/// Runs `steps` in order, each with `CI` set, until one fails.
pub(crate) fn run_steps(steps: &[Step], call: &Call) -> Reply {
    let started = Instant::now();
    let environment = if in_ci(&call.environment) {
        call.environment.clone()
    } else {
        call.environment.clone().with_var("CI", "true")
    };
    let mut ran: Vec<Finished> = Vec::new();
    for step in steps {
        crate::run::announce(&format!("Running jadpo {}", step.name));
        let mut flags = step.flags.to_vec();
        if call.flag("--full") {
            flags.push("--full");
        }
        let began = Instant::now();
        let reply = (step.run)(&Call {
            arguments: step.arguments.iter().map(|word| word.to_string()).collect(),
            flags,
            values: Vec::new(),
            cwd: call.cwd.clone(),
            environment: environment.clone(),
            json: false,
        });
        let done = finished(reply, began.elapsed());
        let passed = done.passed;
        ran.push(done);
        if !passed {
            break;
        }
    }
    report(steps, ran, started.elapsed())
}

fn report(steps: &[Step], mut ran: Vec<Finished>, took: Duration) -> Reply {
    let failed = ran
        .last()
        .filter(|done| !done.passed)
        .map(|_| ran.len() - 1);
    let mut screen = Screen::new();
    let mut hint = None;
    // The failing step's findings as its command shows them; from the
    // steps that passed, only what a person should still see.
    for (at, done) in ran.iter_mut().enumerate() {
        for block in std::mem::take(&mut done.blocks) {
            match block {
                Block::Summary { .. } => {}
                Block::Hint { .. } if Some(at) == failed => hint = Some(block),
                Block::Hint { .. } => {}
                block if Some(at) == failed => screen.push(block),
                block @ (Block::Notice { .. } | Block::Alerts(_)) => screen.push(block),
                _ => {}
            }
        }
    }
    let mut table = Table::new(["step", "state"]).cut(1);
    table.heading = Some("Steps".to_string());
    for (at, step) in steps.iter().enumerate() {
        let state = match ran.get(at) {
            Some(done) if done.passed => Cell::state(Symbol::Success, "passed"),
            Some(_) => Cell::state(Symbol::Failure, "failed"),
            None => Cell::state(Symbol::Skipped, "not run"),
        };
        let facts = ran
            .get(at)
            .map(|done| done.summary.join(" · "))
            .unwrap_or_default();
        table = table.row(vec![Cell::text(step.name), state.then(facts)]);
    }
    screen.push(Block::Table(table));
    let passed = ran.iter().filter(|done| done.passed).count();
    let time = if took >= crate::check::SHOW_TIME_FROM {
        format!(" in {:.1} s", took.as_secs_f64())
    } else {
        String::new()
    };
    match failed {
        Some(at) => screen.push(Block::Summary {
            outcome: Outcome::Failure,
            headline: "ci stopped".to_string(),
            facts: vec![
                Fact::problem(format!("{} failed", steps[at].name)),
                Fact::plain(format!("{passed} of {} steps passed{time}", steps.len())),
            ],
            plain: None,
        }),
        None => screen.push(Block::summary(
            Outcome::Success,
            "ci passed",
            [Fact::plain(format!(
                "{}{time}",
                crate::package::plural(steps.len(), "step", "steps")
            ))],
        )),
    }
    if let Some(hint) = hint {
        screen.push(hint);
    }
    let mut diagnostics = Vec::new();
    let mut sources = BTreeMap::new();
    let entries: Vec<Json> = steps
        .iter()
        .enumerate()
        .map(|(at, step)| {
            let command = format!("jadpo {}", step.name);
            match ran.get_mut(at) {
                Some(done) => {
                    if !done.passed {
                        diagnostics = std::mem::take(&mut done.diagnostics);
                        sources = std::mem::take(&mut done.sources);
                    }
                    let mut entry = vec![
                        ("step", Json::from(step.name)),
                        ("command", Json::from(command.as_str())),
                        (
                            "state",
                            Json::from(if done.passed { "passed" } else { "failed" }),
                        ),
                        ("durationMs", Json::Int(millis(done.took))),
                    ];
                    if let Some(data) = done.data.take() {
                        entry.push(("data", data));
                    }
                    Json::object(entry)
                }
                None => Json::object([
                    ("step", Json::from(step.name)),
                    ("command", Json::from(command.as_str())),
                    ("state", Json::from("skipped")),
                ]),
            }
        })
        .collect();
    let mut data = vec![("steps", Json::Array(entries))];
    if let Some(at) = failed {
        data.push(("failed", Json::from(steps[at].name)));
    }
    Reply::Report {
        screen,
        data: Json::object(data),
        diagnostics,
        sources,
    }
}

fn millis(took: Duration) -> i64 {
    i64::try_from(took.as_millis()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use jadpo_term::Environment;

    use super::*;

    thread_local! {
        static RAN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static FAIL: RefCell<Option<&'static str>> = const { RefCell::new(None) };
    }

    fn step(name: &'static str, run: fn(&Call) -> Reply) -> Step {
        Step {
            name,
            arguments: &[],
            flags: &[],
            run,
        }
    }

    /// A step that notes it ran, with `CI` as it saw it, and fails when
    /// [`FAIL`] names it.
    fn noted(name: &'static str, call: &Call) -> Reply {
        let ci = call.environment.var("CI").unwrap_or_default().to_string();
        RAN.with(|ran| ran.borrow_mut().push(format!("{name} CI={ci}")));
        if FAIL.with(|fail| *fail.borrow()) == Some(name) {
            return Reply::failed(Diagnostic::new(
                &rule::TOOLCHAIN_BUILD_FAILED,
                format!("{name} failed"),
            ));
        }
        Reply::screen(
            Screen::new().with(Block::summary(
                Outcome::Success,
                name,
                [Fact::plain("done")],
            )),
            Json::object([("ran", Json::from(name))]),
        )
    }

    fn fake() -> Vec<Step> {
        vec![
            step("check", |call| noted("check", call)),
            step("fmt --check", |call| noted("fmt --check", call)),
            step("test", |call| noted("test", call)),
            step("build", |call| noted("build", call)),
            step("package audit", |call| noted("package audit", call)),
        ]
    }

    fn call() -> Call {
        Call {
            arguments: Vec::new(),
            flags: Vec::new(),
            values: Vec::new(),
            cwd: None,
            environment: Environment::empty(),
            json: false,
        }
    }

    fn ran() -> Vec<String> {
        RAN.with(|ran| std::mem::take(&mut *ran.borrow_mut()))
    }

    #[test]
    fn every_step_runs_in_order_with_ci_set() {
        FAIL.with(|fail| *fail.borrow_mut() = None);
        let Reply::Report {
            data, diagnostics, ..
        } = run_steps(&fake(), &call())
        else {
            panic!("a report");
        };
        assert!(diagnostics.is_empty());
        assert_eq!(
            ran(),
            [
                "check CI=true",
                "fmt --check CI=true",
                "test CI=true",
                "build CI=true",
                "package audit CI=true",
            ]
        );
        let document = data.to_line();
        assert!(!document.contains("\"failed\""), "{document}");
        assert!(document.contains("\"state\":\"passed\""), "{document}");
    }

    #[test]
    fn it_stops_at_the_first_step_that_fails() {
        FAIL.with(|fail| *fail.borrow_mut() = Some("test"));
        let Reply::Report {
            data, diagnostics, ..
        } = run_steps(&fake(), &call())
        else {
            panic!("a report");
        };
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(
            ran(),
            ["check CI=true", "fmt --check CI=true", "test CI=true"]
        );
        let document = data.to_line();
        assert!(document.contains("\"failed\":\"test\""), "{document}");
        assert!(
            document
                .contains("{\"step\":\"build\",\"command\":\"jadpo build\",\"state\":\"skipped\"}"),
            "{document}"
        );
    }

    #[test]
    fn a_ci_the_service_set_is_kept() {
        FAIL.with(|fail| *fail.borrow_mut() = None);
        let mut call = call();
        call.environment = Environment::empty().with_var("CI", "1");
        let _ = run_steps(&fake()[..1], &call);
        assert_eq!(ran(), ["check CI=1"]);
    }

    #[test]
    fn the_audit_runs_only_with_a_package_from_the_registry() {
        let root = std::env::temp_dir().join(format!("jadpo-ci-steps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a folder");
        let names = |root: &Path| -> Vec<&'static str> {
            steps(root).iter().map(|step| step.name).collect()
        };
        assert_eq!(names(&root), ["check", "fmt --check", "test", "build"]);
        let lock = |source: jadpo_db::Source| {
            let text = jadpo_db::write_lock(&[jadpo_db::Locked {
                package: "Postcodes.v2".into(),
                source,
            }]);
            std::fs::write(root.join(jadpo_db::LOCK), text).expect("a lock");
        };
        lock(jadpo_db::Source::Registry {
            version: "2.1.0".into(),
            name: "@acme/postcodes".into(),
            digest: format!("sha256:{}", "0".repeat(64)),
        });
        assert_eq!(names(&root).last(), Some(&"package audit"));
        lock(jadpo_db::Source::Link {
            path: "../postcodes".into(),
        });
        assert_eq!(names(&root).len(), 4);
        let _ = std::fs::remove_dir_all(&root);
    }
}
