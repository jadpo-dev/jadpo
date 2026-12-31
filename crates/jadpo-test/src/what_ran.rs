//! What a failed test's report tells besides its failure (area 13, "What
//! a failed test reports"; chunk W3): what ran, the test's trace in short,
//! each action, query, write and provider call nested as it ran, with each
//! delivery between its steps under a `then` line; the clock it ended at;
//! and how each operation its `fakes:` scripts was used.
//!
//! It is made from what the runtime kept of the run
//! ([`jadpo_runtime::test_run::WhatRan`]), the same whichever executor ran
//! the test, and a run's record keeps each delivery and the clock too, so
//! the differential run holds the executors to it.

use jadpo_runtime::Sources;
use jadpo_runtime::fakes::Usage;
use jadpo_runtime::spans::{Ended, Kind, Span};
use jadpo_runtime::test_run;
use jadpo_runtime::{Frame, Places};

use crate::outcome::{Detail, TestFailure};
use crate::{Test, TestKind};

/// What a failed test's report tells besides its failure.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WhatRan {
    /// The trace in short, a line each, in the order they ran.
    pub steps: Vec<Step>,
    /// The test's clock when it ended, for a test that isn't pure.
    pub clock: Option<Clock>,
    /// How each operation the test's `fakes:` scripts was used, but the
    /// one a fake's failure names already.
    pub fakes: Vec<FakeUse>,
}

/// One line of what ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// How deep it ran: 0 for a step of the test or a delivery.
    pub depth: usize,
    /// `action`, `fixture`, `query`, `write`, `call` or `then`, a delivery.
    pub kind: String,
    /// `place_order`, `Order.get`, `couriers.bookings.create`, or for a
    /// delivery its subscriber.
    pub name: String,
    /// Where it is written, `file:line`, when it has a place.
    pub place: Option<String>,
    /// The records a query gave or a write wrote.
    pub rows: Option<u64>,
    /// How it ended: `value`, `failed`, `fault` or `open`; for a
    /// delivery, `succeeded`, `retrying`, `failed`, `diverged`,
    /// `outcome_unknown` or `given_back`.
    pub ended: String,
    /// The failure's code, or the fault's kind.
    pub code: Option<String>,
    /// The events it emitted, by type as written, with how many of each.
    pub emitted: Vec<(String, usize)>,
    /// For a delivery: its event, the attempt it was and, for one to be
    /// tried again, when.
    pub event: Option<String>,
    pub attempt: Option<u32>,
    pub retry_at: Option<String>,
    /// How many times it ran in a row, the same each time.
    pub times: usize,
}

/// A test's clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clock {
    /// When it ended.
    pub at: String,
    /// When it started, when `clock.advance` moved it on since.
    pub from: Option<String>,
}

/// How an operation the test's `fakes:` scripts was used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeUse {
    pub operation: String,
    pub scripted: usize,
    pub called: usize,
}

/// `failure`, with what ran of `ran`, a run of `test`, told on it.
pub(crate) fn tell(
    failure: Option<Box<TestFailure>>,
    test: &Test,
    ran: &test_run::Ran,
    places: &Places,
    sources: &dyn Sources,
) -> Option<Box<TestFailure>> {
    let mut failure = failure?;
    let named = match &failure.detail {
        Detail::Fake(info) => Some(info.operation.as_str()),
        _ => None,
    };
    failure.what_ran = told(test, &ran.what_ran, &ran.usage, named, places, sources);
    Some(failure)
}

fn told(
    test: &Test,
    ran: &test_run::WhatRan,
    usage: &[Usage],
    named: Option<&str>,
    places: &Places,
    sources: &dyn Sources,
) -> WhatRan {
    let clock = (!matches!(
        test.kind,
        TestKind::Pure | TestKind::Recording | TestKind::Page
    ))
    .then(|| Clock {
        at: jadpo_std::format_instant(ran.clock_ms),
        from: (ran.started_ms != ran.clock_ms).then(|| jadpo_std::format_instant(ran.started_ms)),
    });
    let fakes = usage
        .iter()
        .filter(|usage| Some(usage.operation.as_str()) != named)
        .map(|usage| FakeUse {
            operation: usage.operation.clone(),
            scripted: usage.scripted,
            called: usage.called,
        })
        .collect();
    WhatRan {
        steps: folded(steps(ran, places, sources)),
        clock,
        fakes,
    }
}

/// Each span and delivery of `ran` as a line, in the order they ran.
fn steps(ran: &test_run::WhatRan, places: &Places, sources: &dyn Sources) -> Vec<Step> {
    let spans = ran.spans.as_slice();
    let mut out = Vec::new();
    let mut attempts = ran.attempts.iter().peekable();
    let mut within: Option<std::ops::Range<usize>> = None;
    for (at, span) in spans.iter().enumerate() {
        while let Some(attempt) = attempts.next_if(|attempt| attempt.spans.start <= at) {
            out.push(delivery(attempt));
            within = Some(attempt.spans.clone());
        }
        let under = within.as_ref().is_some_and(|range| range.contains(&at));
        let depth = usize::from(under) + ancestors(spans, at);
        out.push(spanned(span, at, depth, ran, places, sources));
    }
    out.extend(attempts.map(delivery));
    out
}

/// How many spans `at` started inside.
fn ancestors(spans: &[Span], at: usize) -> usize {
    let mut depth = 0;
    let mut parent = spans.get(at).and_then(|span| span.parent);
    while let Some(up) = parent {
        depth += 1;
        parent = spans.get(up as usize).and_then(|span| span.parent);
        if depth > spans.len() {
            break;
        }
    }
    depth
}

