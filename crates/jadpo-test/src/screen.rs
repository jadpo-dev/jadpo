//! A run as people read it (CLI design language, "A failed test report"):
//! each failed test's report in the order the tests ran, then one footer.
//! Passing tests are counted, not listed, so a passing run is one line.
//! The order seed is on every failure's rerun command; `--json` always has
//! it.

use std::time::Duration;

use jadpo_term::{
    Block, Cell, Diagram, DiagramLine, Fact, Field, Frame, Item, Mark, Outcome, Report, Screen,
    Table, Text, Token, shown_path,
};

use jadpo_runtime::fields_text;

use crate::outcome::{AssertionFailure, ChangeMark, Detail, FailureInfo, FaultInfo, Located};
use crate::what_ran::{Step, WhatRan};
use crate::{Run, Test, TestFailure, TestKind};

/// Elapsed time joins the footer only when someone would notice it.
const SHOW_TIME_FROM: Duration = Duration::from_millis(100);

/// `a`, `a and b`, `a, b and c`.
pub(crate) fn either_and(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The run's screen: every failure's report, then the footer.
pub fn screen(run: &Run) -> Screen {
    let mut screen = Screen::new();
    // With `--full`, each path the tests took, by route (area 17,
    // "Coverage by path"; chunk E1b); otherwise the footer counts them.
    if run.full {
        for block in paths(run) {
            screen.push(block);
        }
    }
    let root = run.root.as_deref();
    let repeats = run.fault_repeats();
    for (result, repeat) in run.results.iter().zip(repeats) {
        if let Some(failure) = &result.failure {
            screen.push(Block::report(report(
                &result.test,
                failure,
                root,
                repeat.is_some(),
                run.full,
            )));
        }
    }
    // What passed but should change: a recording of an older prompt.
    if !run.alerts.is_empty() {
        screen.push(Block::Alerts(
            run.alerts
                .iter()
                .map(|alert| {
                    let digest = |version: &str| {
                        version
                            .rsplit_once('@')
                            .map_or(version, |(_, digest)| digest)
                            .to_string()
                    };
                    format!(
                        "`{}`'s recording `{}` was made from an older prompt ({}, now {}): its answer may no longer be what the model says",
                        alert.prompt,
                        alert.name,
                        digest(&alert.recorded),
                        digest(&alert.now)
                    )
                })
                .collect(),
        ));
    }
    if run.unopened > 0 {
        let (tests, were) = match run.unopened {
            1 => ("1 page test".to_string(), "wasn't"),
            n => (format!("{n} page tests"), "weren't"),
        };
        screen.push(Block::Alerts(vec![format!(
            "{tests} {were} run: a page is opened in Chrome, and none is here. Install it, or name one with the variable `{}`",
            crate::pages::VARIABLE
        )]));
    }
    screen.push(footer(run));
    if run.failed() == 0
        && let Some(alert) = run.alerts.first()
    {
        screen.push(Block::Hint {
            command: alert.next(),
            reason: "records it again from the prompt now".to_string(),
        });
    }
    screen
}

/// Each failed test's report as the run's screen shows it, by the test's
/// key, in the order they ran: what the keyboard view opens with `o`.
/// Each is whole, since it is read on its own rather than after the
/// report it would repeat.
pub fn reports(run: &Run) -> Vec<(String, Block)> {
    let root = run.root.as_deref();
    run.results
        .iter()
        .filter_map(|result| {
            let failure = result.failure.as_ref()?;
            Some((
                result.test.key.clone(),
                Block::report(report(&result.test, failure, root, false, true)),
            ))
        })
        .collect()
}

/// Each path the run's tests took, a table for each route: the path's
/// number, how it was answered, its key and the first test that took it,
/// with how many more did (`2354  200  pk_bf714e0857520468  welcomes Ada
/// back  +1 more`). The test's sentence is what is cut to fit.
fn paths(run: &Run) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut table: Option<Table> = None;
    for path in run.paths() {
        if table.as_ref().and_then(|table| table.heading.as_deref()) != Some(path.route.as_str()) {
            blocks.extend(table.take().map(Block::Table));
            let mut started = Table::new(["path", "answered", "key", "tests"])
                .right(0)
                .cut(3);
            started.heading = Some(path.route.clone());
            table = Some(started);
        }
        let first = path.tests.first().cloned().unwrap_or_default();
        let tests = match path.tests.len() {
            0 | 1 => Cell::text(first),
            n => Cell::text(first).then(format!("+{} more", n - 1)),
        };
        table = table.map(|table| {
            table.row(vec![
                Cell::text(path.path.clone()),
                Cell::text(path.answer()),
                Cell::text(path.key.clone()),
                tests,
            ])
        });
    }
    blocks.extend(table.map(Block::Table));
    blocks
}

