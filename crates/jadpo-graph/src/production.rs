//! Production path counts (area 17, "Coverage by path", "Production in
//! review" and "Query cost of a change"; chunk E1c): how many requests
//! took each path in production over a stretch of time, exported from a
//! monitoring tool, which `jadpo test` and `jadpo approval` read.
//!
//! The file is someone else's data, so it is read as untrusted: one JSON
//! document of at most [`MOST_BYTES`], `from` and `to` saying when the
//! counts were taken, and each path's key with its counts, at most
//! [`MOST_ROWS`] of them. Nothing else is taken: a member the format
//! doesn't name is refused, so the file holds aggregate numbers only,
//! never a request's contents. Each value is held to its form (a key is
//! `pk_` and sixteen hex digits, a number is decimal digits, a count a
//! whole number), and a problem is said by where it is, in words of
//! Jadpo's own, never by echoing what the file holds.
//!
//! ```json
//! {
//!   "from": "2026-11-23T00:00:00Z",
//!   "to": "2026-11-30T00:00:00Z",
//!   "paths": [
//!     { "path_key": "pk_bf714e0857520468", "path": "2354", "requests": 2700, "failed": 12 }
//!   ]
//! }
//! ```
//!
//! A path is counted by its key, which is the same in any build, so rows
//! of one key from several builds add up. [`place`] reads a counted path
//! against a build's control flow: the route it took and what it ran,
//! once its number, read against one of the build's route tables, gives
//! the same key.

use std::collections::BTreeSet;

use crate::flow::{self, Drawn, DrawnFrame, Flows};
use crate::json::Value;
use crate::manifest::FlowRoute;

/// The largest file read.
pub const MOST_BYTES: usize = 16 * 1024 * 1024;

/// The most rows a file may hold.
pub const MOST_ROWS: usize = 100_000;

/// A day, in milliseconds.
pub const DAY_MS: i64 = 86_400_000;

/// The most digits a path's number is read with: past any path a build
/// numbers.
const MOST_DIGITS: usize = 80;

/// The production counts a file held.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// When the counts start and end, in milliseconds since 1970.
    pub from: i64,
    pub to: i64,
    /// Each path counted, once by key, the busiest first.
    pub paths: Vec<Counted>,
}

/// One path's counts, its rows added up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    /// `pk_` and sixteen hex digits.
    pub key: String,
    /// Each number it was counted under, in the order first given: a
    /// path's number changes when a build adds a route, its key doesn't.
    pub numbers: Vec<String>,
    pub requests: u64,
    /// How many of them ended in a failure or a fault.
    pub failed: u64,
    /// The last time a request took it, when the file says.
    pub last_seen: Option<i64>,
}

impl Counts {
    /// Every request counted.
    pub fn requests(&self) -> u64 {
        self.paths
            .iter()
            .fold(0u64, |sum, path| sum.saturating_add(path.requests))
    }

    /// The whole days the counts cover, at least one.
    pub fn days(&self) -> i64 {
        ((self.to - self.from) / DAY_MS).max(1)
    }

    /// The day the counts end on, `2026-11-30`.
    pub fn last_day(&self) -> String {
        let day = (self.to - 1).max(self.from).div_euclid(DAY_MS);
        jadpo_std::format_date(i32::try_from(day).unwrap_or(0))
    }

    /// `the 7 days to 2026-11-30`: the stretch the counts cover, as a
    /// report says it.
    pub fn stretch(&self) -> String {
        match self.days() {
            1 => format!("the day to {}", self.last_day()),
            days => format!("the {days} days to {}", self.last_day()),
        }
    }

    /// The counts of the path keyed `key`.
    pub fn get(&self, key: &str) -> Option<&Counted> {
        self.paths.iter().find(|path| path.key == key)
    }

    /// Whether the path keyed `key` went unused for the 90 days before
    /// the counts end: they cover that long, and no request took it, or
    /// the last one did before then. A count with no last time is taken
    /// as used, since a candidate for removal is said only when it is
    /// sure.
    pub fn unused_for(&self, key: &str, days: i64) -> bool {
        if self.to - self.from < days * DAY_MS {
            return false;
        }
        match self.get(key) {
            None => true,
            Some(counted) => match counted.last_seen {
                Some(last) => last < self.to - days * DAY_MS,
                None => counted.requests == 0,
            },
        }
    }
}

/// Why a file isn't production path counts: where, and what is wrong
/// there, in Jadpo's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unread {
    /// `paths[3].requests`, or empty for the document.
    pub at: String,
    pub why: String,
}

fn unread(at: impl Into<String>, why: impl Into<String>) -> Unread {
    Unread {
        at: at.into(),
        why: why.into(),
    }
}

