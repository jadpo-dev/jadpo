//! `--production <file>` (area 17, "Coverage by path", "Production in
//! review" and "Query cost of a change"; chunk E1c): production path
//! counts, exported from a monitoring tool, given to `jadpo test` and
//! `jadpo approval`. The file is read as untrusted data
//! (`jadpo_graph::production`): aggregate numbers by path key, nothing
//! else, held to their forms and to a size, a problem said by where it is
//! and never by what the file holds.
//!
//! Each counted path is read against a build's route tables, `jadpo
//! dev`'s and each deployable's ([`tables`]), so a count recorded by any
//! deployable of the same source is placed, and its number given as
//! `jadpo path dev` draws it.
//!
//! `jadpo test` lists, beside its run, each path production took that no
//! test takes, the busiest first, and, when the counts cover 90 days, each
//! path the tests take or production once took that production hasn't
//! used for 90 days, as candidates for removal ([`test_view`]):
//!
//! ```text
//! 1 path production took has no test
//!   route        path  requests  failed  key
//!   POST /lobby   114      9318       0  pk_d5442fe42e9ae2fc
//!
//! 1 path production hasn't used for 90 days
//!   route        path  tests           key
//!   POST /lobby    86  refuses nobody  pk_3df0b27971c13a61
//!
//!   traffic   36730 requests in the 90 days to 2026-11-29
//!
//! ✓ 3 passed · 2 route tests · 1 generated test · 2 paths
//! → jadpo path dev 114  draws the busiest path no test takes
//! ```

use std::io::Read as _;
use std::path::Path;

use jadpo_diag::{Decider, Diagnostic, rule};
use jadpo_graph::production::{self, Counts, Tables};
use jadpo_term::{Block, Cell, Json, Table};

use crate::run::Call;

/// The flag.
pub const FLAG: &str = "--production";

/// How long a path must go unused before it is a candidate for removal.
pub const UNUSED_DAYS: i64 = 90;

/// The most rows a list shows without `--full`.
const MOST_SHOWN: usize = 10;

fn problem(message: String, reason: String, next: &str) -> Box<Diagnostic> {
    Box::new(
        Diagnostic::new(&rule::CLI_PRODUCTION_COUNTS, message)
            .reason(reason)
            .next_for(next, Decider::Agent),
    )
}

/// The counts `--production` names, read from `cwd`: `None` without the
/// flag; a file or `-` for standard input.
pub fn given(call: &Call, cwd: &Path) -> Result<Option<Counts>, Box<Diagnostic>> {
    let Some(source) = call.value(FLAG) else {
        if call.flag(FLAG) {
            return Err(problem(
                "`--production` needs a file".to_string(),
                "It names the production path counts exported from your monitoring tool, or `-` to read them from standard input.".to_string(),
                "Give the file, such as `--production paths.json`",
            ));
        }
        return Ok(None);
    };
    let limit = production::MOST_BYTES as u64 + 1;
    let mut bytes = Vec::new();
    let read = if source == "-" {
        std::io::stdin().take(limit).read_to_end(&mut bytes)
    } else {
        std::fs::File::open(cwd.join(source))
            .and_then(|file| file.take(limit).read_to_end(&mut bytes))
    };
    let named = if source == "-" {
        "Standard input".to_string()
    } else {
        format!("`{source}`")
    };
    if let Err(error) = read {
        return Err(problem(
            format!("{named} can't be read"),
            format!("Reading it failed: {error}."),
            "Give the file your monitoring tool's path counts were saved to",
        ));
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return Err(problem(
            format!("{named} isn't production path counts"),
            "It isn't text: production path counts are one JSON document.".to_string(),
            "Export the counts as JSON, each path's key, number and counts",
        ));
    };
    match production::read(&text) {
        Ok(counts) => Ok(Some(counts)),
        Err(unread) => {
            let at = if unread.at.is_empty() {
                "The file".to_string()
            } else {
                format!("`{}`", unread.at)
            };
            Err(problem(
                format!("{named} isn't production path counts"),
                format!(
                    "{at}: {}. Production path counts are aggregate numbers only: `from`, `to`, and for each path its `path_key`, `path`, `requests`, `failed` and `last_seen`.",
                    unread.why
                ),
                "Export only each path's key, number and counts, then run the command again",
            ))
        }
    }
}