/// The run's footer: `✗ 1 failed  87 passed · 88 tests in 2.4 s`.
pub fn footer(run: &Run) -> Block {
    let failed = run.failed();
    let passed = run.passed();
    let ran = run.results.len();
    let mut facts = Vec::new();
    if failed > 0 && passed > 0 {
        facts.push(Fact::plain(format!("{passed} passed")));
    }
    // The tests the project wrote by kind, and those generated for its
    // routes apart (area 13, "Tests generated for each route").
    let mut kinds: Vec<(TestKind, usize)> = Vec::new();
    let generated = run
        .results
        .iter()
        .filter(|result| result.test.generated())
        .count();
    for result in run.results.iter().filter(|result| !result.test.generated()) {
        match kinds.iter_mut().find(|(kind, _)| *kind == result.test.kind) {
            Some((_, n)) => *n += 1,
            None => kinds.push((result.test.kind, 1)),
        }
    }
    kinds.sort();
    // What `--affected` measured the change against.
    if let Some(since) = &run.selection.affected {
        facts.push(Fact::plain(format!("since {since}")));
    }
    let mut counts: Vec<String> = if ran < run.total() {
        vec![format!("{ran} of {}", count(run.total(), "test", "tests"))]
    } else {
        let mut counts: Vec<String> = kinds
            .iter()
            .map(|(kind, n)| {
                count(
                    *n,
                    &format!("{} test", kind.word()),
                    &format!("{} tests", kind.word()),
                )
            })
            .collect();
        if generated > 0 {
            counts.push(count(generated, "generated test", "generated tests"));
        }
        counts
    };
    // How many ways through the app the tests took (area 17, "Coverage
    // by path"; chunk E1b); `--full` lists them.
    let paths = run.paths().len();
    if paths > 0 {
        counts.push(count(paths, "path", "paths"));
    }
    if run.elapsed >= SHOW_TIME_FROM
        && let Some(last) = counts.last_mut()
    {
        last.push_str(&format!(" in {:.1} s", run.elapsed.as_secs_f64()));
    }
    facts.extend(counts.into_iter().map(Fact::plain));
    if failed > 0 {
        Block::summary(Outcome::Failure, format!("{failed} failed"), facts)
            .with_plain_headline("test failed")
    } else {
        Block::summary(Outcome::Success, format!("{passed} passed"), facts)
            .with_plain_headline("tested")
    }
}

