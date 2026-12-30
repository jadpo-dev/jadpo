//! A run as data for `--json` (area 13: "versioned JSON"): the `data` of
//! the envelope every command prints, so `schemaVersion`, `ok` and the
//! diagnostics sit around it as for `jadpo check --json`. Values are
//! written as Jadpo writes them, whole; tests are listed in the order
//! they ran.

use jadpo_term::Json;

use crate::outcome::{AssertionFailure, Detail, FailureInfo, FaultInfo, Located};
use crate::{Run, Selection, TestKind, TestResult};

/// The run as the `data` of a `--json` document.
pub fn json(run: &Run) -> Json {
    let mut ran = std::collections::BTreeMap::new();
    for result in &run.results {
        *ran.entry(result.test.kind).or_insert(0usize) += 1;
    }
    // How many of them the compiler generated for the project's routes and
    // person entities (area 13, "Tests generated for each route"), each
    // counted with its kind too.
    let generated = run
        .results
        .iter()
        .filter(|result| result.test.generated())
        .count();
    // Without `--full`, a kind no test has says nothing, nor does a filter
    // not asked for, and a test that passed is counted, not listed, as on
    // the screen (chunk A14).
    let kinds = |counts: &dyn Fn(TestKind) -> usize| {
        Json::object(
            TestKind::ALL
                .into_iter()
                .filter(|kind| run.full || counts(*kind) > 0)
                .map(|kind| (kind.word(), counts(kind).into())),
        )
    };
    let repeats = run.fault_repeats();
    let paths = run.paths();
    let document = Json::object([
        (
            "seed",
            Json::Int(i64::try_from(run.seed).unwrap_or(i64::MAX)),
        ),
        ("root", Json::from(run.root.as_deref().unwrap_or("."))),
        ("selection", selection(&run.selection, run.full)),
        (
            "counts",
            Json::object([
                ("total", run.total().into()),
                ("ran", run.results.len().into()),
                ("passed", run.passed().into()),
                ("failed", run.failed().into()),
                (
                    "totalByKind",
                    kinds(&|kind| run.total.get(&kind).copied().unwrap_or(0)),
                ),
                (
                    "ranByKind",
                    kinds(&|kind| ran.get(&kind).copied().unwrap_or(0)),
                ),
                (
                    "generated",
                    if run.full || generated > 0 {
                        generated.into()
                    } else {
                        Json::Null
                    },
                ),
                (
                    "paths",
                    if run.full || !paths.is_empty() {
                        paths.len().into()
                    } else {
                        Json::Null
                    },
                ),
            ]),
        ),
        // Each path the tests took, with `--full` (area 17, "Coverage by
        // path"; chunk E1b).
        (
            "paths",
            if run.full {
                Json::array(paths.iter().map(|path| {
                    Json::object([
                        ("route", Json::from(path.route.as_str())),
                        ("path", Json::from(path.path.as_str())),
                        ("key", Json::from(path.key.as_str())),
                        ("status", Json::Int(i64::from(path.status))),
                        ("code", path.code.as_deref().map_or(Json::Null, Json::from)),
                        ("tests", Json::array(path.tests.iter().map(Json::from))),
                        ("requests", path.requests.into()),
                    ])
                }))
            } else {
                Json::Null
            },
        ),
        (
            "tests",
            Json::array(
                run.results
                    .iter()
                    .enumerate()
                    .filter(|(_, result)| run.full || result.failure.is_some())
                    .map(|(i, result)| {
                        let first = repeats[i].and_then(|order| {
                            let failure = run.results.get(order - 1)?.failure.as_ref()?;
                            match &failure.detail {
                                Detail::Fault(info) => Some((order, info.as_ref())),
                                _ => None,
                            }
                        });
                        let mut entry = test(i + 1, result, first);
                        // With `--full`, what a generated test sent and
                        // what each answer was to be, or what the test
                        // generated for a person makes (area 13).
                        if run.full
                            && let Json::Object(fields) = &mut entry
                        {
                            use crate::generated::Made;
                            let made = run.generated.get(&result.test.key);
                            let sent = match made {
                                Some(Made::Route(made)) => requests(made),
                                _ => Json::Null,
                            };
                            fields.push(("requests".to_string(), sent));
                            let makes = match made {
                                Some(Made::Erasure(erasure)) => {
                                    Json::array(erasure.makes.iter().map(Json::from))
                                }
                                _ => Json::Null,
                            };
                            fields.push(("makes".to_string(), makes));
                        }
                        entry
                    }),
            ),
        ),
        (
            "pagesNotOpened",
            Json::from(run.unopened),
        ),
        (
            "alerts",
            Json::array(run.alerts.iter().map(|alert| {
                Json::object([
                    ("kind", Json::from("recording_stale")),
                    ("file", Json::from(&alert.file)),
                    ("prompt", Json::from(&alert.prompt)),
                    ("name", Json::from(&alert.name)),
                    ("recorded", Json::from(&alert.recorded)),
                    ("now", Json::from(&alert.now)),
                    ("next", Json::from(alert.next().as_str())),
                ])
            })),
        ),
    ]);
    if run.full {
        document
    } else {
        document.pruned()
    }
}