/// Reads production path counts from `text`.
pub fn read(text: &str) -> Result<Counts, Unread> {
    if text.len() > MOST_BYTES {
        return Err(unread(
            "",
            format!("it is over {} MB", MOST_BYTES / (1024 * 1024)),
        ));
    }
    let value = crate::json::parse(text).map_err(|problem| {
        // The parser's words are its own: where on which line.
        unread("", format!("it isn't JSON: {problem}"))
    })?;
    let Value::Object(members) = &value else {
        return Err(unread("", "it isn't one JSON object"));
    };
    for name in members.keys() {
        if !matches!(name.as_str(), "from" | "to" | "paths") {
            return Err(unread(
                "",
                format!(
                    "it holds {}, and production counts hold only `from`, `to` and `paths`",
                    member(name)
                ),
            ));
        }
    }
    let from = time(members.get("from"), "from")?;
    let to = time(members.get("to"), "to")?;
    if to <= from {
        return Err(unread("to", "it isn't after `from`"));
    }
    let Some(rows) = members.get("paths").and_then(Value::as_array) else {
        return Err(unread("paths", "it is missing, or isn't a list"));
    };
    if rows.len() > MOST_ROWS {
        return Err(unread(
            "paths",
            format!("it holds more than {MOST_ROWS} rows"),
        ));
    }
    let mut paths: Vec<Counted> = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        let place = format!("paths[{at}]");
        let Value::Object(fields) = row else {
            return Err(unread(place, "it isn't an object"));
        };
        for name in fields.keys() {
            if !matches!(
                name.as_str(),
                "path_key" | "path" | "requests" | "failed" | "last_seen"
            ) {
                return Err(unread(
                    place,
                    format!(
                        "it holds {}, and a path's counts are only `path_key`, `path`, `requests`, `failed` and `last_seen`",
                        member(name)
                    ),
                ));
            }
        }
        let key = match fields.get("path_key").and_then(Value::as_str) {
            Some(key) if is_key(key) => key.to_string(),
            _ => {
                return Err(unread(
                    format!("{place}.path_key"),
                    "it isn't a path's key, `pk_` and sixteen hex digits",
                ));
            }
        };
        let number = match fields.get("path") {
            None | Some(Value::Null) => None,
            Some(Value::Str(number)) if is_number(number) => Some(number.clone()),
            Some(_) => {
                return Err(unread(
                    format!("{place}.path"),
                    "it isn't a path's number, written in decimal as text",
                ));
            }
        };
        let requests = count(fields.get("requests"), &format!("{place}.requests"))?
            .ok_or_else(|| unread(format!("{place}.requests"), "it is missing"))?;
        let failed = count(fields.get("failed"), &format!("{place}.failed"))?.unwrap_or(0);
        if failed > requests {
            return Err(unread(
                format!("{place}.failed"),
                "it is more than `requests`",
            ));
        }
        let last_seen = match fields.get("last_seen") {
            None | Some(Value::Null) => None,
            seen => {
                let seen = time(seen, &format!("{place}.last_seen"))?;
                if seen > to {
                    return Err(unread(format!("{place}.last_seen"), "it is after `to`"));
                }
                Some(seen)
            }
        };
        match paths.iter_mut().find(|path| path.key == key) {
            Some(path) => {
                path.requests = path.requests.saturating_add(requests);
                path.failed = path.failed.saturating_add(failed);
                path.last_seen = path.last_seen.max(last_seen);
                if let Some(number) = number
                    && !path.numbers.contains(&number)
                {
                    path.numbers.push(number);
                }
            }
            None => paths.push(Counted {
                key,
                numbers: number.into_iter().collect(),
                requests,
                failed,
                last_seen,
            }),
        }
    }
    paths.sort_by(|a, b| b.requests.cmp(&a.requests).then(a.key.cmp(&b.key)));
    Ok(Counts { from, to, paths })
}

/// A member the format doesn't name, said without echoing anything that
/// isn't a plain name.
fn member(name: &str) -> String {
    let plain = !name.is_empty()
        && name.len() <= 40
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if plain {
        format!("`{name}`")
    } else {
        "a member with another name".to_string()
    }
}