fn delivery(attempt: &jadpo_runtime::test_steps::Attempted) -> Step {
    let ended = match attempt.state {
        "pending" => "retrying",
        "given back" => "given_back",
        state => state,
    };
    Step {
        depth: 0,
        kind: "then".to_string(),
        name: attempt.subscriber.clone(),
        place: None,
        rows: None,
        ended: ended.to_string(),
        code: None,
        emitted: Vec::new(),
        event: Some(attempt.event.clone()),
        attempt: attempt.attempt,
        retry_at: attempt.next_ms.map(jadpo_std::format_instant),
        times: 1,
    }
}

fn spanned(
    span: &Span,
    at: usize,
    depth: usize,
    ran: &test_run::WhatRan,
    places: &Places,
    sources: &dyn Sources,
) -> Step {
    let label = span.callable.map(|callable| places.label(callable));
    let (kind, name) = match &span.kind {
        Kind::Action => match label.and_then(|label| label.split_once(' ')) {
            Some((kind, name)) => (kind.to_string(), name.to_string()),
            None => ("action".to_string(), label.unwrap_or("action").to_string()),
        },
        Kind::Read => (
            "query".to_string(),
            match label.and_then(|label| label.strip_prefix("query ")) {
                Some(query) => query.to_string(),
                None => site_name(span, places, sources).unwrap_or_else(|| "read".to_string()),
            },
        ),
        Kind::Write => (
            "write".to_string(),
            site_name(span, places, sources).unwrap_or_else(|| "write".to_string()),
        ),
        Kind::Call {
            connection,
            operation,
        } => ("call".to_string(), format!("{connection}.{operation}")),
    };
    let (ended, code) = match &span.ended {
        Ended::Open => ("open", None),
        Ended::Value => ("value", None),
        Ended::Failed(code) => ("failed", Some(code.clone())),
        Ended::Fault(kind) => ("fault", Some((*kind).to_string())),
    };
    // The events its step kept, each type once with how many.
    let mut emitted: Vec<(String, usize)> = Vec::new();
    for (_, key) in ran
        .emitted
        .iter()
        .filter(|(span, _)| *span == Some(at as u32))
    {
        let name = written(key).to_string();
        match emitted.iter_mut().find(|(seen, _)| *seen == name) {
            Some((_, n)) => *n += 1,
            None => emitted.push((name, 1)),
        }
    }
    Step {
        depth,
        kind,
        name,
        place: span
            .frame()
            .and_then(|frame| places.place(frame))
            .map(|place| format!("{}:{}", place.file, place.line)),
        rows: match span.kind {
            Kind::Read | Kind::Write => span.rows,
            _ => None,
        },
        ended: ended.to_string(),
        code,
        emitted,
        event: None,
        attempt: None,
        retry_at: None,
        times: 1,
    }
}

/// The name an identity key is written with: `OrderPlaced` for `type
/// kitchen.OrderPlaced`.
fn written(key: &str) -> &str {
    let name = key.split_once(' ').map_or(key, |(_, name)| name);
    name.rsplit('.').next().unwrap_or(name)
}

/// What the code at `span`'s site calls, as written: `Order.get` from
/// `attempt Order.get(order.id)`.
fn site_name(span: &Span, places: &Places, sources: &dyn Sources) -> Option<String> {
    let frame: Frame = span.frame()?;
    let (file, site) = places.site(frame)?;
    let text = sources.text(file)?;
    let text = text.get(site.start as usize..site.end as usize)?.trim();
    let text = text.strip_prefix("attempt ").unwrap_or(text).trim_start();
    let name: String = text
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '.')
        .collect();
    let name = name.trim_end_matches('.');
    (!name.is_empty()).then(|| name.to_string())
}

/// `steps` with each run of the same line, one with no lines under it,
/// told once with how many times it ran.
fn folded(steps: Vec<Step>) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::with_capacity(steps.len());
    for (at, step) in steps.iter().enumerate() {
        let leaf = steps
            .get(at + 1)
            .is_none_or(|next| next.depth <= step.depth);
        if leaf
            && let Some(last) = out.last_mut()
            && same(last, step)
        {
            last.times += 1;
            continue;
        }
        out.push(step.clone());
    }
    out
}

fn same(a: &Step, b: &Step) -> bool {
    Step {
        times: 1,
        ..a.clone()
    } == Step {
        times: 1,
        ..b.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(depth: usize, name: &str) -> Step {
        Step {
            depth,
            kind: "query".to_string(),
            name: name.to_string(),
            place: None,
            rows: Some(1),
            ended: "value".to_string(),
            code: None,
            emitted: Vec::new(),
            event: None,
            attempt: None,
            retry_at: None,
            times: 1,
        }
    }

    #[test]
    fn a_run_of_the_same_line_is_told_once() {
        let steps = vec![
            step(0, "a"),
            step(1, "b"),
            step(1, "b"),
            step(1, "b"),
            step(0, "a"),
        ];
        let folded = folded(steps);
        let told: Vec<(&str, usize)> = folded
            .iter()
            .map(|step| (step.name.as_str(), step.times))
            .collect();
        assert_eq!(told, [("a", 1), ("b", 3), ("a", 1)]);
    }

    #[test]
    fn a_line_with_lines_under_it_is_never_folded_into_the_one_before() {
        let steps = vec![step(0, "a"), step(0, "a"), step(1, "b")];
        let told: Vec<usize> = folded(steps).iter().map(|step| step.times).collect();
        assert_eq!(told, [1, 1, 1]);
    }

    #[test]
    fn an_identity_key_is_shown_as_written() {
        assert_eq!(written("type kitchen.OrderPlaced"), "OrderPlaced");
        assert_eq!(written("type OrderPlaced"), "OrderPlaced");
    }
}
