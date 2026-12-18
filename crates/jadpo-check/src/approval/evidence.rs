//! What production and the compiler's query counts add to the approval
//! report (area 17, "Production in review" and "Query cost of a change";
//! chunk E1c).
//!
//! - **Traffic.** Given production path counts, each counted path is read
//!   against the before side, the build production runs or one close to
//!   it: the route it took and the declarations it ran, its route, each
//!   action and function it entered and each query it called. A change
//!   touches a path when one of those declarations changed or went. The
//!   report says what share of the requests counted took a path the change
//!   touches, and how often those paths failed; a path the before side
//!   doesn't have, recorded by an older build, is counted apart and isn't
//!   judged.
//! - **Query cost.** The most queries one request of each route, and one
//!   run of each schedule and subscriber, sends, as the query report counts
//!   them on each side: each that rose or fell, with how many requests took
//!   the route in production when counts are given, the busiest first.

use std::collections::BTreeMap;

use jadpo_graph::json::Value;
use jadpo_graph::production::{Counts, Tables};

use super::view::View;

/// What `jadpo approval` gives the report beside the two manifests.
#[derive(Clone, Copy, Debug, Default)]
pub struct Evidence<'a> {
    /// The production path counts given with `--production`.
    pub counts: Option<&'a Counts>,
    /// The before side's control flow and route tables, which the counts
    /// are read against; `None` when the before side couldn't be built for
    /// them, having errors with this compiler.
    pub before: Option<&'a Tables>,
    /// The query report's JSON on each side, whose `runs` the query cost
    /// compares.
    pub queries_before: Option<&'a Value>,
    pub queries_now: Option<&'a Value>,
}

/// How much of what production uses a change touches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Traffic {
    /// When the counts start and end, in milliseconds since 1970.
    pub from: i64,
    pub to: i64,
    pub days: i64,
    /// `the 7 days to 2026-11-29`.
    pub stretch: String,
    /// Every request counted.
    pub requests: u64,
    /// Each path the change touches, the busiest first.
    pub touched: Vec<TouchedPath>,
    /// The paths, and their requests, that the before side doesn't have.
    pub unplaced: (usize, u64),
    /// Why no path was read against the before side, when none could be.
    pub not_judged: Option<String>,
}

/// One path production took that the change touches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TouchedPath {
    /// `POST /lobby`.
    pub route: String,
    /// Its number in the before side's build, as `jadpo dev` numbers it.
    pub path: String,
    pub key: String,
    pub requests: u64,
    pub failed: u64,
    /// The declarations on it that changed or went, as the report names
    /// them: `lobby.salutation_for`.
    pub changed: Vec<String>,
}

impl Traffic {
    /// The requests that took a path the change touches.
    pub fn touched_requests(&self) -> u64 {
        self.touched
            .iter()
            .fold(0u64, |sum, path| sum.saturating_add(path.requests))
    }

    /// How many touched paths failed, and how often between them.
    pub fn failing(&self) -> (usize, u64) {
        self.touched
            .iter()
            .filter(|path| path.failed > 0)
            .fold((0, 0u64), |(paths, failed), path| {
                (paths + 1, failed.saturating_add(path.failed))
            })
    }

    /// What the report says: `touches paths that served 38% of requests
    /// in the 7 days to 2026-11-29; one failed 12 times`.
    pub fn said(&self) -> String {
        if let Some(why) = &self.not_judged {
            return format!("not judged: {why}");
        }
        if self.requests == 0 {
            return format!("no request was counted in {}", self.stretch);
        }
        let touched = self.touched_requests();
        let mut out = if touched == 0 {
            format!("touches no path production took in {}", self.stretch)
        } else {
            format!(
                "touches paths that served {} of requests in {}",
                share(touched, self.requests),
                self.stretch
            )
        };
        match self.failing() {
            (0, _) => {}
            (1, 1) => out.push_str("; one failed once"),
            (1, failed) => out.push_str(&format!("; one failed {failed} times")),
            (paths, failed) => {
                out.push_str(&format!("; {paths} failed {failed} times between them"));
            }
        }
        if self.unplaced.1 > 0 {
            out.push_str(&format!(
                "; {} took paths the before side doesn't have, so aren't judged",
                share(self.unplaced.1, self.requests)
            ));
        }
        out
    }
}