/// What generated test `made` sends: each request's first line, what it
/// does and what its answer is to be.
fn requests(made: &crate::generated::Generated) -> Json {
    use crate::generated::Expect;
    Json::array(made.planned.iter().map(|planned| {
        let expected = match &planned.expect {
            Expect::Problem { field, rule } => Json::object([
                ("status", Json::from(422i64)),
                ("code", Json::from("invalid_input")),
                ("field", Json::from(field)),
                ("rule", Json::from(rule)),
            ]),
            Expect::Failure {
                status,
                code,
                details,
            } => Json::object([
                ("status", Json::from(i64::from(*status))),
                ("code", Json::from(code)),
                ("details", Json::array(details.iter().map(Json::from))),
            ]),
            Expect::Output { status, .. } => {
                Json::object([("status", Json::from(i64::from(*status)))])
            }
        };
        Json::object([
            ("request", Json::from(planned.sent.line().as_str())),
            ("does", Json::from(&planned.sent.does)),
            ("expected", expected),
        ])
    }))
}

fn selection(selection: &Selection, full: bool) -> Json {
    Json::object([
        ("path", selection.path.as_ref().into()),
        ("line", selection.line.into()),
        ("name", selection.name.as_ref().into()),
        ("kind", selection.kind.map(TestKind::word).into()),
        (
            "failed",
            if full || selection.failed {
                selection.failed.into()
            } else {
                Json::Null
            },
        ),
        ("affected", selection.affected.as_ref().into()),
    ])
}

