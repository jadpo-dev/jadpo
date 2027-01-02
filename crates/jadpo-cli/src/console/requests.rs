//! The requests `jadpo dev` answered (area 17, "The developer console";
//! chunk V1): the list, newest first; those that failed, grouped by what
//! went wrong and where, faults before refusals; and the routes and
//! queries that take longest, which nothing calls too slow.

use std::collections::BTreeMap;

use jadpo_std::email::escape_html as esc;
use serde_json::Value;

use super::{Kept, Page, RIGHT, SAYS, Shown, WARNS, WRONG, command, counted, failed, row, time};

/// A request's name in a list: `POST /todos/0192…/done`, or what `jadpo
/// call` ran.
pub(super) fn name(document: &Value) -> String {
    match document["call"]["name"].as_str() {
        Some(called) => format!("call {called}"),
        None => format!(
            "{} {}",
            document["method"].as_str().unwrap_or_default(),
            crate::dev::shorten(document["path"].as_str().unwrap_or_default())
        ),
    }
}

/// What it is one of: its route, or the callable `jadpo call` ran.
fn kind(document: &Value) -> String {
    document["route"]
        .as_str()
        .map_or_else(|| name(document), str::to_string)
}

/// The address of a request's trace.
pub(super) fn address(document: &Value) -> Option<String> {
    Some(format!("/requests/{}", document["requestId"].as_str()?))
}

pub(super) fn ms(value: &Value) -> String {
    value
        .as_u64()
        .map_or_else(|| "–".to_string(), |ms| format!("{ms} ms"))
}

/// How it ended, in words and its colour.
pub(super) fn ended(document: &Value) -> String {
    let status = document["status"].as_u64().unwrap_or_default();
    let code = document["code"].as_str().unwrap_or_default();
    if failed(document) {
        format!("<span class=\"bad\">{status} {}</span>", esc(code))
    } else if document["call"].is_object() {
        "ok".to_string()
    } else {
        status.to_string()
    }
}

/// What its line is flagged with.
fn flags(document: &Value) -> Vec<String> {
    let flags = &document["flags"];
    let mut out = Vec::new();
    let queries = flags["queries"].as_u64().unwrap_or_default();
    if queries > 1 {
        out.push(format!("{queries} queries"));
    }
    if flags["unindexed"]
        .as_array()
        .is_some_and(|names| !names.is_empty())
    {
        out.push("no index".to_string());
    }
    out
}

fn line(kept: &Kept, document: &Value) -> String {
    let mut more = vec![
        time(document["at"].as_str().unwrap_or_default(), true),
        ended(document),
    ];
    let flags = flags(document);
    if !flags.is_empty() {
        more.push(format!(
            "<span class=\"warn\">▲ {}</span>",
            flags.join(" · ")
        ));
    }
    if let Some(trace) = document["traceId"].as_str() {
        more.extend(
            kept.mails
                .iter()
                .filter(|mail| mail.trace.as_deref() == Some(trace))
                .map(|mail| format!("sent {}", esc(&mail.id))),
        );
    }
    row(
        if failed(document) { WRONG } else { RIGHT },
        &esc(&name(document)),
        &ms(&document["ms"]),
        &more.join(" · "),
        address(document).as_deref(),
    )
}

/// The list, or those of it `only` names: `failed` or `flagged`.
pub(super) fn list(kept: &Kept, only: &str) -> Shown {
    if kept.requests.is_empty() {
        return Shown::new(
            Page::Requests,
            format!(
                "<h1>No requests yet</h1><p class=\"lead\">Each request your app answers while <code>jadpo dev</code> runs is listed here. Your app is at <a href=\"{app}\">{app}</a>.</p>{}",
                command("In a terminal:", "jadpo traces"),
                app = esc(&kept.app),
            ),
        );
    }
    let flagged = |one: &Value| !flags(one).is_empty();
    let choices: String = [
        ("", "All", kept.requests.len()),
        (
            "failed",
            "Failed",
            kept.requests.iter().filter(|one| failed(one)).count(),
        ),
        (
            "flagged",
            "Flagged",
            kept.requests.iter().filter(|one| flagged(one)).count(),
        ),
    ]
    .iter()
    .map(|(word, says, count)| {
        format!(
            "<li><a href=\"/{}\"{}>{says} {count}</a></li>",
            if word.is_empty() {
                String::new()
            } else {
                format!("?only={word}")
            },
            if only == *word {
                " aria-current=\"true\""
            } else {
                ""
            }
        )
    })
    .collect();
    let lines: String = kept
        .requests
        .iter()
        .rev()
        .filter(|one| match only {
            "failed" => failed(one),
            "flagged" => flagged(one),
            _ => true,
        })
        .map(|one| line(kept, one))
        .collect();
    let lines = match (lines.is_empty(), only) {
        (false, _) => format!("<ul class=\"rows\">{lines}</ul>"),
        (true, "failed") => "<p class=\"lead\">None of them failed.</p>".to_string(),
        (true, _) => {
            "<p class=\"lead\">None of them ran several queries, or one no index serves.</p>"
                .to_string()
        }
    };
    Shown::new(
        Page::Requests,
        format!(
            "<h1>Requests</h1><ul class=\"choices\" aria-label=\"Which requests\">{choices}</ul>{lines}{}",
            command("In a terminal:", "jadpo traces"),
        ),
    )
}

