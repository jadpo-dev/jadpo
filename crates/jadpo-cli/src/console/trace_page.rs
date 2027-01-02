//! One request's trace, or a failed test's (area 17, "The developer
//! console"; chunk V1): what `jadpo trace` prints, each step drawn along
//! the time it took, with the statements it ran under it.
//!
//! Text is shown only as its keyed hash, as the timeline keeps it. What a
//! provider was sent and answered is kept in the call log in full, so the
//! page names the command that prints it instead.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use jadpo_std::email::escape_html as esc;
use serde_json::Value;

use super::requests::{ended, ms, name, start};
use super::{Kept, Page, RIGHT, SAYS, Shown, WRONG, back, command, counted, failed, time};
use crate::trace::{depth, event_name, one_line, shown_param, spans, statement};

/// The trace of the request `id` names: its request id, its trace's id, or
/// a start of either.
pub(super) fn request(root: &Path, kept: &Kept, id: &str) -> Shown {
    let found = (!id.starts_with("t-"))
        .then(|| crate::trace::find(root, id).ok())
        .flatten();
    let Some(document) = found else {
        return Shown::missing(
            Page::Requests,
            "That request isn't kept",
            "The last 500 are, so newer ones may have replaced it. Choose one from the list.",
        );
    };
    let whole = document["requestId"].as_str().unwrap_or_default();
    let id = start(kept, whole);
    let heading = name(&document);
    let facts = [
        format!(
            "{} {}",
            if failed(&document) { WRONG } else { RIGHT },
            ended(&document)
        ),
        ms(&document["ms"]),
        time(document["at"].as_str().unwrap_or_default(), false),
        esc(&crate::trace::caller(&document)),
    ]
    .join(" · ");
    let calls = crate::trace::calls(root, &document);
    let mut steps = String::new();
    if let Some(route) = document["route"].as_str() {
        let total = document["ms"].as_u64();
        let scale = scale(&document);
        steps.push_str(&step(&Step {
            word: "route",
            name: &esc(route),
            ms: total,
            lane: total.map(|ms| (0, ms, "")),
            scale,
            more: document["routePlace"]
                .as_str()
                .map(esc)
                .into_iter()
                .collect(),
            ..Step::default()
        }));
    }
    let under = usize::from(document["route"].is_string());
    steps.push_str(&steps_of(&document, &calls, under));
    steps.push_str(&wrong(&document, under));
    let mut ends = format!(
        "<p class=\"ends\">{}</p>",
        esc(&capital(&crate::trace::outcome(&document)))
    );
    if let Some(path) = document["pathId"].as_str() {
        ends.push_str(&format!(
            "<p class=\"ends\">Took path {}{}</p>",
            esc(path),
            document["pathKey"]
                .as_str()
                .map_or_else(String::new, |key| format!(
                    " <span class=\"muted\">{}</span>",
                    esc(key)
                ))
        ));
    }
    if let Some(trace) = document["traceId"].as_str() {
        for mail in kept
            .mails
            .iter()
            .filter(|mail| mail.trace.as_deref() == Some(trace))
        {
            ends.push_str(&format!(
                "<p class=\"ends\">Sent <a href=\"/mail/{id}\">{subject}</a> to {to}</p>",
                id = esc(&mail.id),
                subject = esc(&mail.subject),
                to = esc(&mail.to)
            ));
        }
    }
    for delivery in crate::trace::deliveries(root, &document) {
        ends.push_str(&then(&document, &delivery));
    }
    let watched = document["route"].as_str().map_or_else(
        || "jadpo watch".to_string(),
        |route| format!("jadpo watch route \"{route}\""),
    );
    let mut commands = command("In a terminal:", &format!("jadpo trace {id}"));
    if failed(&document) {
        commands.push_str(&command("Why it failed:", &format!("jadpo why {id}")));
    }
    if hides(&document) {
        commands.push_str(&format!(
            "<p class=\"hides\">Text is hidden here: each <code>#</code> mark stands for one value, the same wherever it appears. To read the words, start this and make the request again.</p>{}",
            command("With its words:", &watched)
        ));
    }
    Shown::one(
        Page::Requests,
        heading.clone(),
        format!(
            "{}<h1 class=\"code\">{}</h1><p class=\"facts\">{facts}</p><ol class=\"steps\">{steps}</ol>{ends}{commands}",
            back(Page::Requests),
            esc(&heading),
        ),
    )
}