fn test(order: usize, result: &TestResult, repeat: Option<(usize, &FaultInfo)>) -> Json {
    let test = &result.test;
    let mut entries = vec![
        ("order".to_string(), order.into()),
        ("key".to_string(), Json::from(&test.key)),
        ("name".to_string(), Json::from(&test.name)),
        ("file".to_string(), Json::from(&test.file)),
        ("line".to_string(), test.line.into()),
        ("endLine".to_string(), test.end_line.into()),
        ("kind".to_string(), test.kind.word().into()),
        (
            "generated".to_string(),
            if test.generated() {
                true.into()
            } else {
                Json::Null
            },
        ),
        (
            "outcome".to_string(),
            if result.failure.is_some() {
                "failed"
            } else {
                "passed"
            }
            .into(),
        ),
    ];
    if let Some(failure) = &result.failure {
        let (assertion, raised, fault) = match &failure.detail {
            Detail::Assertion(assertion) => (assertion_json(assertion), Json::Null, Json::Null),
            Detail::Failure(info) => (Json::Null, failure_json(info), Json::Null),
            Detail::Fault(info) => (Json::Null, Json::Null, fault_json(info, repeat)),
            Detail::Fake(_)
            | Detail::Recording(_)
            | Detail::Generated(_)
            | Detail::Page(_) => {
                (Json::Null, Json::Null, Json::Null)
            }
        };
        let fake = match &failure.detail {
            Detail::Fake(info) => Json::object([
                ("operation", Json::from(&info.operation)),
                ("scripted", Json::from(info.scripted as i64)),
                ("called", Json::from(info.called as i64)),
            ]),
            _ => Json::Null,
        };
        let recording = match &failure.detail {
            Detail::Recording(info) => Json::object([
                (
                    "package",
                    if info.prompt.is_some() {
                        Json::Null
                    } else {
                        Json::from(&info.package)
                    },
                ),
                (
                    "operation",
                    if info.prompt.is_some() {
                        Json::Null
                    } else {
                        Json::from(&info.operation)
                    },
                ),
                (
                    "prompt",
                    info.prompt
                        .as_ref()
                        .map_or(Json::Null, |(prompt, _)| Json::from(prompt)),
                ),
                (
                    "name",
                    info.prompt
                        .as_ref()
                        .map_or(Json::Null, |(_, name)| Json::from(name)),
                ),
                ("field", info.field.as_ref().into()),
                ("rule", info.rule.as_ref().into()),
                ("recorded", info.recorded.as_ref().into()),
                ("written", info.written.as_ref().into()),
                ("message", Json::from(&info.subject)),
            ]),
            _ => Json::Null,
        };
        let generated = match &failure.detail {
            Detail::Generated(info) => Json::object([
                ("route", Json::from(&info.route)),
                ("request", Json::from(&info.request)),
                ("does", Json::from(&info.does)),
                ("expected", Json::from(&info.expected)),
                ("got", Json::from(&info.got)),
            ]),
            _ => Json::Null,
        };
        let page = match &failure.detail {
            Detail::Page(info) => Json::object([
                ("name", Json::from(&info.page)),
                ("outcome", Json::from(info.outcome)),
                ("message", Json::from(&info.subject)),
            ]),
            _ => Json::Null,
        };
        entries.push((
            "failure".to_string(),
            Json::object([
                ("code", failure.rule.id.into()),
                (
                    "help",
                    if repeat.is_some() {
                        Json::Null
                    } else {
                        failure.rule.help().into()
                    },
                ),
                ("location", location(&failure.location)),
                ("assertion", assertion),
                ("failure", raised),
                ("fault", fault),
                ("fake", fake),
                ("recording", recording),
                ("generated", generated),
                ("page", page),
                (
                    "delivery",
                    failure.delivery.as_ref().map_or(Json::Null, |delivery| {
                        Json::object([
                            ("event", Json::from(&delivery.event)),
                            ("subscriber", Json::from(&delivery.subscriber)),
                            ("attempt", Json::from(i64::from(delivery.attempt))),
                            ("attempts", Json::from(i64::from(delivery.attempts))),
                            ("diverged", Json::from(delivery.diverged)),
                        ])
                    }),
                ),
                (
                    "crash",
                    failure.crash.as_ref().map_or(Json::Null, |crash| {
                        Json::object([
                            ("action", Json::from(&crash.step.action)),
                            ("step", Json::from(i64::from(crash.step.position))),
                            ("operation", Json::from(&crash.step.operation)),
                            ("boundary", Json::from(crash.boundary.word())),
                        ])
                    }),
                ),
                ("rerun", Json::from(&failure.rerun)),
                ("kept", Json::array(failure.kept.iter().map(String::as_str))),
                (
                    "trace",
                    failure.trace.as_deref().map_or(Json::Null, Json::from),
                ),
                ("ran", ran(&failure.what_ran.steps)),
                (
                    "clock",
                    failure.what_ran.clock.as_ref().map_or(Json::Null, |clock| {
                        Json::object([
                            ("at", Json::from(&clock.at)),
                            ("from", clock.from.as_ref().map_or(Json::Null, Json::from)),
                        ])
                    }),
                ),
                (
                    "fakes",
                    Json::from(
                        failure
                            .what_ran
                            .fakes
                            .iter()
                            .map(|fake| {
                                Json::object([
                                    ("operation", Json::from(&fake.operation)),
                                    ("scripted", Json::from(fake.scripted)),
                                    ("called", Json::from(fake.called)),
                                ])
                            })
                            .collect::<Vec<_>>(),
                    ),
                ),
            ]),
        ));
    }
    Json::Object(entries)
}

/// What ran, a line each (chunk W3).
fn ran(steps: &[crate::what_ran::Step]) -> Json {
    let text = |value: &Option<String>| value.as_ref().map_or(Json::Null, Json::from);
    Json::from(
        steps
            .iter()
            .map(|step| {
                Json::object([
                    ("depth", Json::from(step.depth)),
                    ("kind", Json::from(&step.kind)),
                    ("name", Json::from(&step.name)),
                    ("place", text(&step.place)),
                    (
                        "rows",
                        step.rows.map_or(Json::Null, |rows| Json::from(rows as i64)),
                    ),
                    ("ended", Json::from(&step.ended)),
                    ("code", text(&step.code)),
                    (
                        "emitted",
                        Json::from(
                            step.emitted
                                .iter()
                                .map(|(event, count)| {
                                    Json::object([
                                        ("event", Json::from(event)),
                                        ("count", Json::from(*count)),
                                    ])
                                })
                                .collect::<Vec<_>>(),
                        ),
                    ),
                    ("event", text(&step.event)),
                    ("attempt", step.attempt.map_or(Json::Null, Json::from)),
                    ("retryAt", text(&step.retry_at)),
                    ("times", Json::from(step.times)),
                ])
            })
            .collect::<Vec<_>>(),
    )
}