fn report(
    test: &Test,
    failure: &TestFailure,
    root: Option<&str>,
    repeat: bool,
    full: bool,
) -> Report {
    let mut groups = Vec::new();
    // The crash the run was made with, first, since everything after
    // happened because of it (chunk 7.5d).
    let mut first = Vec::new();
    if let Some(crash) = &failure.crash {
        first.push(Item::Field(Field::new(
            "crash",
            vec![Text::Prose(crash.text())],
        )));
    }
    // A subscriber's delivery that failed for good between the test's
    // steps: which one, before what it failed with (chunk 6.11).
    if let Some(delivery) = &failure.delivery {
        first.push(Item::Field(Field::new(
            "delivery",
            vec![Text::Prose(format!(
                "`{}` to subscriber `{}` {} on attempt {} of {}",
                delivery.event,
                delivery.subscriber,
                if delivery.diverged {
                    "stopped as diverged"
                } else {
                    "failed for good"
                },
                delivery.attempt,
                delivery.attempts
            ))],
        )));
    }
    if !first.is_empty() {
        groups.push(first);
    }
    // What it failed with follows in the same block.
    let joined = !groups.is_empty() && !matches!(failure.detail, Detail::Assertion(_));
    match &failure.detail {
        Detail::Assertion(assertion) => {
            groups.push(vec![Item::Diagram(diagram(assertion))]);
            let values = assertion_fields(assertion, root);
            if !values.is_empty() {
                groups.push(values);
            }
        }
        Detail::Failure(info) => {
            // What happened names a callable, so it wraps rather than
            // being cut.
            let mut items = vec![Item::Field(Field::new(
                "failure",
                vec![Text::Prose(info.subject.clone())],
            ))];
            items.extend(failure_items(info, root));
            groups.push(items);
        }
        Detail::Fault(info) => groups.push(fault_items(info, root, repeat)),
        Detail::Fake(info) => groups.push(vec![
            Item::Field(Field::new("fake", vec![Text::Prose(info.subject())])),
            Item::Field(Field::new("reason", vec![Text::Prose(info.reason())])),
            Item::Field(Field::new("next", vec![Text::Prose(info.next())])),
        ]),
        Detail::Recording(info) => {
            let mut items = vec![Item::Field(Field::new(
                "decode",
                vec![Text::Prose(info.subject.clone())],
            ))];
            if let (Some(recorded), Some(written)) = (&info.recorded, &info.written) {
                items.push(Item::Field(Field::value("recorded", recorded.as_str())));
                items.push(Item::Field(Field::new(
                    "written",
                    vec![Text::value_in(Token::Failure, written.clone())],
                )));
            }
            items.push(Item::Field(Field::new(
                "reason",
                vec![Text::Prose(info.reason.clone())],
            )));
            items.push(Item::Field(Field::new(
                "next",
                vec![Text::Prose(info.next.clone())],
            )));
            groups.push(items);
        }
        Detail::Page(info) => groups.push(vec![
            Item::Field(Field::new("page", vec![Text::Prose(info.subject.clone())])),
            Item::Field(Field::new("reason", vec![Text::Prose(info.reason.clone())])),
            Item::Field(Field::new("next", vec![Text::Prose(info.next.clone())])),
        ]),
        Detail::Generated(info) => groups.push(vec![
            Item::Field(Field::new(
                "request",
                vec![Text::Prose(format!("`{}` {}", info.request, info.does))],
            )),
            Item::Field(Field::value("expected", info.expected.as_str())),
            Item::Field(Field::new(
                "got",
                vec![Text::value_in(Token::Failure, info.got.clone())],
            )),
            Item::Field(Field::new(
                "reason",
                vec![Text::Prose(format!(
                    "`jadpo test` generates this test from `{}`'s declarations, and the API's OpenAPI document says how a client is answered; the route answered otherwise.",
                    info.route
                ))],
            )),
            Item::Field(Field::new(
                "next",
                vec![Text::Prose(format!(
                    "This is a fault in Jadpo, not in your code: report it at {} with this output (human)",
                    jadpo_runtime::BUG_REPORT_URL
                ))],
            )),
        ]),
    }
    if joined && groups.len() > 1 {
        let rest = groups.remove(1);
        groups[0].extend(rest);
    }
    let mut last = what_ran(&failure.what_ran, full);
    if !failure.kept.is_empty() {
        last.push(Item::Field(Field::new(
            "data",
            vec![Text::Prose(format!(
                "kept as {} (--keep-failed)",
                failure.kept.join(", ")
            ))],
        )));
    }
    if let Some(trace) = &failure.trace {
        last.push(Item::Field(Field::new(
            "trace",
            vec![Text::Command(format!("jadpo trace {trace}"))],
        )));
    }
    last.extend([
        Item::Field(Field::value("rule", failure.rule.id)),
        Item::Field(Field::new(
            "rerun",
            vec![Text::Command(failure.rerun.clone())],
        )),
    ]);
    groups.push(last);
    Report {
        subject: test.name.clone(),
        location: Some(format!(
            "{}:{}",
            shown_path(root, &failure.location.path),
            failure.location.line
        )),
        groups,
    }
}