/// `pk_` and sixteen lower-case hex digits.
pub fn is_key(text: &str) -> bool {
    text.strip_prefix("pk_").is_some_and(|hex| {
        hex.len() == 16
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// Decimal digits, no leading zero but `0` itself.
fn is_number(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MOST_DIGITS
        && text.bytes().all(|b| b.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'))
}

/// A whole number of 0 or more, or nothing when it isn't given.
fn count(value: Option<&Value>, at: &str) -> Result<Option<u64>, Unread> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Int(n)) if *n >= 0 => Ok(Some(*n as u64)),
        Some(_) => Err(unread(at, "it isn't a whole number of 0 or more")),
    }
}

/// An instant, `2026-11-30T00:00:00Z` or with an offset, or a date,
/// `2026-11-30`, read as its midnight in UTC.
fn time(value: Option<&Value>, at: &str) -> Result<i64, Unread> {
    let text = match value {
        Some(Value::Str(text)) => text,
        None => return Err(unread(at, "it is missing")),
        Some(_) => return Err(unread(at, "it isn't text")),
    };
    if let Some(millis) = jadpo_std::instant_millis(text) {
        return Ok(millis);
    }
    if let Some(day) = jadpo_std::date_number(text) {
        return Ok(i64::from(day) * DAY_MS);
    }
    Err(unread(
        at,
        "it isn't a time, written `2026-11-30T00:00:00Z` or `2026-11-30`",
    ))
}

/// What a build's request paths are read against: its control flow,
/// whose routes are the whole project's as `jadpo dev` runs it, and each
/// deployable's route table, since a deployable numbers only its own
/// routes. A path counted in production is read against each in turn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tables {
    pub flow: crate::manifest::ControlFlow,
    pub deployables: Vec<Vec<FlowRoute>>,
}

impl Tables {
    /// Each route table, `jadpo dev`'s first.
    pub fn tables(&self) -> Vec<&[FlowRoute]> {
        let mut out: Vec<&[FlowRoute]> = vec![&self.flow.routes];
        out.extend(self.deployables.iter().map(Vec::as_slice));
        out
    }

    /// `counted` read against these tables: see [`place`].
    pub fn place(&self, counted: &Counted) -> Option<Placed> {
        place(counted, &self.tables(), &self.flow)
    }

    /// As JSON, which [`Tables::read`] reads back.
    pub fn to_value(&self) -> Value {
        let mut out = self.flow.to_value();
        out.set(
            "deployables",
            Value::Array(
                self.deployables
                    .iter()
                    .map(|routes| crate::manifest::routes_value(routes))
                    .collect(),
            ),
        );
        out
    }

    /// Read back from [`Tables::to_value`]'s JSON.
    pub fn read(value: &Value) -> Option<Tables> {
        Some(Tables {
            flow: crate::manifest::ControlFlow::read(value)?,
            deployables: value
                .get("deployables")?
                .as_array()?
                .iter()
                .map(crate::manifest::routes_read)
                .collect::<Option<Vec<_>>>()?,
        })
    }
}

/// A counted path read against a build: the route it took, its number in
/// the first route table given, and the keys of what it ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// The route's key, `route POST /lobby`.
    pub route: String,
    /// Its number in the first route table [`place`] was given, which
    /// `jadpo path` reads against that build.
    pub path: String,
    /// The keys of what it ran: its route, each callable it entered and
    /// each query called on its way.
    pub ran: BTreeSet<String>,
}

/// Reads `counted` against a build whose callables' flows are `flows`,
/// trying each of its route tables in turn, `tables[0]` the one its
/// numbers are given in: `None` when no number of it gives its key, so
/// another build recorded it.
pub fn place<F: Flows>(counted: &Counted, tables: &[&[FlowRoute]], flows: &F) -> Option<Placed> {
    let first = tables.first()?;
    for written in &counted.numbers {
        let Some(number) = jadpo_std::path_ids::Number::parse(written) else {
            continue;
        };
        for table in tables {
            let routes: Vec<(String, Option<String>)> = table
                .iter()
                .map(|route| (route.id.clone(), route.runs.clone()))
                .collect();
            let Ok(read) = flow::read(&number, &routes, flows) else {
                continue;
            };
            if read.key != counted.key {
                continue;
            }
            let Some(route) = table.get(read.route as usize) else {
                continue;
            };
            let mut ran = BTreeSet::new();
            ran.insert(route.id.clone());
            if let Some(root) = &read.root {
                ran_in(&flow::draw(root, flows), &mut ran);
            }
            // The number as the first table numbers its routes; a
            // webhook's places share its key, and differ by what they run.
            let path = match first
                .iter()
                .position(|known| known.id == route.id && known.runs == route.runs)
            {
                Some(at) => {
                    let mut rest = number.clone();
                    rest.take(table.len() as u64);
                    rest.push(first.len() as u64, at as u64);
                    rest.decimal()
                }
                None => written.clone(),
            };
            return Some(Placed {
                route: route.id.clone(),
                path,
                ran,
            });
        }
    }
    None
}

/// The keys of what a drawn frame ran: its callable, each frame it
/// entered and each query it called.
fn ran_in(frame: &DrawnFrame, out: &mut BTreeSet<String>) {
    out.insert(frame.callable.clone());
    lines_ran(&frame.lines, out);
}