// --- errors -------------------------------------------------------------------------

/// Where a failed request went wrong: where its failure was raised or its
/// fault happened, else where its route is declared.
fn place(document: &Value) -> Option<&str> {
    document["failure"]["place"]
        .as_str()
        .or_else(|| document["fault"]["frames"][0].as_str())
        .or_else(|| document["routePlace"].as_str())
}

/// Requests that failed the same way in the same place.
struct Same<'k> {
    code: &'k str,
    place: &'k str,
    count: usize,
    last: &'k Value,
}

pub(super) fn errors(kept: &Kept) -> Shown {
    let mut faults: BTreeMap<(&str, &str), Same<'_>> = BTreeMap::new();
    let mut refusals = BTreeMap::new();
    for document in kept.requests.iter().filter(|one| failed(one)) {
        let broke =
            !document["fault"].is_null() || document["status"].as_u64().unwrap_or_default() >= 500;
        let code = document["code"].as_str().unwrap_or("failed");
        let place = place(document).unwrap_or_default();
        let same = if broke { &mut faults } else { &mut refusals }
            .entry((code, place))
            .or_insert(Same {
                code,
                place,
                count: 0,
                last: document,
            });
        same.count += 1;
        same.last = document;
    }
    if faults.is_empty() && refusals.is_empty() {
        return Shown::new(
            Page::Errors,
            format!(
                "<h1>No errors</h1><p class=\"lead\">{}</p>{}",
                if kept.requests.is_empty() {
                    "Your app hasn't been asked for anything yet."
                } else {
                    "Every request kept was answered without one."
                },
                command("In a terminal:", "jadpo traces"),
            ),
        );
    }
    let mut first = None;
    let mut group = |heading: &str, found: BTreeMap<(&str, &str), Same<'_>>| {
        let mut found: Vec<Same<'_>> = found.into_values().collect();
        found.sort_by_key(|same| std::cmp::Reverse(same.count));
        let Some(top) = found.first() else {
            return String::new();
        };
        if first.is_none() {
            first = top.last["requestId"].as_str().map(str::to_string);
        }
        let lines: String = found
            .iter()
            .map(|same| {
                let last = same.last;
                let mut more = String::new();
                if !same.place.is_empty() {
                    more.push_str(&esc(same.place));
                    more.push_str("<br>");
                }
                more.push_str(&format!(
                    "Last in {} at {}",
                    esc(&name(last)),
                    time(last["at"].as_str().unwrap_or_default(), true)
                ));
                row(
                    WRONG,
                    &esc(same.code),
                    &counted(same.count, "time", "times"),
                    &more,
                    address(last).as_deref(),
                )
            })
            .collect();
        format!("<h2>{heading}</h2><ul class=\"rows\">{lines}</ul>")
    };
    let faults = group("Faults: something broke", faults);
    let refusals = group("Refusals: your app said no", refusals);
    let why = first.map_or_else(String::new, |id| {
        command("In a terminal:", &format!("jadpo why {}", start(kept, &id)))
    });
    Shown::new(
        Page::Errors,
        format!("<h1>Errors, by where they happened</h1>{faults}{refusals}{why}"),
    )
}