/// The trace of the failed test `id` names.
pub(super) fn test(root: &Path, id: &str) -> Shown {
    let named = id
        .strip_prefix("t-")
        .is_some_and(|digits| digits.bytes().all(|b| b.is_ascii_hexdigit()));
    let found = named.then(|| crate::trace::find(root, id).ok()).flatten();
    let Some(document) = found else {
        return Shown::missing(
            Page::Tests,
            "That test's trace isn't kept",
            "Newer ones may have replaced it. Choose one from the list.",
        );
    };
    let test = &document["test"];
    let heading = test["name"].as_str().unwrap_or("A failed test").to_string();
    let mut facts = vec![
        format!("{WRONG} <span class=\"bad\">failed</span>"),
        esc(test["location"].as_str().unwrap_or_default()),
    ];
    match test["ran"].as_str() {
        Some("compiled") => facts.push("natively compiled".into()),
        Some("workerd") => facts.push("inside workerd".into()),
        _ => {}
    }
    if let Some(crash) = jadpo_test::kept_trace::crash_said(test) {
        facts.push(super::code_spans(&format!("crashed {crash}")));
    }
    let steps = steps_of(&document, &[], 0) + &wrong(&document, 0);
    let steps = if steps.is_empty() {
        "<p class=\"lead\">It failed before any of your code ran.</p>".to_string()
    } else {
        format!("<ol class=\"steps\">{steps}</ol>")
    };
    Shown::one(
        Page::Tests,
        heading.clone(),
        format!(
            "{}<h1>{}</h1><p class=\"facts\">{}</p>{steps}<p class=\"ends\">{}</p>{}",
            back(Page::Tests),
            esc(&heading),
            facts.join(" · "),
            esc(&capital(&crate::trace::outcome(&document))),
            command("In a terminal:", &format!("jadpo trace {id}")),
        ),
    )
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}

/// Whether a statement of it was sent text, which is kept only as a hash.
fn hides(document: &Value) -> bool {
    spans(document)
        .iter()
        .flat_map(|span| span["statements"].as_array().into_iter().flatten())
        .flat_map(|one| one["params"].as_array().into_iter().flatten())
        .any(|param| {
            param
                .as_str()
                .is_some_and(|param| param.contains("hmac-sha256:"))
        })
}

/// A subscriber its events ran, and what it did.
fn then(document: &Value, delivery: &Value) -> String {
    let state = delivery["state"].as_str().unwrap_or_default();
    let (_, _, word) = crate::dev::attempt_state(state);
    let (symbol, class) = match state {
        "succeeded" => (RIGHT, "ok"),
        "failed" | "parked" | "dead" => (WRONG, "bad"),
        _ => (SAYS, ""),
    };
    // Its reads are flagged as its request's are.
    let mut run = delivery.clone();
    if let Some(run) = run.as_object_mut() {
        run.insert("flags".to_string(), document["flags"].clone());
    }
    let steps = steps_of(&run, &[], 0);
    let steps = if steps.is_empty() {
        steps
    } else {
        format!("<ol class=\"steps\">{steps}</ol>")
    };
    format!(
        "<h2>{symbol} Then <span class=\"code\">{subscriber}</span></h2><p class=\"facts\"><span class=\"{class}\">{word}</span> · {ms} · on {event}</p>{steps}",
        subscriber = esc(delivery["subscriber"].as_str().unwrap_or_default()),
        word = esc(word),
        ms = ms(&delivery["ms"]),
        event = esc(event_name(delivery["event"].as_str().unwrap_or_default())),
    )
}