fn pairs(fields: &[(String, String)]) -> Json {
    Json::object(
        fields
            .iter()
            .map(|(name, value)| (name.clone(), Json::from(value))),
    )
}

/// The location object every `--json` document shares, diagnostics'
/// included.
fn location(located: &Located) -> Json {
    Json::object([
        ("path", Json::from(&located.path)),
        ("start", located.start.into()),
        ("end", located.end.into()),
        ("line", located.line.into()),
        ("column", located.column.into()),
        ("endLine", located.end_line.into()),
        ("endColumn", located.end_column.into()),
        ("label", Json::from(&located.label)),
    ])
}

fn located(located: &Option<Located>) -> Json {
    located.as_ref().map_or(Json::Null, location)
}

fn assertion_json(assertion: &AssertionFailure) -> Json {
    Json::object([
        ("source", Json::from(&assertion.source)),
        ("operator", assertion.operator.as_ref().into()),
        ("expected", assertion.expected.as_ref().into()),
        ("actual", assertion.actual.as_ref().into()),
        ("fails", assertion.fails.as_ref().into()),
        ("returned", assertion.returned.as_ref().into()),
        (
            "instead",
            assertion
                .instead
                .as_ref()
                .map_or(Json::Null, |info| failure_json(info)),
        ),
        (
            "parts",
            Json::array(assertion.parts.iter().map(|part| {
                Json::object([
                    ("source", Json::from(&part.source)),
                    ("line", part.line.into()),
                    ("column", part.column.into()),
                    ("value", Json::from(&part.value)),
                ])
            })),
        ),
        (
            "diff",
            Json::array(assertion.diff.iter().map(|change| {
                Json::object([
                    ("change", change.mark.word().into()),
                    ("path", Json::from(&change.path)),
                    ("expected", change.expected.as_ref().into()),
                    ("actual", change.actual.as_ref().into()),
                ])
            })),
        ),
    ])
}

fn failure_json(info: &FailureInfo) -> Json {
    Json::object([
        ("name", Json::from(&info.name)),
        ("code", Json::from(&info.code)),
        ("kind", info.kind.as_ref().into()),
        ("message", info.message.as_ref().into()),
        ("client", pairs(&info.client)),
        ("internal", pairs(&info.internal)),
        ("reason", info.reason.as_ref().into()),
        ("at", located(&info.at)),
        ("path", Json::array(info.path.iter())),
        ("cause", Json::array(info.cause.iter())),
    ])
}

/// A fault as data; `repeat`, the `order` of the test whose fault says the
/// same and that fault: this one gives only what differs from it (chunk A14).
fn fault_json(info: &FaultInfo, repeat: Option<(usize, &FaultInfo)>) -> Json {
    if let Some((order, first)) = repeat {
        return Json::object([
            ("kind", Json::from(&info.kind)),
            (
                "message",
                if info.subject == first.subject {
                    Json::Null
                } else {
                    Json::from(&info.subject)
                },
            ),
            (
                "at",
                if info.at == first.at {
                    Json::Null
                } else {
                    located(&info.at)
                },
            ),
            ("sameAs", order.into()),
        ]);
    }
    Json::object([
        ("kind", Json::from(&info.kind)),
        ("message", Json::from(&info.subject)),
        ("rule", info.rule.into()),
        ("at", located(&info.at)),
        ("reason", info.reason.as_ref().into()),
        ("next", info.next.as_ref().into()),
        (
            "stack",
            Json::array(info.stack.iter().map(|frame| {
                Json::object([
                    ("location", location(&frame.location)),
                    ("callable", Json::from(&frame.callable)),
                    ("repeats", frame.repeats.into()),
                ])
            })),
        ),
    ])
}