/// The start of a request's id that names it alone, at least `req_` and
/// four digits, as `jadpo dev`'s lines show one.
pub(super) fn start(kept: &Kept, id: &str) -> String {
    (8..id.len())
        .filter_map(|end| id.get(..end))
        .find(|start| {
            kept.requests
                .iter()
                .filter_map(|one| one["requestId"].as_str())
                .filter(|other| other.starts_with(start))
                .all(|other| other == id)
        })
        .unwrap_or(id)
        .to_string()
}

// --- slow ---------------------------------------------------------------------------

/// How long one route or query has taken, each time it ran.
#[derive(Default)]
struct Times<'k> {
    all: Vec<u64>,
    slowest: u64,
    /// The request it took longest in.
    last: Option<&'k Value>,
}

impl<'k> Times<'k> {
    fn add(&mut self, ms: u64, document: &'k Value) {
        self.all.push(ms);
        if self.last.is_none() || ms > self.slowest {
            self.slowest = ms;
            self.last = Some(document);
        }
    }

    /// The middle one of them: half took no longer.
    fn typical(&self) -> u64 {
        let mut all = self.all.clone();
        all.sort_unstable();
        all.get(all.len().saturating_sub(1) / 2)
            .copied()
            .unwrap_or_default()
    }
}

pub(super) fn slow(kept: &Kept) -> Shown {
    let mut routes: BTreeMap<String, Times<'_>> = BTreeMap::new();
    let mut queries: BTreeMap<String, Times<'_>> = BTreeMap::new();
    let mut unindexed = std::collections::BTreeSet::new();
    for document in &kept.requests {
        if let Some(ms) = document["ms"].as_u64() {
            routes.entry(kind(document)).or_default().add(ms, document);
        }
        for span in crate::trace::spans(document) {
            if let ("read", Some(name), Some(ms)) = (
                span["kind"].as_str().unwrap_or_default(),
                span["name"].as_str(),
                span["ms"].as_u64(),
            ) {
                queries
                    .entry(name.to_string())
                    .or_default()
                    .add(ms, document);
            }
        }
        unindexed.extend(
            document["flags"]["unindexed"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str),
        );
    }
    if routes.is_empty() {
        return Shown::new(
            Page::Slow,
            format!(
                "<h1>Nothing to time yet</h1><p class=\"lead\">The routes and queries that take longest are listed here once your app has answered a request.</p>{}",
                command("In a terminal:", "jadpo traces"),
            ),
        );
    }
    let group = |found: BTreeMap<String, Times<'_>>, one: &str, many: &str| -> String {
        let mut found: Vec<(u64, String, Times<'_>)> = found
            .into_iter()
            .map(|(name, times)| (times.typical(), name, times))
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then(b.2.slowest.cmp(&a.2.slowest)));
        let most = found
            .iter()
            .map(|(_, _, times)| times.slowest)
            .max()
            .unwrap_or_default()
            .max(1);
        let lines: String = found
            .iter()
            .map(|(typical, name, times)| {
                let bar = format!(
                    "<span class=\"bars\" aria-hidden=\"true\"><i style=\"width:{}%\"></i><i style=\"width:{}%\"></i></span>",
                    times.slowest * 100 / most,
                    typical * 100 / most,
                );
                let no_index = many == "times" && unindexed.contains(name.as_str());
                let warning = if no_index {
                    "<span class=\"warn\">no index serves it</span> · "
                } else {
                    ""
                };
                row(
                    if no_index { WARNS } else { SAYS },
                    &esc(name),
                    &format!("{typical} ms"),
                    &format!(
                        "{bar}{warning}{}, slowest {} ms",
                        counted(times.all.len(), one, many),
                        times.slowest
                    ),
                    times.last.and_then(address).as_deref(),
                )
            })
            .collect();
        format!("<ul class=\"rows\">{lines}</ul>")
    };
    let queries = if queries.is_empty() {
        "<p class=\"lead\">No request has run a query yet.</p>".to_string()
    } else {
        group(queries, "time", "times")
    };
    Shown::new(
        Page::Slow,
        format!(
            "<h1>Slowest first</h1><p class=\"lead\">The time is the typical one: half took no longer. The grey bar is the slowest, and each opens it.</p><h2>Routes</h2>{}<h2>Queries</h2>{queries}{}",
            group(routes, "request", "requests"),
            command("In a terminal:", "jadpo traces --slower-than 200ms"),
        ),
    )
}