/// The failure or the fault that ended it, and where.
fn wrong(document: &Value, depth: usize) -> String {
    let mut out = String::new();
    if let Some(failure) = document["failure"]["name"].as_str() {
        out.push_str(&step(&Step {
            word: "fail",
            name: &esc(failure),
            class: "bad",
            depth,
            more: document["failure"]["place"]
                .as_str()
                .map(esc)
                .into_iter()
                .collect(),
            ..Step::default()
        }));
    }
    if let Some(fault) = document["fault"].as_object() {
        out.push_str(&step(&Step {
            word: "fault",
            name: &esc(fault
                .get("classification")
                .and_then(Value::as_str)
                .unwrap_or_default()),
            class: "bad",
            depth,
            more: fault
                .get("frames")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(esc)
                .collect(),
            ..Step::default()
        }));
    }
    out
}

/// The time the whole line of a timeline stands for.
fn scale(document: &Value) -> u64 {
    spans(document)
        .iter()
        .filter_map(|span| Some(span["startMs"].as_u64()? + span["ms"].as_u64()?))
        .chain(document["ms"].as_u64())
        .max()
        .unwrap_or_default()
        .max(1)
}

/// One step as it is drawn.
#[derive(Default)]
struct Step<'s> {
    /// What it is: `action`, `query`.
    word: &'s str,
    /// Its name, already escaped.
    name: &'s str,
    class: &'s str,
    depth: usize,
    ms: Option<u64>,
    /// When it started and how long it took, and the colour of its bar.
    lane: Option<(u64, u64, &'s str)>,
    scale: u64,
    /// A line each under it, already escaped.
    more: Vec<String>,
    /// What it ran, already written.
    ran: String,
}

fn step(step: &Step<'_>) -> String {
    let lane = step.lane.map_or_else(String::new, |(start, ms, class)| {
        let scale = step.scale.max(1);
        let left = (start * 1000 / scale).min(1000);
        let width = (ms * 1000 / scale).min(1000 - left);
        format!(
            "<span class=\"lane\" aria-hidden=\"true\"><i class=\"{class}\" style=\"left:min({}%,100% - 3px);width:{}%\"></i></span>",
            tenths(left),
            tenths(width)
        )
    });
    let more: String = step
        .more
        .iter()
        .map(|line| format!("<span class=\"more\">{line}</span>"))
        .collect();
    format!(
        "<li class=\"step\" style=\"--depth:{depth}\"><span class=\"what\"><span class=\"word\">{word}</span> <span class=\"{class}\">{name}</span></span>{lane}<span class=\"figure\">{ms}</span>{more}{ran}</li>",
        depth = step.depth.min(8),
        word = step.word,
        class = step.class,
        name = step.name,
        ms = step.ms.map_or_else(String::new, |ms| format!("{ms} ms")),
        ran = step.ran,
    )
}

fn tenths(value: u64) -> String {
    format!("{}.{}", value / 10, value % 10)
}

