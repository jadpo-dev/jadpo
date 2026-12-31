//! `jadpo experiments` (area 14, "Commands"; area 16, "Trying versions on
//! visitors"): starts and stops trying a flag's versions on visitors, and
//! says which one to keep once that is likely enough.
//!
//! An experiment is a flag with `experiment:`. It runs while the flag has
//! shares, so starting one gives each version an even share and stopping it
//! takes them away, both logged as `jadpo flags` logs a change. What came of
//! it is worked out by [`jadpo_runtime::analytics::experiments`], the same
//! here as in the log. Nothing is switched without someone running `stop`.
//!
//! ```text
//!   layout         visits  met the goal  share  likely better
//!   classic           280            56    20%              –
//!   wide              280           112    40%           >99%
//!
//! ✓ switch layout to wide  counted from 2026-12-01 until 2026-12-15
//! → jadpo experiments stop layout wide  to give it to everyone
//! ```

use jadpo_check::flags::Flag;
use jadpo_diag::{Diagnostic, rule};
use jadpo_runtime::analytics::InDatabase;
use jadpo_runtime::analytics::experiments::{Reading, Verdict, readings, trials};
use jadpo_term::{Block, Cell, Fact, Json, Outcome, Screen, Table};

use crate::flags::{Project, change, default_name, not_a_value, value_of};
use crate::run::{Call, Reply, quoted};
use crate::schedules::{now, unreadable, where_of};

/// What `jadpo experiments` does.
pub const ACTIONS: &[crate::table::Value] = &[
    crate::table::Value {
        name: "list",
        description: "Show how each experiment stands",
    },
    crate::table::Value {
        name: "start",
        description: "Give each version an even share of visitors",
    },
    crate::table::Value {
        name: "stop",
        description: "Give everyone one version again",
    },
];

fn arguments(
    message: impl Into<String>,
    reason: impl Into<String>,
    next: impl Into<String>,
) -> Reply {
    Reply::failed(
        Diagnostic::new(&rule::CLI_EXPERIMENTS_ARGUMENTS, message)
            .reason(reason)
            .next(next),
    )
}

pub fn experiments(call: &Call) -> Reply {
    let given: Vec<&str> = call.arguments.iter().map(String::as_str).collect();
    let (action, flag, version) = match given.as_slice() {
        [] | ["list"] => ("list", None, None),
        ["start", flag] => ("start", Some(*flag), None),
        ["stop", flag] => ("stop", Some(*flag), None),
        ["stop", flag, version] => ("stop", Some(*flag), Some(*version)),
        [action @ ("start" | "stop")] => {
            return arguments(
                format!("`jadpo experiments {action}` needs a flag"),
                "It acts on one flag with `experiment:`, named as `flags.jadpo` declares it.",
                format!("Run `jadpo experiments {action} <flag>`"),
            );
        }
        ["list", extra, ..] | ["start", _, extra, ..] | ["stop", _, _, extra, ..] => {
            return arguments(
                format!("`jadpo experiments {}` takes no `{extra}`", given[0]),
                "`list` takes nothing, `start` takes a flag, and `stop` takes a flag and the version everyone is to have.",
                "Leave it out",
            );
        }
        [other, ..] => {
            return arguments(
                format!("`{other}` isn't something `jadpo experiments` does"),
                "On its own it shows how each experiment stands; `start` and `stop` act on one.",
                "Run `jadpo experiments`, or `jadpo experiments start <flag>`",
            );
        }
    };
    let project = match Project::load(call, "experiments") {
        Ok(project) => project,
        Err(reply) => return reply,
    };
    let tried: Vec<&Flag> = project
        .flags
        .iter()
        .filter(|flag| flag.experiment.is_some())
        .collect();
    let Some(name) = flag else {
        return list(call, &project, &tried);
    };
    let Some(flag) = tried.iter().find(|flag| flag.name == name) else {
        let names: Vec<&str> = tried.iter().map(|flag| flag.name.as_str()).collect();
        let reason = match names.as_slice() {
            [] => "No flag in `flags.jadpo` has `experiment:`.".to_string(),
            names => format!(
                "The flags with `experiment:` are {}.",
                crate::run::both(&quoted(names.iter()))
            ),
        };
        return arguments(
            format!("`{name}` isn't an experiment"),
            reason,
            format!(
                "Add `experiment: {{ goal: <domain>.<action> }}` to `{name}` in `flags.jadpo`, or name one that has it"
            ),
        );
    };
    let (store, url) = match project.address(call) {
        Ok(found) => found,
        Err(reply) => return reply,
    };
    if action == "start" {
        let shares = even(&flag.values);
        return change(call, flag, (&store, &url), "set", |was| {
            let mut now = was.cloned().unwrap_or_default();
            now.shares = shares;
            Some(now)
        });
    }
    let version = match version.map(|written| (written, value_of(flag, written))) {
        None => None,
        Some((_, Some(value))) => Some(value),
        Some((written, None)) => return not_a_value(flag, written),
    };
    change(call, flag, (&store, &url), "set", |was| {
        let mut now = was.cloned().unwrap_or_default();
        now.shares = Vec::new();
        if version.is_some() {
            now.value = version;
        }
        Some(now)
    })
}