/// `38%`, `under 1%`.
pub fn share(part: u64, whole: u64) -> String {
    if whole == 0 {
        return "0%".to_string();
    }
    let percent = (u128::from(part) * 100 + u128::from(whole) / 2) / u128::from(whole);
    if percent == 0 && part > 0 {
        "under 1%".to_string()
    } else {
        format!("{percent}%")
    }
}

/// The traffic `counts` gives, read against the before side, `tables`,
/// with `was` and `now` the two manifests.
pub fn traffic(
    counts: &Counts,
    tables: Option<&Tables>,
    was: &View<'_>,
    now: &View<'_>,
) -> (Traffic, BTreeMap<String, u64>) {
    let mut traffic = Traffic {
        from: counts.from,
        to: counts.to,
        days: counts.days(),
        stretch: counts.stretch(),
        requests: counts.requests(),
        touched: Vec::new(),
        unplaced: (0, 0),
        not_judged: None,
    };
    // Each route's requests on the before side, by its label.
    let mut by_route: BTreeMap<String, u64> = BTreeMap::new();
    let Some(tables) = tables else {
        traffic.not_judged = Some(
            "the before side has errors with this compiler, so its paths can't be read".into(),
        );
        return (traffic, by_route);
    };
    for counted in &counts.paths {
        let Some(placed) = tables.place(counted) else {
            if counted.requests > 0 {
                traffic.unplaced.0 += 1;
                traffic.unplaced.1 = traffic.unplaced.1.saturating_add(counted.requests);
            }
            continue;
        };
        let route = placed
            .route
            .strip_prefix("route ")
            .unwrap_or(&placed.route)
            .to_string();
        let sum = by_route.entry(route.clone()).or_default();
        *sum = sum.saturating_add(counted.requests);
        let mut changed: Vec<String> = placed
            .ran
            .iter()
            .filter_map(|key| {
                let old = was.get(key)?;
                let moved = match now.get(key) {
                    None => true,
                    Some(new) => new.digest() != old.digest(),
                };
                moved.then(|| old.shown())
            })
            .collect();
        changed.sort();
        changed.dedup();
        if changed.is_empty() || counted.requests == 0 {
            continue;
        }
        traffic.touched.push(TouchedPath {
            route,
            path: placed.path,
            key: counted.key.clone(),
            requests: counted.requests,
            failed: counted.failed,
            changed,
        });
    }
    traffic.touched.sort_by(|a, b| {
        b.requests
            .cmp(&a.requests)
            .then(a.route.cmp(&b.route))
            .then(a.key.cmp(&b.key))
    });
    (traffic, by_route)
}

/// One route, schedule or subscriber whose most queries changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryCost {
    /// `route`, `schedule` or `subscriber`.
    pub runs: String,
    /// `POST /orders`.
    pub name: String,
    pub before: i64,
    pub after: i64,
    /// The requests production sent its route, when counts were given.
    pub requests: Option<u64>,
}

impl QueryCost {
    pub fn added(&self) -> i64 {
        self.after - self.before
    }

    /// `POST /orders`, or `schedule nightly`: a route by its own name.
    pub fn shown(&self) -> String {
        if self.runs == "route" {
            self.name.clone()
        } else {
            format!("{} {}", self.runs, self.name)
        }
    }
}