/// Each step of `document` nested as it ran, `under` deep: the actions
/// with the changing calls each made, the reads and writes with their
/// statements, and the provider calls. One query run again and again in
/// one place is one step, with how many times.
fn steps_of(document: &Value, calls: &[crate::dev_calls::Entry], under: usize) -> String {
    let all = spans(document);
    let scale = scale(document);
    let kept_steps = document["steps"].as_array().map_or(&[][..], Vec::as_slice);
    let mut calls = calls.iter();
    let mut stepped = BTreeSet::new();
    let mut out = String::new();
    let mut at = 0;
    while let Some(span) = all.get(at) {
        let again = repeats(all, at);
        let run = &all[at..at + again];
        at += again;
        let took = run.iter().filter_map(|one| one["ms"].as_u64()).sum::<u64>();
        let timed = span["ms"].as_u64().map(|_| took);
        let name = span["name"].as_str().unwrap_or_default();
        let mut more = Vec::new();
        let mut ran = String::new();
        let mut class = "";
        let word = match span["kind"].as_str().unwrap_or_default() {
            "read" => "query",
            word => word,
        };
        if again > 1 {
            more.push(format!("run {again} times"));
        }
        let rows: Option<u64> = run.iter().map(|one| one["rows"].as_u64()).sum();
        if let Some(rows) = rows {
            more.push(counted(
                usize::try_from(rows).unwrap_or(usize::MAX),
                "row",
                "rows",
            ));
        }
        if word == "action"
            && let Some(place) = span["place"].as_str()
        {
            more.push(esc(place));
        }
        if let Some(code) = span["code"].as_str() {
            more.push(format!("<span class=\"bad\">{}</span>", esc(code)));
            class = "bad";
        }
        let unindexed = word == "query"
            && document["flags"]["unindexed"]
                .as_array()
                .is_some_and(|names| names.iter().any(|one| one == name));
        if unindexed {
            more.push("<span class=\"warn\">▲ no index serves it</span>".to_string());
        }
        if class.is_empty() && (unindexed || again > 1) {
            class = "warn";
        }
        if word == "call" {
            // The log holds them in the order they were made.
            if let Some(entry) = calls.next() {
                more.push(format!(
                    "{} · {}",
                    esc(&entry.source),
                    esc(&entry.ended.replace('_', " "))
                ));
                ran.push_str(&command(
                    "What was sent:",
                    &format!("jadpo calls show {}", entry.id),
                ));
            }
        }
        for one in span["statements"].as_array().into_iter().flatten() {
            ran.push_str(&statement_of(one));
        }
        if let Some(version) = span["version"].as_object() {
            let part = |key: &str| version.get(key).unwrap_or(&Value::Null).to_string();
            more.push(format!(
                "expected version {}, found {}",
                esc(&part("expected")),
                esc(&part("found"))
            ));
        }
        let end = run
            .iter()
            .filter_map(|one| Some(one["startMs"].as_u64()? + one["ms"].as_u64()?))
            .max();
        let more = if more.is_empty() {
            Vec::new()
        } else {
            vec![more.join(" · ")]
        };
        out.push_str(&step(&Step {
            word,
            name: &if again > 1 {
                format!("{} × {again}", esc(name))
            } else {
                esc(name)
            },
            class: if class == "bad" { "bad" } else { "" },
            depth: under + depth(all, at - again),
            ms: timed,
            lane: span["startMs"]
                .as_u64()
                .zip(end)
                .map(|(start, end)| (start, end.saturating_sub(start), class)),
            scale,
            more,
            ran,
        }));
        // The changing calls it made under a record, once.
        if word == "action" && stepped.insert(name.to_string()) {
            for one in kept_steps.iter().filter(|one| one["action"] == name) {
                out.push_str(&changing_call(one, under + depth(all, at - again) + 1));
            }
        }
    }
    for one in kept_steps {
        if !stepped.contains(one["action"].as_str().unwrap_or_default()) {
            out.push_str(&changing_call(one, under));
        }
    }
    out
}

/// How many steps from `at` are the same read run again in one place, each
/// ending the same and holding nothing.
fn repeats(all: &[Value], at: usize) -> usize {
    let first = &all[at];
    if first["kind"] != "read" {
        return 1;
    }
    let same = all[at..]
        .iter()
        .take_while(|one| {
            ["kind", "name", "site", "parent", "code"]
                .iter()
                .all(|key| one[*key] == first[*key])
        })
        .count();
    // A step inside the last of them is its own.
    let inside = |parent: usize| {
        all.get(parent + 1)
            .is_some_and(|next| next["parent"].as_u64() == Some(parent as u64))
    };
    if same > 1 && inside(at + same - 1) {
        same - 1
    } else {
        same.max(1)
    }
}