/// Each of `values` with an even share of 100, the first ones taking what is
/// over.
fn even(values: &[String]) -> Vec<(String, u8)> {
    let many = values.len().max(1);
    let (each, over) = (100 / many, 100 % many);
    values
        .iter()
        .enumerate()
        .map(|(at, value)| {
            let share = each + usize::from(at < over);
            (value.clone(), u8::try_from(share).unwrap_or(0))
        })
        .filter(|(_, share)| *share > 0)
        .collect()
}

fn list(call: &Call, project: &Project, tried: &[&Flag]) -> Reply {
    if tried.is_empty() {
        let screen = Screen::new().with(Block::summary(
            Outcome::Success,
            "0 experiments",
            [Fact::plain("no flag has `experiment:`")],
        ));
        let none = Json::array(Vec::<Json>::new());
        return Reply::screen(screen, Json::object([("experiments", none)]));
    }
    let now = now(call);
    let read = match read(call, project, tried, now) {
        Ok(read) => read,
        Err(reply) => return *reply,
    };
    let mut screen = Screen::new();
    let mut data = Vec::new();
    let mut hint = None;
    for flag in tried {
        let name = flag.name.as_str();
        let Some(reading) = read.iter().find(|reading| reading.trial.flag == name) else {
            screen.push(Block::summary(
                Outcome::Success,
                format!("{name} isn't started"),
                [] as [Fact; 0],
            ));
            data.push(Json::object([
                ("flag", Json::from(name)),
                ("state", Json::from("not_started")),
            ]));
            let start = format!("jadpo experiments start {name}");
            hint = hint.or(Some((start, "to try its versions on visitors".to_string())));
            continue;
        };
        let (says, stop) = said(reading);
        screen.push(Block::Table(table(reading)));
        screen.push(Block::summary(
            Outcome::Success,
            says,
            [Fact::plain(when(reading))],
        ));
        if let Some(version) = stop {
            // One that has ended is worth more than one that could begin.
            hint = Some((
                format!("jadpo experiments stop {name} {version}"),
                "to give it to everyone".to_string(),
            ));
        }
        data.push(json(reading));
    }
    if let Some((command, why)) = hint {
        screen.push(Block::hint(command, why));
    }
    Reply::screen(screen, Json::object([("experiments", Json::array(data))]))
}

/// How each of `tried` that has been started stands.
fn read(
    call: &Call,
    project: &Project,
    tried: &[&Flag],
    now: i64,
) -> Result<Vec<Reading>, Box<Reply>> {
    let named: Vec<(String, String)> = tried
        .iter()
        .map(|flag| (flag.name.clone(), default_name(flag)))
        .collect();
    let (store, url) = project.address(call).map_err(Box::new)?;
    let trials = crate::flags::with_database(&store, &url, |database| {
        let named = named.clone();
        Box::pin(async move { trials(database, &named).await })
    })
    .map_err(Box::new)?;
    if trials.is_empty() {
        return Ok(Vec::new());
    }
    // The visits may be counted in another database than the flags are in.
    let (db, of) = (&project.loaded.db, project.loaded.project);
    let Some(counted) = jadpo_check::analytics::store(db, of) else {
        return Err(Box::new(arguments(
            "This project keeps no analytics, so nothing is counted",
            "Which visitors saw each version, and which met the goal, is counted by the app's analytics.",
            "Add `analytics: true` to `application { }` in `app.jadpo`, then run `jadpo check`",
        )));
    };
    let url = match counted == store {
        true => url,
        false => match where_of(call, &project.root, &project.loaded, &counted) {
            Ok(Some(url)) => url,
            Ok(None) => {
                return Err(Box::new(arguments(
                    format!("`jadpo experiments` needs the address of the database `{counted}`"),
                    "The app's analytics are in another database than its flags, and no variable gives its address.",
                    "Run `jadpo config set <the connection's setting>`",
                )));
            }
            Err(reply) => return Err(Box::new(reply)),
        },
    };
    let failed = |error: jadpo_runtime::StoreError| {
        Box::new(Reply::failed(unreadable(
            &rule::ANALYTICS_UNAVAILABLE,
            &counted,
            "analytics",
            &error,
        )))
    };
    let runtime = jadpo_host_native::Runtime::new()
        .map_err(|error| failed(jadpo_runtime::StoreError::Fault(error.to_string())))?;
    url.with(&counted, |database| {
        runtime.block_on(readings(&InDatabase(database), &trials, now))
    })
    .and_then(|read| read)
    .map_err(failed)
}