/// The route tables a source's request paths are numbered in, `jadpo
/// dev`'s first with every callable's flow, then each deployable's.
pub fn tables(db: &dyn jadpo_db::Db, project: jadpo_db::Project) -> Tables {
    let plan = jadpo_plan::Plan::build(db, project);
    let deployables = jadpo_check::deployables::deployables(db, project)
        .list
        .iter()
        .filter_map(|deployable| jadpo_plan::Plan::for_deployable(db, project, deployable).ok())
        .map(|plan| plan.flow_routes())
        .collect();
    Tables {
        flow: plan.control_flow(),
        deployables,
    }
}

/// One path production took that no test takes.
struct Untested {
    route: String,
    path: String,
    key: String,
    requests: u64,
    failed: u64,
}

/// One path production hasn't used for 90 days.
struct Unused {
    route: String,
    path: String,
    key: String,
    /// The tests that take it, by their sentences.
    tests: Vec<String>,
    last_seen: Option<i64>,
}

/// What `jadpo test --production` adds to a run: the blocks shown before
/// its footer, its `data.production`, and the hint, when there is a path
/// to draw.
pub fn test_view(
    run: &jadpo_test::Run,
    counts: &Counts,
    tables: &Tables,
) -> (Vec<Block>, Json, Option<Block>) {
    let tested = run.paths();
    let label = |key: &str| key.strip_prefix("route ").unwrap_or(key).to_string();
    let mut untested: Vec<Untested> = Vec::new();
    let mut unused: Vec<Unused> = Vec::new();
    let mut unplaced = (0usize, 0u64);
    let judged = counts.to - counts.from >= UNUSED_DAYS * production::DAY_MS;
    for counted in &counts.paths {
        if tested.iter().any(|path| path.key == counted.key) {
            continue;
        }
        let Some(placed) = tables.place(counted) else {
            if counted.requests > 0 {
                unplaced.0 += 1;
                unplaced.1 = unplaced.1.saturating_add(counted.requests);
            }
            continue;
        };
        if judged && counts.unused_for(&counted.key, UNUSED_DAYS) {
            unused.push(Unused {
                route: label(&placed.route),
                path: placed.path.clone(),
                key: counted.key.clone(),
                tests: Vec::new(),
                last_seen: counted.last_seen,
            });
        }
        if counted.requests > 0 {
            untested.push(Untested {
                route: label(&placed.route),
                path: placed.path,
                key: counted.key.clone(),
                requests: counted.requests,
                failed: counted.failed,
            });
        }
    }
    if judged {
        for path in &tested {
            if counts.unused_for(&path.key, UNUSED_DAYS) {
                unused.push(Unused {
                    route: path.route.clone(),
                    path: path.path.clone(),
                    key: path.key.clone(),
                    tests: path.tests.clone(),
                    last_seen: counts.get(&path.key).and_then(|counted| counted.last_seen),
                });
            }
        }
    }
    // A number can pass 64 bits, so a shorter one is the smaller.
    unused.sort_by(|a, b| {
        (a.route.as_str(), a.path.len(), a.path.as_str()).cmp(&(
            b.route.as_str(),
            b.path.len(),
            b.path.as_str(),
        ))
    });
    let mut blocks = Vec::new();
    if !untested.is_empty() {
        let mut table = Table::new(["route", "path", "requests", "failed", "key"])
            .right(1)
            .right(2)
            .right(3);
        table.heading = Some(match untested.len() {
            1 => "1 path production took has no test".to_string(),
            n => format!("{n} paths production took have no test"),
        });
        for path in untested.iter().take(shown(run.full, untested.len())) {
            table = table.row(vec![
                Cell::text(path.route.clone()),
                Cell::text(path.path.clone()),
                Cell::text(path.requests.to_string()),
                Cell::text(path.failed.to_string()),
                Cell::muted(path.key.clone()),
            ]);
        }
        blocks.push(Block::Table(more(table, run.full, untested.len())));
    }
    if !unused.is_empty() {
        let mut table = Table::new(["route", "path", "tests", "key"])
            .right(1)
            .cut(2);
        table.heading = Some(match unused.len() {
            1 => format!("1 path production hasn't used for {UNUSED_DAYS} days"),
            n => format!("{n} paths production hasn't used for {UNUSED_DAYS} days"),
        });
        for path in unused.iter().take(shown(run.full, unused.len())) {
            let tests = match path.tests.as_slice() {
                [] => Cell::muted("–"),
                [first] => Cell::text(first.clone()),
                [first, rest @ ..] => {
                    Cell::text(first.clone()).then(format!("+{} more", rest.len()))
                }
            };
            table = table.row(vec![
                Cell::text(path.route.clone()),
                Cell::text(path.path.clone()),
                tests,
                Cell::muted(path.key.clone()),
            ]);
        }
        blocks.push(Block::Table(more(table, run.full, unused.len())));
    }
    let mut traffic = format!(
        "{} in {}",
        plural(counts.requests(), "request", "requests"),
        counts.stretch()
    );
    if unplaced.1 > 0 {
        traffic.push_str(&format!(
            "; {} on paths this source doesn't have",
            unplaced.1
        ));
    }
    if !judged {
        traffic.push_str(&format!(
            ", too few days to call a path unused for {UNUSED_DAYS}"
        ));
    }
    blocks.push(Block::Fields(vec![("traffic".to_string(), traffic)]));
    let hint = untested.first().map(|path| {
        Block::hint(
            format!("jadpo path dev {}", path.path),
            "draws the busiest path no test takes",
        )
    });
    let mut data = vec![
        (
            "from",
            Json::from(jadpo_std::format_instant(counts.from).as_str()),
        ),
        (
            "to",
            Json::from(jadpo_std::format_instant(counts.to).as_str()),
        ),
        ("days", Json::Int(counts.days())),
        ("requests", count(counts.requests())),
        (
            "untested",
            Json::array(untested.iter().map(|path| {
                Json::object([
                    ("route", Json::from(path.route.as_str())),
                    ("path", Json::from(path.path.as_str())),
                    ("key", Json::from(path.key.as_str())),
                    ("requests", count(path.requests)),
                    ("failed", count(path.failed)),
                ])
            })),
        ),
        ("unusedJudged", judged.into()),
    ];
    // Only when the counts are long enough to judge, each with when it was
    // last seen when the counts say.
    if judged {
        data.push((
            "unused",
            Json::array(unused.iter().map(|path| {
                let mut entry = vec![
                    ("route", Json::from(path.route.as_str())),
                    ("path", Json::from(path.path.as_str())),
                    ("key", Json::from(path.key.as_str())),
                    ("tests", Json::array(path.tests.iter().map(Json::from))),
                ];
                if let Some(at) = path.last_seen {
                    entry.push((
                        "lastSeen",
                        Json::from(jadpo_std::format_instant(at).as_str()),
                    ));
                }
                Json::object(entry)
            })),
        ));
    }
    data.push((
        "unplaced",
        Json::object([
            ("paths", unplaced.0.into()),
            ("requests", count(unplaced.1)),
        ]),
    ));
    let data = Json::object(data);
    (blocks, data, hint)
}

/// How many rows a list shows: every one with `--full`.
fn shown(full: bool, rows: usize) -> usize {
    if full { rows } else { rows.min(MOST_SHOWN) }
}

/// `table` with a row saying how many more `--full` shows, when it shows
/// fewer than `rows`.
fn more(mut table: Table, full: bool, rows: usize) -> Table {
    let hidden = rows - shown(full, rows);
    if hidden == 0 {
        return table;
    }
    // In the last column, the key's, which is as wide.
    let mut row: Vec<Cell> = (0..table.headers.len()).map(|_| Cell::text("")).collect();
    row[0] = Cell::muted("…");
    if let Some(last) = row.last_mut() {
        *last = Cell::muted(format!("{hidden} more with --full"));
    }
    table.rows.push(row);
    table
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn count(n: u64) -> Json {
    Json::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

/// The tables of the project at `root`, for a run that already checked it.
pub fn tables_at(root: &Path) -> Tables {
    let loaded = jadpo_db::load(root);
    tables(&loaded.db, loaded.project)
}