/// A changing call and the states its record kept: `2 sheets.put`,
/// `recorded · sent · answered`.
fn changing_call(one: &Value, depth: usize) -> String {
    let state = one["state"].as_str().unwrap_or_default();
    let mut states: Vec<String> = one["trail"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|word| esc(&word.replace('_', " ")))
        .collect();
    let class = match state {
        "failed" => "bad",
        "in_doubt" | "recorded" | "sent" | "diverged" | "outcome_unknown" => "warn",
        _ => "",
    };
    let word = one["code"]
        .as_str()
        .filter(|_| state == "failed")
        .unwrap_or(state);
    states.push(format!(
        "<span class=\"{class}\">{}</span>",
        esc(&word.replace('_', " "))
    ));
    step(&Step {
        word: "step",
        name: &format!(
            "{} {}",
            one["step"].as_u64().unwrap_or_default(),
            esc(one["operation"].as_str().unwrap_or_default())
        ),
        depth,
        more: vec![states.join(" · ")],
        ..Step::default()
    })
}

/// A statement, cut to what it is of, with each value it was sent beside
/// the column it is for, and the whole of it folded away.
fn statement_of(one: &Value) -> String {
    let whole = one_line(one["sql"].as_str().unwrap_or_default());
    let short = match whole.strip_prefix("INSERT INTO ") {
        Some(rest) => format!(
            "INSERT INTO {} …",
            rest.split(' ').next().unwrap_or_default()
        ),
        None => {
            let kept = statement(&whole);
            match (kept.find(" SET "), kept.rfind(" WHERE ")) {
                // What it sets is said by its values' names below.
                (Some(set), Some(held)) if kept.starts_with("UPDATE ") && set < held => {
                    let held = kept[held..].split(" RETURNING ").next().unwrap_or_default();
                    format!("{} SET …{held}", &kept[..set])
                }
                _ => kept,
            }
        }
    };
    let names = columns(&whole);
    let params: String = one["params"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(at, param)| {
            let param = param.as_str().unwrap_or_default();
            let hidden = if param.starts_with("hmac-sha256:") {
                "text "
            } else {
                ""
            };
            format!(
                "\n<span class=\"muted\">${}{}</span> {hidden}{}",
                at + 1,
                names
                    .get(&(at + 1))
                    .map_or_else(String::new, |name| format!(" {}", esc(name))),
                esc(&shown_param(param))
            )
        })
        .collect();
    let folded = if short == whole {
        String::new()
    } else {
        format!(
            "<details><summary>The whole statement</summary><pre>{}</pre></details>",
            esc(&whole)
        )
    };
    format!(
        "<div class=\"sql\"><pre>{}{params}</pre>{folded}</div>",
        esc(&short)
    )
}

/// The column each placeholder of `sql` is for, by its number, where the
/// statement says it plainly: an `INSERT`'s by its place in the list, any
/// other's by what it is compared with or set to.
fn columns(sql: &str) -> BTreeMap<usize, String> {
    let mut out = BTreeMap::new();
    if let Some(rest) = sql.strip_prefix("INSERT INTO ")
        && let Some((_, rest)) = rest.split_once(" (")
        && let Some((names, rest)) = rest.split_once(") ")
        && let Some(rest) = rest
            .strip_prefix("VALUES (")
            .or_else(|| rest.strip_prefix("SELECT "))
    {
        // A conditional insert selects its values where its rule holds.
        let rest = rest.split(" WHERE ").next().unwrap_or(rest);
        for (name, value) in names.split(", ").zip(split(rest)) {
            if let Some((number, _)) = placeholder(value.trim()) {
                out.entry(number)
                    .or_insert_with(|| name.trim_matches('"').to_string());
            }
        }
    }
    for (at, _) in sql.match_indices('$') {
        let Some((number, _)) = placeholder(&sql[at..]) else {
            continue;
        };
        let mut before = &sql[..at];
        // A partial update sets a column only when it was given.
        if let Some(cased) = before.strip_suffix(" THEN ")
            && let Some((set, _)) = cased.rsplit_once("CASE WHEN ")
        {
            before = set;
        }
        let before = before.trim_end_matches([' ', '=', '<', '>']);
        if before.len() == at || !before.ends_with('"') {
            continue;
        }
        if let Some(name) = before[..before.len() - 1].rsplit('"').next() {
            out.entry(number).or_insert_with(|| name.to_string());
        }
    }
    out
}