/// What a reading says to do, and the version to stop with once it has ended.
fn said(reading: &Reading) -> (String, Option<&str>) {
    let usual = reading.trial.usual.as_str();
    let flag = &reading.trial.flag;
    match &reading.verdict {
        Verdict::Wait(_) => (format!("too early to say for {flag}"), None),
        Verdict::Switch(value) => (format!("switch {flag} to {value}"), Some(value)),
        Verdict::Keep => (format!("keep {flag} at {usual}"), Some(usual)),
        Verdict::Nothing => (format!("too few visits to compare {flag}"), Some(usual)),
    }
}

fn when(reading: &Reading) -> String {
    let day = jadpo_std::format_date;
    let first = day(reading.trial.first);
    match (&reading.verdict, reading.ended) {
        (Verdict::Wait(next), _) => format!("counted from {first}, next look {}", day(*next)),
        (_, Some(ended)) => format!("counted from {first} until {}", day(ended)),
        _ => format!("counted from {first}"),
    }
}

/// `part` of `whole` as a percentage, to the nearest one.
fn percent(part: f64, whole: f64) -> Option<String> {
    (whole > 0.0).then(|| format!("{:.0}%", part / whole * 100.0))
}

/// How likely something is, as a percentage that never claims to be sure.
fn likelihood(likely: f64) -> String {
    match (likely * 100.0).round() {
        percent if percent < 1.0 => "<1%".to_string(),
        percent if percent > 99.0 => ">99%".to_string(),
        percent => format!("{percent:.0}%"),
    }
}

fn table(reading: &Reading) -> Table {
    let headers = [
        reading.trial.flag.as_str(),
        "visits",
        "met the goal",
        "share",
        "likely better",
    ];
    let mut table = Table::new(headers).right(1).right(2).right(3).right(4);
    for version in &reading.versions {
        let or_none = |text: Option<String>| text.map_or_else(|| Cell::muted("–"), Cell::text);
        table = table.row(vec![
            Cell::text(version.value.clone()),
            Cell::text(version.visits.to_string()),
            Cell::text(version.met.to_string()),
            or_none(percent(version.met as f64, version.visits as f64)),
            or_none(version.better.map(likelihood)),
        ]);
    }
    table
}

fn json(reading: &Reading) -> Json {
    let day = |day: i32| Json::from(jadpo_std::format_date(day));
    let (state, version) = match &reading.verdict {
        Verdict::Wait(_) => ("running", None),
        Verdict::Switch(value) => ("switch", Some(value.as_str())),
        Verdict::Keep => ("keep", Some(reading.trial.usual.as_str())),
        Verdict::Nothing => ("too_few", None),
    };
    let next = match reading.verdict {
        Verdict::Wait(next) => day(next),
        _ => Json::Null,
    };
    Json::object([
        ("flag", Json::from(reading.trial.flag.as_str())),
        ("state", Json::from(state)),
        ("version", version.map_or(Json::Null, Json::from)),
        ("usual", Json::from(reading.trial.usual.as_str())),
        ("countedFrom", day(reading.trial.first)),
        ("endedOn", reading.ended.map_or(Json::Null, day)),
        ("nextLook", next),
        (
            "versions",
            Json::array(reading.versions.iter().map(|version| {
                // In thousandths, which JSON holds as a whole number.
                let likely = version
                    .better
                    .map(|likely| (likely * 1000.0).round() as i64);
                Json::object([
                    ("version", Json::from(version.value.as_str())),
                    ("visits", Json::from(version.visits)),
                    ("metGoal", Json::from(version.met)),
                    ("betterPerThousand", likely.map_or(Json::Null, Json::from)),
                ])
            })),
        ),
    ])
}