fn lines_ran(lines: &[Drawn], out: &mut BTreeSet<String>) {
    for line in lines {
        match line {
            Drawn::Called {
                frame: Some(frame), ..
            } => ran_in(frame, out),
            Drawn::Called { callee, .. } => {
                out.insert(callee.clone());
            }
            Drawn::Ran {
                kind: "query",
                names,
                ..
            } => {
                out.insert(names.clone());
            }
            Drawn::Loop { turns, .. } => {
                for (_, lines) in turns {
                    lines_ran(lines, out);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: &str = "2026-11-30T00:00:00Z";

    fn counts(rows: &str) -> Result<Counts, Unread> {
        read(&format!(
            "{{\"from\": \"2026-11-23\", \"to\": \"{DAY}\", \"paths\": [{rows}]}}"
        ))
    }

    #[test]
    fn rows_of_one_key_add_up_the_busiest_first() {
        let read = counts(
            r#"{"path_key": "pk_3df0b27971c13a61", "path": "86", "requests": 5},
               {"path_key": "pk_bf714e0857520468", "path": "2354", "requests": 20, "failed": 2},
               {"path_key": "pk_3df0b27971c13a61", "path": "87", "requests": 30, "failed": 30}"#,
        )
        .expect("counts");
        assert_eq!(read.days(), 7);
        assert_eq!(read.stretch(), "the 7 days to 2026-11-29");
        assert_eq!(read.requests(), 55);
        assert_eq!(read.paths[0].key, "pk_3df0b27971c13a61");
        assert_eq!(read.paths[0].requests, 35);
        assert_eq!(read.paths[0].failed, 30);
        assert_eq!(read.paths[0].numbers, ["86", "87"]);
        assert_eq!(read.paths[1].failed, 2);
    }

    #[test]
    fn anything_but_aggregate_numbers_is_refused() {
        let refused = |rows: &str| counts(rows).expect_err("refused");
        let problem = refused(
            r#"{"path_key": "pk_3df0b27971c13a61", "requests": 1, "email": "ada@example.com"}"#,
        );
        assert_eq!(problem.at, "paths[0]");
        assert!(problem.why.contains("`email`"), "{problem:?}");
        assert!(!problem.why.contains("ada@"), "{problem:?}");
        // A member's name is said only when it is a plain one.
        let problem =
            refused("{\"path_key\": \"pk_3df0b27971c13a61\", \"requests\": 1, \"\\u001b[31m\": 1}");
        assert!(
            problem.why.contains("a member with another name"),
            "{problem:?}"
        );
        assert_eq!(
            refused(r#"{"path_key": "PK_3df0b27971c13a61", "requests": 1}"#).at,
            "paths[0].path_key"
        );
        assert_eq!(
            refused(r#"{"path_key": "pk_3df0b27971c13a61", "path": 86, "requests": 1}"#).at,
            "paths[0].path"
        );
        assert_eq!(
            refused(r#"{"path_key": "pk_3df0b27971c13a61", "requests": -1}"#).at,
            "paths[0].requests"
        );
        assert_eq!(
            refused(r#"{"path_key": "pk_3df0b27971c13a61", "requests": 1, "failed": 2}"#).at,
            "paths[0].failed"
        );
        assert_eq!(
            refused(
                r#"{"path_key": "pk_3df0b27971c13a61", "requests": 1, "last_seen": "2026-12-25"}"#
            )
            .at,
            "paths[0].last_seen"
        );
        assert_eq!(read("[]").expect_err("refused").at, "");
        assert_eq!(
            read(r#"{"from": "2026-11-30", "to": "2026-11-23", "paths": []}"#)
                .expect_err("refused")
                .at,
            "to"
        );
        let large = "x".repeat(MOST_BYTES + 1);
        assert!(
            read(&large)
                .expect_err("refused")
                .why
                .contains("over 16 MB")
        );
    }

    #[test]
    fn a_path_is_unused_only_when_the_counts_are_sure() {
        let read = read(
            r#"{"from": "2026-08-01", "to": "2026-11-30", "paths": [
                {"path_key": "pk_0000000000000001", "requests": 0},
                {"path_key": "pk_0000000000000002", "requests": 3, "last_seen": "2026-08-15"},
                {"path_key": "pk_0000000000000003", "requests": 3, "last_seen": "2026-11-29"},
                {"path_key": "pk_0000000000000004", "requests": 3}
            ]}"#,
        )
        .expect("counts");
        assert!(read.unused_for("pk_0000000000000001", 90));
        assert!(read.unused_for("pk_0000000000000002", 90));
        assert!(!read.unused_for("pk_0000000000000003", 90));
        assert!(!read.unused_for("pk_0000000000000004", 90));
        assert!(read.unused_for("pk_00000000000000ff", 90));
        // A week's counts judge nothing for 90 days.
        let week = counts(r#"{"path_key": "pk_0000000000000001", "requests": 0}"#).expect("counts");
        assert!(!week.unused_for("pk_00000000000000ff", 90));
    }
}