/// The values of a `VALUES (…)` list, `text` starting inside it.
fn split(text: &str) -> Vec<&str> {
    let (mut depth, mut from) = (0usize, 0usize);
    let mut out = Vec::new();
    for (at, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => {
                out.push(&text[from..at]);
                break;
            }
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&text[from..at]);
                from = at + 1;
            }
            _ => {}
        }
    }
    if depth == 0 && from < text.len() && !text[from..].contains(')') {
        out.push(&text[from..]);
    }
    out
}

/// The number of the placeholder `text` starts with, and what follows.
fn placeholder(text: &str) -> Option<(usize, &str)> {
    let rest = text.strip_prefix('$')?;
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    Some((rest[..end].parse().ok()?, &rest[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_named_by_the_column_it_is_for() {
        let named = |sql: &str| columns(sql).into_iter().collect::<Vec<_>>();
        assert_eq!(
            named(
                "INSERT INTO \"todo\" (\"id\", \"title\", \"at\") VALUES ($1, coalesce($3, 'a'), $2::timestamptz) RETURNING \"id\""
            ),
            [(1, "id".to_string()), (2, "at".to_string())]
        );
        assert_eq!(
            named(
                "UPDATE \"todo\" SET \"status\" = $2 WHERE \"id\" = $1 AND ($3::text IS NULL OR \"n\" >= $4)"
            ),
            [
                (1, "id".to_string()),
                (2, "status".to_string()),
                (4, "n".to_string())
            ]
        );
        assert_eq!(
            named(
                "INSERT INTO \"todo\" (\"id\", \"owner_id\", \"gone\", \"at\") SELECT $1, $2, NULL, $3 WHERE $2 = $4 RETURNING \"id\""
            ),
            [
                (1, "id".to_string()),
                (2, "owner_id".to_string()),
                (3, "at".to_string())
            ]
        );
        assert_eq!(
            named(
                "UPDATE \"todo\" SET \"title\" = CASE WHEN $1 THEN $2 ELSE \"title\" END WHERE \"id\" = $3"
            ),
            [(2, "title".to_string()), (3, "id".to_string())]
        );
    }

    #[test]
    fn a_query_run_again_in_one_place_is_one_step() {
        let read = |name: &str, parent: u64, start: u64| {
            serde_json::json!({ "kind": "read", "name": name, "parent": parent, "site": { "start": 4 },
                "startMs": start, "ms": 2, "rows": 1, "ended": "value", "code": null, "statements": [] })
        };
        let document = serde_json::json!({ "ms": 20, "flags": { "unindexed": ["find_tags"] }, "spans": [
            { "kind": "action", "name": "show_board", "parent": null, "startMs": 0, "ms": 20, "statements": [] },
            read("open_todos", 0, 1), read("find_tags", 0, 4), read("find_tags", 0, 8), read("find_tags", 0, 12),
        ] });
        let steps = steps_of(&document, &[], 1);
        assert_eq!(steps.matches("<li").count(), 3, "{steps}");
        assert!(steps.contains("find_tags × 3"), "{steps}");
        assert!(steps.contains("run 3 times · 3 rows"), "{steps}");
        assert!(
            steps.contains("left:min(20.0%,100% - 3px);width:50.0%"),
            "{steps}"
        );
    }
}
