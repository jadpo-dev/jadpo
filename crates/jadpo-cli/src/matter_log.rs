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
//!   `--by`; with none, `✓ No commands  since 24 h ago`. The action and
//!   command columns cut with `…`; `--json` has each whole.
//! - `--follow` prints the table, then each entry as it is written, one
//!   line in the table's columns and append-only, until it is stopped
//!   (*assumption*: entries are read again each second). With `--json`,
//!   one entry a line.
//! - `simulate <device type>` adds the device and says so: `✓ simulated
//!   Desk plug · 4c1e77a0 · on_off_plug_in_unit`, then the hint `→ jadpo
//!   matter devices show 4c1e77a0  shows its endpoints and clusters`. A
//!   device type Jadpo doesn't know is `cli.matter_arguments`, naming the
//!   nearest. It takes `--label` and no `--deployable`.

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
            let data = crate::telemetry::to_json(&json!({
                "entries": entries.iter().map(shown_entry).collect::<Vec<_>>(),
            }));
            Reply::screen(log_screen(&entries, &query, now), data)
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

/// The log's table of `entries`, as `jadpo matter log` prints it at `now`.
pub fn log_screen(entries: &[Value], query: &Query, now: i64) -> Screen {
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
    Screen::new().with(Block::Table(table)).with(Block::summary(
        Outcome::Success,
        crate::package::plural(entries.len(), "command", "commands"),
        query.facts(entries),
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

/// `jadpo matter log --follow`: the entries since `--since`, then each as
/// it is written, until the command is stopped.
pub fn follow(args: &MatterArgs, query: &Query, env: &Environment) -> u8 {
    let style = Style::detect(env, args.json, args.choice, Stream::Stdout);
    let mut out = std::io::stdout();
    let mut seen: Vec<Value> = Vec::new();
    let mut since = query.since;
    let mut first = true;
    loop {
        let entries = match answer(&args.app, "log", &query.request(since)) {
            Ok(answer) => answer["entries"].as_array().cloned().unwrap_or_default(),
            Err(problem) => {
                let screen = Screen::new().with(Block::diagnostic(&problem, &()));
                let err_style = Style::detect(env, false, args.choice, Stream::Stderr);
                let _ = std::io::stderr().write_all(screen.render(&err_style).as_bytes());
                return 1;
            }
        };
        // Oldest first, each once.
        let fresh: Vec<Value> = entries
            .into_iter()
            .rev()
            .filter(|entry| !seen.contains(entry))
            .collect();
        let now = now_ms();
        if args.json {
            for entry in &fresh {
                let _ = writeln!(out, "{}", shown_entry(entry));
            }
        } else if first {
            let mut newest = fresh.clone();
            newest.reverse();
            let _ = out.write_all(log_screen(&newest, query, now).render(&style).as_bytes());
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
        first = false;
        if let Some(newest) = fresh
            .iter()
            .filter_map(|entry| {
                entry["sent_at"]
                    .as_str()
                    .and_then(jadpo_std::instant_millis)
            })
            .max()
        {
            since = since.max(newest);
        }
        seen.extend(fresh);
        // What a second's entries might repeat.
        seen.retain(|entry| {
            entry["sent_at"]
                .as_str()
                .and_then(jadpo_std::instant_millis)
                .is_some_and(|at| at >= since)
        });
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