/// What each field of `jadpo test --json` means, for `jadpo help --json`
/// (area 13, "What a failed test reports"): the `data` of a run, of a
/// refused run, of nothing to rerun and of a watch step, each test, each
/// failure, and the one location shape every document shares.
pub fn schema() -> Json {
    let fields = |pairs: &[(&str, &str)]| {
        Json::object(
            pairs
                .iter()
                .map(|(name, meaning)| (name.to_string(), Json::from(*meaning))),
        )
    };
    Json::object([
        ("command", "test".into()),
        (
            "data",
            fields(&[
                ("seed", "The order seed the run used"),
                (
                    "root",
                    "The project folder as seen from where the command ran (\".\" from inside it); every path is relative to it",
                ),
                (
                    "selection",
                    "What was asked for: path, line, name, kind, failed, and affected, the base --affected measured the change against (origin/main at 1a2b3c4)",
                ),
                (
                    "counts",
                    "total, ran, passed, failed, totalByKind and ranByKind for pure, action, route and schedule, generated, how many that ran the compiler generated for the project's routes and person entities (each counted with its kind too), and paths, how many ways through the app the requests the tests sent took",
                ),
                (
                    "paths",
                    "With --full: each path the tests' requests took, once, by route and then by number, { route, path (its number, which jadpo path dev <path> draws), key (pk_ and 16 hex digits, the same in any build), status and code (how the first request that took it was answered), tests (the sentence of each test that took it, in the order they ran), requests (how many took it) }",
                ),
                (
                    "production",
                    "With --production <file>: the counts' from and to (instants), days and requests; untested, each path production took that no test takes, the busiest first, { route, path, key, requests, failed }; unusedJudged, whether the counts cover the 90 days that judge a path unused; unused (null unless judged), each path production hasn't used for 90 days, { route, path, key, tests, lastSeen }; and unplaced, { paths, requests } this source doesn't have",
                ),
                (
                    "tests",
                    "Each test that failed, in the order it ran; with --full, every test that ran",
                ),
                (
                    "pagesNotOpened",
                    "How many tests of a page's report weren't run, as this machine has no Chrome to open a page in",
                ),
                (
                    "alerts",
                    "What passed but should change: each recording of a prompt's answer the run read that was made from another version of the prompt, { kind: recording_stale, file, prompt, name, recorded (the version it was made from), now (the prompt's version now), next (the command that records it again) }",
                ),
            ]),
        ),
        (
            "refused",
            fields(&[
                (
                    "ran",
                    "false: the project has errors, which are the document's diagnostics",
                ),
                ("root", "As for a run"),
                ("fileCount", "How many files the project holds"),
                ("errors", "How many errors"),
            ]),
        ),
        (
            "nothingToRerun",
            fields(&[
                ("selection", "{ failed: true }"),
                (
                    "gone",
                    "How many tests failed last time and are no longer in the project; 0 when none failed",
                ),
                ("tests", "Empty"),
            ]),
        ),
        (
            "nothingReached",
            fields(&[
                (
                    "selection",
                    "{ affected: the base the change was measured against }",
                ),
                ("reached", "0: no test asked for reaches what changed"),
                ("tests", "Empty"),
            ]),
        ),
        (
            "watch",
            fields(&[
                ("event", "start or change"),
                (
                    "changed",
                    "The files that changed, each { path, change: added, saved or removed }",
                ),
                (
                    "reached",
                    "How many tests reach the change; null for the first run and while the build has errors",
                ),
                (
                    "failing",
                    "How many tests fail now, as far as the session has run them",
                ),
                ("files", "How many files the project holds"),
                (
                    "fixed",
                    "Whether the build had errors before this step and checks now",
                ),
            ]),
        ),
        (
            "test",
            fields(&[
                ("order", "Its place in the run, from 1"),
                (
                    "key",
                    "Its identity: the subject it sits beside and its sentence",
                ),
                ("name", "Its sentence"),
                ("file", "Its file"),
                ("line", "Its first line"),
                ("endLine", "Its last line"),
                (
                    "kind",
                    "pure, action, route, schedule or recording (a recording of the app's own integration, read by its operation's decoders, or of a prompt's answer, read through each type the prompt is asked for as)",
                ),
                (
                    "generated",
                    "true for a test the compiler generated for a route, which sits at the route it tests, or for a person entity no test erases, which sits at the entity; left out otherwise",
                ),
                (
                    "requests",
                    "With --full: for a generated route test, each request it sends, { request (its first line), does, expected: { status, and code, field and rule for bad input, code and details for a failure } }; null for any other test",
                ),
                (
                    "makes",
                    "With --full: for the test generated for a person entity, the entity of each record it makes before it erases the person, in order; null for any other test",
                ),
                ("outcome", "passed or failed"),
                ("failure", "Only when it failed"),
            ]),
        ),
        (
            "failure",
            fields(&[
                (
                    "code",
                    "test.assertion_failed, test.unexpected_failure, test.fault, test.subscriber_failed, test.fake_exhausted, test.fake_unused, test.recording_undecodable or test.round_trip_failed",
                ),
                ("help", "The code's entry on the language pages"),
                ("location", "Where in the test it failed (a location)"),
                (
                    "assertion",
                    "For an assert that didn't hold: source, operator, expected, actual, fails, returned, instead (a failure), parts (each source, line, column, value) and diff (each change, path, expected, actual)",
                ),
                (
                    "failure",
                    "For a failure that left the test: name, code, kind, message, client, internal, reason, at (a location), path (the callables it travelled through, outermost first) and cause",
                ),
                (
                    "fault",
                    "For a fault: kind, message, rule, at (a location), reason, next and stack (stack frames, innermost first); for one that repeats an earlier test's, without --full, kind, sameAs (that test's order), and message and at where they differ from it",
                ),
                (
                    "fake",
                    "For test.fake_exhausted and test.fake_unused: the faked operation (connection.resource.operation), how many answers its fakes: scripts and how many times it was called",
                ),
                (
                    "recording",
                    "For test.recording_undecodable and test.round_trip_failed: the package and the operation, or for a prompt's recording the prompt and the recording's name, the field and rule a decoder refused (when one did), the value recorded and the one written back (for a round trip), and the message",
                ),
                (
                    "generated",
                    "For a generated test that failed: the route it tests, the request whose answer broke the route's API document (its first line), what it does, what the document says it is answered with and what it was answered with",
                ),
                (
                    "page",
                    "For the test of a page's report that failed: { name (the page), outcome (went_wrong, not_followed when the report no longer fits the page, or unreadable), message }",
                ),
                (
                    "delivery",
                    "For test.subscriber_failed: the delivery between the test's steps that failed for good, its event, subscriber, attempt, attempts (how many its retry: allows) and diverged (whether it stopped as diverged rather than failing); its failure or fault is beside it",
                ),
                (
                    "crash",
                    "For a run jadpo test crashed at a step of an action with several changing calls: the action, the step (from 1), its operation and the boundary (before_send, after_send or after_answer); null for the run without a crash",
                ),
                (
                    "rerun",
                    "The command that reruns this test alone in the same order, from where the command ran",
                ),
                (
                    "kept",
                    "The databases kept for inspection with --keep-failed; empty otherwise",
                ),
                (
                    "trace",
                    "The id of the test's trace kept with --keep-failed, which jadpo trace <id> shows; null otherwise",
                ),
                (
                    "ran",
                    "What ran, the test's trace in short, a line each in the order they ran: depth (0 for a step of the test or a delivery between its steps), kind (action, fixture, query, write, call, or then for a delivery), name, place (file:line), rows (a query's or a write's), ended (value, failed, fault or open; a delivery's succeeded, retrying, failed, diverged, outcome_unknown or given_back), code (a failure's code or a fault's kind), emitted (each event type it emitted, as event and count), event (a delivery's), attempt and retryAt (a delivery's to be tried again, or failed for good) and times (how many times it ran in a row, the same each time)",
                ),
                (
                    "clock",
                    "The test's clock when it failed: at, and from, when it started, once clock.advance moved it on; null for a pure test",
                ),
                (
                    "fakes",
                    "Each operation or prompt the test's fakes: scripts, but the one a test.fake_exhausted or test.fake_unused names: operation, scripted (how many answers) and called (how many calls took one or more)",
                ),
            ]),
        ),
        (
            "stackFrame",
            fields(&[
                ("location", "The call's site (a location)"),
                (
                    "callable",
                    "The callable it is in: its kind and name, such as `function <name>`",
                ),
                (
                    "repeats",
                    "How many frames in a row it stands for: a recursion is one frame",
                ),
            ]),
        ),
        (
            "location",
            fields(&[
                ("path", "The file, relative to the project root"),
                ("start", "The first byte"),
                ("end", "The byte after the last"),
                ("line", "The first line, from 1"),
                ("column", "The first column, from 1, in characters"),
                ("endLine", "The last line"),
                ("endColumn", "The column after the last character"),
                (
                    "label",
                    "The few words beside the carets; empty when there are none",
                ),
            ]),
        ),
    ])
}