/// How many lines of what ran a report shows without `--full`: the last
/// ones, nearest where the test failed.
const RAN_SHOWN: usize = 20;

/// The widest a line of what ran's left column is padded to.
const RAN_COLUMN: usize = 36;

/// What ran, the test's clock and how its fakes were used (area 13, "What
/// a failed test reports"; chunk W3): the lines before its data, trace,
/// rule and rerun.
fn what_ran(what: &WhatRan, full: bool) -> Vec<Item> {
    let mut items = Vec::new();
    if !what.steps.is_empty() {
        let skipped = if full {
            0
        } else {
            what.steps.len().saturating_sub(RAN_SHOWN)
        };
        let shown = &what.steps[skipped..];
        let left = |step: &Step| format!("{}{} {}", "  ".repeat(step.depth), step.kind, step.name);
        let column = shown
            .iter()
            .map(|step| left(step).chars().count())
            .max()
            .unwrap_or(0)
            .min(RAN_COLUMN);
        let mut lines = Vec::new();
        if skipped > 0 {
            lines.push(Text::value_in(
                Token::Muted,
                format!(
                    "… {} before; --full shows them",
                    count(skipped, "line", "lines")
                ),
            ));
        }
        for step in shown {
            let indent = "  ".repeat(step.depth);
            let (said, tone) = outcome(step, what.clock.as_ref().map(|clock| clock.at.as_str()));
            let mut runs = vec![
                (format!("{indent}{} ", step.kind), Some(Token::Muted)),
                (step.name.clone(), None),
            ];
            if !said.is_empty() {
                let pad = column.saturating_sub(left(step).chars().count()) + 2;
                runs.push((" ".repeat(pad), None));
                runs.push((said, tone));
            }
            lines.push(Text::Value(runs));
        }
        items.push(Item::Field(Field::new("what ran", lines)));
    }
    if let Some(clock) = &what.clock {
        let mut runs = vec![(clock.at.clone(), None)];
        if let Some(from) = &clock.from {
            runs.push((format!(", moved on from {from}"), Some(Token::Muted)));
        }
        items.push(Item::Field(Field::new("clock", vec![Text::Value(runs)])));
    }
    if !what.fakes.is_empty() {
        let column = what
            .fakes
            .iter()
            .map(|fake| fake.operation.chars().count())
            .max()
            .unwrap_or(0);
        items.push(Item::Field(Field::new(
            "fakes",
            what.fakes
                .iter()
                .map(|fake| {
                    Text::Value(vec![
                        (format!("{:<column$}  ", fake.operation), None),
                        (
                            format!("{} scripted, {} used", fake.scripted, fake.called),
                            Some(Token::Muted),
                        ),
                    ])
                })
                .collect(),
        )));
    }
    items
}