/// Each route, schedule and subscriber on both sides whose most queries
/// changed, those that rose first, the busiest first among them, then by
/// how many it added.
pub fn query_costs(
    before: &Value,
    now: &Value,
    requests: Option<&BTreeMap<String, u64>>,
) -> Vec<QueryCost> {
    let runs = |report: &Value| -> BTreeMap<String, i64> {
        report
            .get("runs")
            .and_then(Value::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(|run| {
                let label = run.get("runs")?.as_str()?;
                let queries = match run.get("queries")? {
                    Value::Int(queries) => *queries,
                    _ => return None,
                };
                Some((label.to_string(), queries))
            })
            .collect()
    };
    let was = runs(before);
    let is = runs(now);
    let mut out: Vec<QueryCost> = Vec::new();
    for (label, after) in &is {
        let Some((kind, name)) = label.split_once(' ') else {
            continue;
        };
        // An action's queries are counted in each route that runs it.
        if !matches!(kind, "route" | "schedule" | "subscriber") {
            continue;
        }
        let Some(before) = was.get(label) else {
            continue;
        };
        if before == after {
            continue;
        }
        out.push(QueryCost {
            runs: kind.to_string(),
            name: name.to_string(),
            before: *before,
            after: *after,
            requests: requests.map(|by| {
                if kind == "route" {
                    by.get(name).copied().unwrap_or(0)
                } else {
                    0
                }
            }),
        });
    }
    out.sort_by(|a, b| {
        (b.added() > 0)
            .cmp(&(a.added() > 0))
            .then(b.requests.cmp(&a.requests))
            .then(b.added().abs().cmp(&a.added().abs()))
            .then(a.shown().cmp(&b.shown()))
    });
    out
}

/// What the report says of the query costs: `adds 1 to POST
/// /books/{book_id}/borrow (4210 requests)`, the rises first and at most
/// three of each.
pub fn queries_said(costs: &[QueryCost]) -> Option<String> {
    const MOST: usize = 3;
    let part = |costs: Vec<&QueryCost>, verb: &str, to: &str| -> Option<String> {
        if costs.is_empty() {
            return None;
        }
        let mut items: Vec<String> = costs
            .iter()
            .take(MOST)
            .map(|cost| {
                let requests = match cost.requests {
                    Some(1) if cost.runs == "route" => " (1 request)".to_string(),
                    Some(n) if cost.runs == "route" => format!(" ({n} requests)"),
                    _ => String::new(),
                };
                format!("{} {to} {}{requests}", cost.added().abs(), cost.shown())
            })
            .collect();
        if costs.len() > MOST {
            items.push(format!("and {} more", costs.len() - MOST));
        }
        Some(format!("{verb} {}", items.join(", ")))
    };
    let rises: Vec<&QueryCost> = costs.iter().filter(|cost| cost.added() > 0).collect();
    let falls: Vec<&QueryCost> = costs.iter().filter(|cost| cost.added() < 0).collect();
    let said: Vec<String> = [part(rises, "adds", "to"), part(falls, "removes", "from")]
        .into_iter()
        .flatten()
        .collect();
    (!said.is_empty()).then(|| said.join("; "))
}

/// The traffic as the report's JSON writes it.
pub fn traffic_json(traffic: &Traffic) -> Value {
    let mut out = Value::object();
    out.set("from", jadpo_std::format_instant(traffic.from).as_str());
    out.set("to", jadpo_std::format_instant(traffic.to).as_str());
    out.set("days", traffic.days);
    out.set("requests", count(traffic.requests));
    if let Some(why) = &traffic.not_judged {
        out.set("not_judged_because", why.as_str());
    }
    let (failing, failed) = traffic.failing();
    let mut touched = Value::object();
    touched.set("requests", count(traffic.touched_requests()));
    touched.set("failed", count(failed));
    touched.set("failing_paths", failing);
    touched.set(
        "paths",
        traffic
            .touched
            .iter()
            .map(|path| {
                let mut entry = Value::object();
                entry.set("route", path.route.as_str());
                entry.set("path", path.path.as_str());
                entry.set("key", path.key.as_str());
                entry.set("requests", count(path.requests));
                entry.set("failed", count(path.failed));
                entry.set(
                    "changed",
                    path.changed
                        .iter()
                        .map(|name| Value::from(name.as_str()))
                        .collect::<Vec<_>>(),
                );
                entry
            })
            .collect::<Vec<_>>(),
    );
    out.set("touched", touched);
    let mut unplaced = Value::object();
    unplaced.set("paths", traffic.unplaced.0);
    unplaced.set("requests", count(traffic.unplaced.1));
    out.set("unplaced", unplaced);
    out
}

/// The query costs as the report's JSON writes them.
pub fn queries_json(costs: &[QueryCost]) -> Value {
    Value::Array(
        costs
            .iter()
            .map(|cost| {
                let mut entry = Value::object();
                entry.set("runs", cost.runs.as_str());
                entry.set("name", cost.name.as_str());
                entry.set("before", cost.before);
                entry.set("after", cost.after);
                if let Some(requests) = cost.requests {
                    entry.set("requests", count(requests));
                }
                entry
            })
            .collect(),
    )
}

/// A count as JSON: past `i64`, its largest.
fn count(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}