/// What a line of what ran says of how it went, and in which colour: only
/// failures and retries are coloured (CLI design language, "Traces"). A
/// retry on the day the test's clock, `clock`, shows is at a time of day.
fn outcome(step: &Step, clock: Option<&str>) -> (String, Option<Token>) {
    let code = step.code.as_deref().unwrap_or_default();
    let (said, tone) = match (step.kind.as_str(), step.ended.as_str()) {
        ("then", state) => {
            let event = step.event.as_deref().unwrap_or_default();
            let (how, tone) = match state {
                "succeeded" => ("succeeded".to_string(), Some(Token::Muted)),
                "retrying" => (
                    match step.retry_at.as_deref() {
                        Some(at) => format!("retry at {}", time_of_day(at, clock)),
                        None => "to be retried".to_string(),
                    },
                    Some(Token::Warning),
                ),
                "failed" => ("failed for good".to_string(), Some(Token::Failure)),
                "diverged" => ("stopped as diverged".to_string(), Some(Token::Failure)),
                "outcome_unknown" => (
                    "outcome unknown, held for an operator".to_string(),
                    Some(Token::Decision),
                ),
                "given_back" => ("given back after a crash".to_string(), Some(Token::Warning)),
                other => (other.replace('_', " "), Some(Token::Muted)),
            };
            (format!("on {event}, {how}"), tone)
        }
        (_, "failed") => (format!("failed {code}"), Some(Token::Failure)),
        (_, "fault") => (format!("fault {code}"), Some(Token::Failure)),
        (_, "open") => ("didn't finish".to_string(), Some(Token::Muted)),
        ("call", _) => ("answered".to_string(), Some(Token::Muted)),
        ("query" | "write", _) => (
            step.rows
                .map(|rows| count(rows as usize, "row", "rows"))
                .unwrap_or_default(),
            Some(Token::Muted),
        ),
        _ if !step.emitted.is_empty() => {
            let events: Vec<String> = step
                .emitted
                .iter()
                .map(|(event, n)| format!("{n} {event}"))
                .collect();
            (
                format!("{} emitted", either_and(&events)),
                Some(Token::Muted),
            )
        }
        _ => (String::new(), Some(Token::Muted)),
    };
    let said = match (step.times, said.is_empty()) {
        (1, _) => said,
        (n, true) => format!("{n} times"),
        (n, false) => format!("{said} ({n} times)"),
    };
    (said, tone)
}

/// `at`, an instant, as its time of day when it is on the day `clock`
/// shows: `18:00:30` for `2026-10-20T18:00:30Z` on 2026-10-20.
fn time_of_day(at: &str, clock: Option<&str>) -> String {
    match (
        at.split_once('T'),
        clock.and_then(|clock| clock.split_once('T')),
    ) {
        (Some((day, time)), Some((today, _))) if day == today => {
            time.trim_end_matches('Z').to_string()
        }
        _ => at.to_string(),
    }
}

fn diagram(assertion: &AssertionFailure) -> Diagram {
    Diagram {
        lines: assertion
            .lines
            .iter()
            .map(|line| DiagramLine {
                source: line.source.clone(),
                continues: line.continues,
                marks: line
                    .marks
                    .iter()
                    .map(|(column, value, root)| Mark {
                        column: *column,
                        value: value.clone(),
                        tone: root.then_some(Token::Failure),
                    })
                    .collect(),
            })
            .collect(),
    }
}

fn assertion_fields(assertion: &AssertionFailure, root: Option<&str>) -> Vec<Item> {
    let mut items = Vec::new();
    if let Some(expected) = &assertion.expected {
        items.push(Item::Field(Field::value("expected", expected.as_str())));
    }
    if let Some(actual) = &assertion.actual {
        // Only the wrong value takes the failure colour.
        let runs = match &assertion.returned {
            Some(value) => vec![
                ("returned ".to_string(), None),
                (value.clone(), Some(Token::Failure)),
            ],
            None => vec![(actual.clone(), Some(Token::Failure))],
        };
        items.push(Item::Field(Field::new("actual", vec![Text::Value(runs)])));
    }
    if !assertion.diff.is_empty() {
        let lines = assertion
            .diff
            .iter()
            .map(|change| {
                let (tone, rest) = match change.mark {
                    ChangeMark::Changed => (
                        Token::Warning,
                        vec![
                            (
                                format!(
                                    " {}: expected {}, actual ",
                                    change.path,
                                    change.expected.as_deref().unwrap_or_default()
                                ),
                                None,
                            ),
                            (
                                change.actual.clone().unwrap_or_default(),
                                Some(Token::Failure),
                            ),
                        ],
                    ),
                    ChangeMark::Extra => (
                        Token::Success,
                        vec![
                            (format!(" {}: ", change.path), None),
                            (
                                change.actual.clone().unwrap_or_default(),
                                Some(Token::Failure),
                            ),
                            (", only in actual".to_string(), None),
                        ],
                    ),
                    ChangeMark::Missing => (
                        Token::Failure,
                        vec![(
                            format!(
                                " {}: {}, only in expected",
                                change.path,
                                change.expected.as_deref().unwrap_or_default()
                            ),
                            None,
                        )],
                    ),
                };
                let mut runs = vec![(change.mark.symbol().to_string(), Some(tone))];
                runs.extend(rest);
                Text::Value(runs)
            })
            .collect();
        items.push(Item::Field(Field::new("diff", lines)));
    }
    if let Some(instead) = &assertion.instead {
        items.extend(failure_items(instead, root));
    }
    items
}

fn at(items: &mut Vec<Item>, located: &Option<Located>, root: Option<&str>) {
    if let Some(located) = located {
        // A path is never cut: one too long for its line gets its own.
        items.push(Item::Field(Field::new(
            "at",
            vec![Text::Place(format!(
                "{}:{}:{}",
                shown_path(root, &located.path),
                located.line,
                located.column
            ))],
        )));
        if !located.source.is_empty() {
            items.push(Item::Frame(Frame {
                line: located.line,
                source: located.source.clone(),
                column: located.column.saturating_sub(1),
                length: located.length,
                label: located.label.clone(),
            }));
        }
    }
}

fn failure_items(info: &FailureInfo, root: Option<&str>) -> Vec<Item> {
    let mut items = Vec::new();
    at(&mut items, &info.at, root);
    if let Some(reason) = &info.reason {
        items.push(Item::Field(Field::new(
            "reason",
            vec![Text::Prose(reason.clone())],
        )));
    }
    items.push(Item::Field(Field::value("code", info.code.as_str())));
    if let Some(kind) = &info.kind {
        items.push(Item::Field(Field::value(
            "kind",
            format!("FailureKind.{kind}"),
        )));
    }
    if let Some(message) = &info.message {
        items.push(Item::Field(Field::new(
            "message",
            vec![Text::Prose(message.clone())],
        )));
    }
    if !info.client.is_empty() {
        items.push(Item::Field(Field::value(
            "client",
            fields_text(info.client.iter().map(|(name, value)| (name, value))),
        )));
    }
    if !info.internal.is_empty() {
        items.push(Item::Field(Field::value(
            "internal",
            fields_text(info.internal.iter().map(|(name, value)| (name, value))),
        )));
    }
    if !info.cause.is_empty() {
        items.push(Item::Field(Field::new(
            "cause",
            info.cause.iter().cloned().map(Text::Prose).collect(),
        )));
    }
    if !info.path.is_empty() {
        items.push(Item::Field(Field::new(
            "path",
            vec![Text::Path(info.path.clone())],
        )));
    }
    items
}

/// A fault's lines; `repeat`, one an earlier report here says the same of,
/// points back rather than saying why and what next again (chunk A14).
fn fault_items(info: &FaultInfo, root: Option<&str>, repeat: bool) -> Vec<Item> {
    let mut items = vec![Item::Field(Field::new(
        "fault",
        vec![Text::Prose(info.subject.clone())],
    ))];
    at(&mut items, &info.at, root);
    if repeat {
        items.push(Item::Field(Field::new(
            "reason",
            vec![Text::Prose("As the first fault above".to_string())],
        )));
        return items;
    }
    if let Some(reason) = &info.reason {
        items.push(Item::Field(Field::new(
            "reason",
            vec![Text::Prose(reason.clone())],
        )));
    }
    if let Some(next) = &info.next {
        items.push(Item::Field(Field::new(
            "next",
            vec![Text::Prose(next.clone())],
        )));
    }
    if !info.stack.is_empty() {
        items.push(Item::Field(Field::new(
            "stack",
            info.stack
                .iter()
                .map(|frame| {
                    let place = format!(
                        "{}:{}",
                        shown_path(root, &frame.location.path),
                        frame.location.line
                    );
                    let callable = match frame.repeats {
                        1 => frame.callable.clone(),
                        n => format!("{} ({n} times)", frame.callable),
                    };
                    Text::Pair(place, callable)
                })
                .collect(),
        )));
    }
    items
}
