//! `jadpo analytics` (area 14, "Commands"; area 16, "Analytics"; chunk
//! AN4): how far people get in each journey, what they are refused and how
//! often, what is slow, and how one release or kind of client compares with
//! another. It only reads, through [`jadpo_runtime::analytics::Store`], and
//! what it reads holds nobody's name, address or answers.
//!
//! The screen, designed before it was built (CLI design language, area 14):
//!
//! ```text
//!   days      2026-12-24 to 2026-12-30 (UTC), today so far
//!   visits    1204
//!
//!   journey   reached        times  visits
//!   checkout  address          310     288
//!             payment          201     190
//!             finished         120     118
//!
//!   refused by    code           times  of all  visits
//!   POST /orders  card_declined     41     25%      38
//!
//!   slowest       answered  average  over 1 s
//!   GET /search       2210   840 ms       31%
//!
//! ✓ 1204 visits in 7 days  41 refused · 1 thing changed
//!   → jadpo analytics visits --code card_declined  to follow them
//! ```
//!
//! With `--by release` or `--by client` each table has that column too.
//! `jadpo analytics visits` lists the latest visits, each thing they did in
//! order.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use jadpo_diag::{Diagnostic, rule};
use jadpo_runtime::analytics::store::{Counted, DayRead, Kept, Sum, VISIT, start_of};
use jadpo_runtime::analytics::{
    Answer, CHECK, Change, EXPERIMENT, FINISHED, GOAL, InDatabase, PAGE, PLACES, PRESS, Period,
    Question, ROUTE, STEP, Split, Store, Total, day_of,
};
use jadpo_term::{Block, Cell, Fact, Json, Outcome, Screen, Table};

use crate::run::{Call, Reply};
use crate::schedules::{clock, now, plural, unreadable, where_of};

/// How many days are read when `--days` says nothing, and the most.
const DAYS: i32 = 7;
const MOST_DAYS: i32 = 3 * 365;
/// How many lines of refusals and of slow routes the screen has room for;
/// `--json` gives every one.
const LINES: usize = 10;
/// How many visits are listed.
const VISITS: i64 = 5;

fn arguments(message: impl Into<String>, reason: impl Into<String>, next: &str) -> Reply {
    Reply::failed(
        Diagnostic::new(&rule::CLI_ANALYTICS_ARGUMENTS, message)
            .reason(reason)
            .next(next),
    )
}

/// What is read, and how it is told apart.
struct Asked {
    visits: bool,
    days: i32,
    split: Split,
    code: Option<String>,
}

fn asked(call: &Call) -> Result<Asked, Reply> {
    let visits = match call.arguments.first().map(String::as_str) {
        None => false,
        Some("visits") => true,
        Some(other) => {
            return Err(arguments(
                format!("`jadpo analytics` has no `{other}`"),
                "On its own it shows what people did and what they were refused; `visits` lists the latest visits, each thing in order.",
                "Run `jadpo analytics` or `jadpo analytics visits`",
            ));
        }
    };
    if let Some(extra) = call.arguments.get(1) {
        return Err(arguments(
            format!("`jadpo analytics visits` takes no `{extra}`"),
            "It lists the latest visits, or with `--code` those that met one refusal.",
            "Run `jadpo analytics visits`",
        ));
    }
    let days = match call.value("--days") {
        None => DAYS,
        Some(text) => match text.parse::<i32>() {
            Ok(days) if (1..=MOST_DAYS).contains(&days) => days,
            _ => {
                return Err(arguments(
                    format!("`--days {text}` is no number of days"),
                    format!(
                        "It is a whole number from 1, today alone, to {MOST_DAYS}, as long as the days are kept."
                    ),
                    "Give a number, such as `--days 30`",
                ));
            }
        },
    };
    let split = match call.value("--by") {
        None => Split::None,
        Some("release") => Split::Release,
        Some("client") => Split::Client,
        Some(other) => {
            return Err(arguments(
                format!("Nothing is split by `{other}`"),
                "Numbers are told apart by `release` or by `client`, one at a time.",
                "Run `jadpo analytics --by release` or `--by client`",
            ));
        }
    };
    let code = call.value("--code").map(str::to_string);
    if code.is_some() && !visits {
        return Err(arguments(
            "`--code` chooses among visits",
            "`jadpo analytics` counts every refusal; `jadpo analytics visits` lists visits, and `--code` those that met one.",
            "Run `jadpo analytics visits --code <code>`",
        ));
    }
    Ok(Asked {
        visits,
        days,
        split,
        code,
    })
}

/// Everything the screens are drawn from.
#[derive(Default)]
struct Read {
    days: Vec<DayRead>,
    totals: Vec<Total>,
    visits: Vec<Total>,
    changes: Vec<Change>,
    events: Vec<Kept>,
}

pub fn analytics(call: &Call) -> Reply {
    let asked = match asked(call) {
        Ok(asked) => asked,
        Err(reply) => return reply,
    };
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return crate::fmt::project_needed("analytics");
    };
    let loaded = jadpo_db::load(&root);
    let (db, project) = (&loaded.db, loaded.project);
    if !jadpo_check::analytics::analytics(db, project).on {
        return arguments(
            "This project keeps no analytics",
            "Jadpo counts what an app answers only where `application { }` says `analytics: true`.",
            "Add `analytics: true` to `application { }` in `app.jadpo`, then run `jadpo check`",
        );
    }
    let Some(store) = jadpo_check::analytics::store(db, project) else {
        return arguments(
            "This project has no database to keep analytics in",
            "They are kept in the app's own database, PostgreSQL or D1, and this app has neither, so none are kept.",
            "Give the app a database, or remove `analytics: true`",
        );
    };
    let url = match where_of(call, &root, &loaded, &store) {
        Ok(Some(url)) => url,
        Ok(None) => {
            return arguments(
                format!("`jadpo analytics` needs the address of the database `{store}`"),
                "No variable gives the address of its connection, and no `jadpo dev` is running with one: a connection reads its address from the setting its `url:` names (Configuration), and `--url` names a database directly.",
                "Run `jadpo config set <the connection's setting>`, or add `--url postgresql://…`",
            );
        }
        Err(reply) => return reply,
    };
    let failed = |error: jadpo_runtime::StoreError| {
        Reply::failed(unreadable(
            &rule::ANALYTICS_UNAVAILABLE,
            &store,
            "analytics",
            &error,
        ))
    };
    let runtime = match jadpo_host_native::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => return failed(jadpo_runtime::StoreError::Fault(error.to_string())),
    };
    let now = now(call);
    let read = url
        .with(&store, |database| {
            runtime.block_on(read(&InDatabase(database), &asked, now))
        })
        .and_then(|read| read);
    let read = match read {
        Ok(read) => read,
        Err(error) => return failed(error),
    };
    if asked.visits {
        return visits(&read, &asked, now);
    }
    let plan = jadpo_plan::Plan::build(db, project);
    let journeys: Vec<(String, Vec<String>)> = plan
        .routes()
        .forms
        .iter()
        .map(|form| {
            let steps = form.steps.iter().map(|step| step.name.clone());
            (form.name.clone(), steps.collect())
        })
        .collect();
    shown(&read, &asked, &journeys, now)
}

async fn read(
    store: &dyn Store,
    asked: &Asked,
    now: i64,
) -> Result<Read, jadpo_runtime::StoreError> {
    let today = day_of(now);
    let first = today.saturating_sub(asked.days - 1);
    let mut out = Read::default();
    if let Answer::Days(days) = store.ask(&Question::Days { from: first }).await? {
        out.days = days;
    }
    if asked.visits {
        let question = Question::Latest {
            code: asked.code.clone(),
            most: VISITS,
        };
        if let Answer::Events(events) = store.ask(&question).await? {
            out.events = events;
        }
        return Ok(out);
    }
    let of = |period, to| Question::Totals {
        period,
        from: start_of(first),
        to: start_of(to),
        split: asked.split,
        each: false,
    };
    if let Answer::Totals(totals) = store.ask(&of(Period::Day, today.saturating_add(1))).await? {
        out.totals = totals;
    }
    // Today's are counted now; the days before, once an hour.
    let now_asked = Question::VisitsNow {
        day: today,
        split: asked.split,
    };
    for question in [of(Period::Visits, today), now_asked] {
        if let Answer::Totals(visits) = store.ask(&question).await? {
            out.visits.extend(visits);
        }
    }
    let from = start_of(first);
    if let Answer::Changes(changes) = store.ask(&Question::Changes { from }).await? {
        // An experiment that ended is `jadpo experiments`' to say.
        out.changes = changes
            .into_iter()
            .filter(|change| !change.number.starts_with(EXPERIMENT))
            .collect();
    }
    Ok(out)
}

/// What a line is of: its kind, name and step, and what it is split by.
type Of = (String, String, String, String);

/// The totals of one thing.
#[derive(Default)]
struct Line {
    sum: Sum,
    refused: BTreeMap<String, i64>,
}

fn split_of(of: &Counted, split: Split) -> String {
    match split {
        Split::None => String::new(),
        Split::Release => of.release.clone(),
        Split::Client => of.client.clone(),
    }
}

/// `part` of `whole` as a percentage, never 0% of something or 100% of not
/// quite everything.
fn percent(part: i64, whole: i64) -> String {
    if whole <= 0 || part <= 0 {
        return "0%".to_string();
    }
    match part.saturating_mul(100).saturating_add(whole / 2) / whole {
        0 => "<1%".to_string(),
        100 if part < whole => "99%".to_string(),
        share => format!("{share}%"),
    }
}

fn share(part: i64, whole: i64) -> Json {
    // In tenths of a percent, which JSON holds as a whole number.
    match whole {
        0 => Json::from(0i64),
        _ => Json::from(part.saturating_mul(1000) / whole),
    }
}

/// The days asked of, in words, and whether every visit of them is there.
fn heading(read: &Read, asked: &Asked, now: i64) -> (Vec<(String, String)>, Json) {
    let today = day_of(now);
    let first = today.saturating_sub(asked.days - 1);
    let least = read.days.iter().map(|day| day.share).min();
    let least = least.unwrap_or(PLACES).clamp(1, PLACES);
    let dropped: i64 = read.days.iter().map(|day| day.dropped).sum();
    let cleared = read.days.iter().filter_map(|day| day.cleared_at).max();
    let (from, to) = (jadpo_std::format_date(first), jadpo_std::format_date(today));
    let mut fields = vec![(
        "days".to_string(),
        match first == today {
            true => format!("{to} (UTC), so far"),
            false => format!("{from} to {to} (UTC), today so far"),
        },
    )];
    if least < PLACES {
        fields.push((
            "share".to_string(),
            format!(
                "{} of visits were kept on the busiest day, so visits are about right and not exact",
                percent(i64::from(least), i64::from(PLACES))
            ),
        ));
    }
    if dropped > 0 {
        fields.push((
            "missed".to_string(),
            format!("{dropped}, while the database was slow or down"),
        ));
    }
    let data = Json::object([
        ("from", Json::from(from)),
        ("to", Json::from(to)),
        (
            "visitsKeptPerThousand",
            Json::from(i64::from(least) * 1000 / i64::from(PLACES)),
        ),
        ("visitsEstimated", Json::from(least < PLACES)),
        ("missed", Json::from(dropped)),
        (
            "clearedAt",
            cleared.map_or(Json::Null, |at| Json::from(jadpo_std::format_instant(at))),
        ),
    ]);
    (fields, data)
}

/// Where `step` of the journey `name` comes: as the journey asks, then where
/// the answers are checked, then its end.
fn place(journeys: &[(String, Vec<String>)], name: &str, step: &str) -> usize {
    match step {
        CHECK => usize::MAX - 1,
        FINISHED => usize::MAX,
        _ => journeys
            .iter()
            .find(|(journey, _)| journey == name)
            .and_then(|(_, steps)| steps.iter().position(|held| held == step))
            .unwrap_or(usize::MAX - 2),
    }
}

fn shown(read: &Read, asked: &Asked, journeys: &[(String, Vec<String>)], now: i64) -> Reply {
    let mut lines: BTreeMap<Of, Line> = BTreeMap::new();
    for total in &read.totals {
        let of = &total.of;
        let key = (
            of.kind.clone(),
            of.name.clone(),
            of.step.clone(),
            split_of(of, asked.split),
        );
        let line = lines.entry(key).or_default();
        line.sum.add(total.sum);
        if !of.code.is_empty() {
            *line.refused.entry(of.code.clone()).or_default() += total.sum.count;
        }
    }
    let mut visits: BTreeMap<(Of, String), i64> = BTreeMap::new();
    for total in &read.visits {
        let of = &total.of;
        let key = (
            of.kind.clone(),
            of.name.clone(),
            of.step.clone(),
            split_of(of, asked.split),
        );
        *visits.entry((key, of.code.clone())).or_default() += total.sum.count;
    }
    let visited = |of: &Of, code: &str| {
        let key = (of.clone(), code.to_string());
        visits.get(&key).copied().unwrap_or(0)
    };
    let every: i64 = visits
        .iter()
        .filter(|((of, _), _)| of.0 == VISIT)
        .map(|(_, count)| count)
        .sum();
    let by = match asked.split {
        Split::None => None,
        Split::Release => Some("release"),
        Split::Client => Some("client"),
    };

    let mut reached: Vec<(&Of, &Line)> = lines
        .iter()
        .filter(|(of, _)| [STEP, PAGE, PRESS].contains(&of.0.as_str()))
        .collect();
    reached.sort_by_key(|((kind, name, step, split), line)| {
        (
            [STEP, PAGE, PRESS].iter().position(|held| held == kind),
            name.clone(),
            split.clone(),
            match kind.as_str() {
                STEP => place(journeys, name, step),
                _ => 0,
            },
            std::cmp::Reverse(line.sum.count),
        )
    });
    let mut refused: Vec<(&Of, &str, i64, i64)> = lines
        .iter()
        .filter(|(of, _)| of.0 == ROUTE)
        .flat_map(|(of, line)| {
            let each = line.refused.iter();
            each.map(move |(code, count)| (of, code.as_str(), *count, line.sum.count))
        })
        .collect();
    refused.sort_by_key(|(.., count, _)| std::cmp::Reverse(*count));
    let mut routes: Vec<(&Of, &Line)> = lines.iter().filter(|(of, _)| of.0 == ROUTE).collect();
    let average = |sum: &Sum| sum.ms / sum.count.max(1);
    let slow = |sum: &Sum| sum.count - sum.under[2];
    routes.sort_by_key(|(_, line)| {
        (
            std::cmp::Reverse(slow(&line.sum) * 1000 / line.sum.count.max(1)),
            std::cmp::Reverse(average(&line.sum)),
        )
    });

    let (mut fields, heading) = heading(read, asked, now);
    let with_split = |entries: Vec<(&'static str, Json)>, split: &str| {
        let mut entries = entries;
        if let Some(by) = by {
            entries.push((by, Json::from(split)));
        }
        Json::object(entries)
    };
    let data = Json::object([
        ("days", heading),
        ("visits", Json::from(every)),
        (
            "reached",
            Json::array(reached.iter().map(|(of, line)| {
                let entries = vec![
                    ("kind", Json::from(&of.0)),
                    ("name", Json::from(&of.1)),
                    ("step", Json::from(&of.2)),
                    ("times", Json::from(line.sum.count)),
                    ("visits", Json::from(visited(of, ""))),
                ];
                with_split(entries, &of.3)
            })),
        ),
        (
            "refused",
            Json::array(refused.iter().map(|(of, code, count, answered)| {
                let entries = vec![
                    ("route", Json::from(&of.1)),
                    ("code", Json::from(*code)),
                    ("times", Json::from(*count)),
                    ("answered", Json::from(*answered)),
                    ("perThousand", share(*count, *answered)),
                    ("visits", Json::from(visited(of, code))),
                ];
                with_split(entries, &of.3)
            })),
        ),
        (
            "routes",
            Json::array(routes.iter().map(|(of, line)| {
                let sum = &line.sum;
                let entries = vec![
                    ("route", Json::from(&of.1)),
                    ("answered", Json::from(sum.count)),
                    ("visits", Json::from(visited(of, ""))),
                    ("averageMs", Json::from(average(sum))),
                    ("under100Ms", Json::from(sum.under[0])),
                    ("under300Ms", Json::from(sum.under[1])),
                    ("under1000Ms", Json::from(sum.under[2])),
                    ("under3000Ms", Json::from(sum.under[3])),
                ];
                with_split(entries, &of.3)
            })),
        ),
        (
            "changed",
            Json::array(read.changes.iter().map(|change| {
                Json::object([
                    ("number", Json::from(&change.number)),
                    ("at", Json::from(jadpo_std::format_instant(change.at))),
                    ("detail", detail(&change.detail)),
                ])
            })),
        ),
    ]);

    let mut screen = Screen::new();
    if lines.is_empty() {
        screen.push(Block::Fields(fields));
        screen.push(Block::summary(
            Outcome::Success,
            "Nothing was counted in these days",
            [] as [Fact; 0],
        ));
        return Reply::screen(screen, data);
    }
    fields.push(("visits".to_string(), every.to_string()));
    screen.push(Block::Fields(fields));

    let headers = |of: &[&str]| -> Vec<String> {
        let mut headers: Vec<String> = of.iter().map(ToString::to_string).collect();
        if let Some(by) = by {
            headers.insert(1, by.to_string());
        }
        headers
    };
    let more = usize::from(by.is_some());
    let cells = |mut cells: Vec<Cell>, split: &str| {
        if by.is_some() {
            cells.insert(1, Cell::muted(split));
        }
        cells
    };
    if !reached.is_empty() {
        let mut table = Table::new(headers(&["journey or page", "reached", "times", "visits"]))
            .right(2 + more)
            .right(3 + more);
        let mut before = "";
        for (of, line) in &reached {
            let step = match (of.0.as_str(), of.2.as_str()) {
                (PRESS, step) => format!("pressed {step}"),
                (_, "") => "opened".to_string(),
                (_, step) => step.to_string(),
            };
            let name = match of.1 == before {
                true => String::new(),
                false => of.1.clone(),
            };
            before = &of.1;
            let row = vec![
                Cell::text(name),
                Cell::text(step),
                Cell::text(line.sum.count.to_string()),
                Cell::text(visited(of, "").to_string()),
            ];
            table = table.row(cells(row, &of.3));
        }
        screen.push(Block::Table(table));
    }
    if !refused.is_empty() {
        let of = ["refused by", "code", "times", "of all", "visits"];
        let mut table = Table::new(headers(&of))
            .right(2 + more)
            .right(3 + more)
            .right(4 + more);
        for (of, code, count, answered) in refused.iter().take(LINES) {
            let row = vec![
                Cell::text(of.1.clone()),
                Cell::text(*code),
                Cell::text(count.to_string()),
                Cell::text(percent(*count, *answered)),
                Cell::text(visited(of, code).to_string()),
            ];
            table = table.row(cells(row, &of.3));
        }
        screen.push(Block::Table(table));
    }
    if !routes.is_empty() {
        let mut table = Table::new(headers(&["slowest", "answered", "average", "over 1 s"]))
            .right(1 + more)
            .right(2 + more)
            .right(3 + more);
        for (of, line) in routes.iter().take(LINES) {
            let row = vec![
                Cell::text(of.1.clone()),
                Cell::text(line.sum.count.to_string()),
                Cell::text(format!("{} ms", average(&line.sum))),
                Cell::text(percent(slow(&line.sum), line.sum.count)),
            ];
            table = table.row(cells(row, &of.3));
        }
        screen.push(Block::Table(table));
    }
    if !read.changes.is_empty() {
        let mut table = Table::new(["changed", "from", "what"]);
        for change in read.changes.iter().take(LINES) {
            table = table.row(vec![
                Cell::text(changed(&change.detail)),
                Cell::muted(clock(change.at, now)),
                Cell::muted(change.number.clone()),
            ]);
        }
        screen.push(Block::Table(table));
    }
    let count: i64 = refused.iter().map(|(.., count, _)| count).sum();
    let words = |count: i64, one, many| plural(u64::try_from(count).unwrap_or(0), one, many);
    let mut facts = vec![Fact::plain(format!("{count} refused"))];
    if !read.changes.is_empty() {
        let changes = i64::try_from(read.changes.len()).unwrap_or(i64::MAX);
        facts.push(Fact::problem(words(changes, "change", "changes")));
    }
    let days = words(i64::from(asked.days), "day", "days");
    screen.push(
        Block::summary(
            Outcome::Success,
            format!("{} in {days}", words(every, "visit", "visits")),
            facts,
        )
        .with_plain_headline("analytics"),
    );
    if let Some((_, code, ..)) = refused.first() {
        screen.push(Block::hint(
            format!("jadpo analytics visits --code {code}"),
            "to see what those visits did",
        ));
    }
    Reply::screen(screen, data)
}

/// What a change says of itself, as JSON again.
fn detail(text: &str) -> Json {
    let Ok(serde_json::Value::Object(held)) = serde_json::from_str(text) else {
        return Json::Null;
    };
    Json::object(held.into_iter().map(|(name, value)| {
        let value = match value {
            serde_json::Value::String(text) => Json::from(text),
            serde_json::Value::Number(number) => Json::from(number.as_i64().unwrap_or(0)),
            _ => Json::Null,
        };
        (name, value)
    }))
}

/// A change in a few words: `41 card_declined, 3 expected`.
fn changed(text: &str) -> String {
    let held: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    let number = |name: &str| held.get(name).and_then(serde_json::Value::as_i64);
    let word = |name: &str| held.get(name).and_then(serde_json::Value::as_str);
    let mut out = format!("{}", number("count").unwrap_or(0));
    if let Some(code) = word("code") {
        out.push(' ');
        out.push_str(code);
    }
    out.push_str(&format!(", {} expected", number("expected").unwrap_or(0)));
    for behind in ["release", "client"] {
        if let Some(of) = word(behind) {
            out.push_str(&format!(", mostly {behind} {of}"));
        }
    }
    out
}

/// The latest visits, each thing they did in order.
fn visits(read: &Read, asked: &Asked, now: i64) -> Reply {
    let mut latest: BTreeMap<&str, i64> = BTreeMap::new();
    for event in &read.events {
        let at = latest.entry(&event.visit).or_insert(event.at);
        *at = event.at.max(*at);
    }
    let mut latest: Vec<(&str, i64)> = latest.into_iter().collect();
    latest.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    let of = |visit: &str| {
        let mut events: Vec<&Kept> = read
            .events
            .iter()
            .filter(|held| held.visit == visit)
            .collect();
        events.sort_by_key(|event| (event.at, order(&event.of.kind), event.id));
        events
    };
    let data = Json::object([(
        "visits",
        Json::array(latest.iter().map(|(visit, _)| {
            Json::object([
                ("visit", Json::from(*visit)),
                ("events", Json::array(of(visit).into_iter().map(event_json))),
            ])
        })),
    )]);
    let mut screen = Screen::new();
    if latest.is_empty() {
        let none = match &asked.code {
            Some(code) => format!("No visit that is still kept met `{code}`"),
            None => "No visit is kept".to_string(),
        };
        screen.push(Block::summary(Outcome::Success, none, [] as [Fact; 0]));
        return Reply::screen(screen, data);
    }
    for (visit, _) in &latest {
        let events = of(visit);
        let clients: BTreeSet<&str> = events.iter().map(|held| held.of.client.as_str()).collect();
        let clients: Vec<&str> = clients.into_iter().collect();
        screen.push(Block::Fields(vec![(
            "visit".to_string(),
            format!("{visit} · {}", clients.join(", ")),
        )]));
        let mut table = Table::new(["at", "did", "answered", "took"]).right(3);
        for event in events {
            let answered = match event.of.code.as_str() {
                "" => event.of.status.to_string(),
                code => format!("{} {code}", event.of.status),
            };
            table = table.row(vec![
                Cell::muted(clock(event.at, now)),
                Cell::text(did(&event.of)),
                Cell::text(answered),
                Cell::muted(format!("{} ms", event.ms)),
            ]);
        }
        screen.push(Block::Table(table));
    }
    let count = u64::try_from(latest.len()).unwrap_or(0);
    screen.push(
        Block::summary(
            Outcome::Success,
            format!("The latest {}", plural(count, "visit", "visits")),
            [] as [Fact; 0],
        )
        .with_plain_headline("analytics"),
    );
    Reply::screen(screen, data)
}

/// The order of what one request left: the routes it called, then the page
/// or step that was drawn from them.
fn order(kind: &str) -> usize {
    usize::from(kind != ROUTE)
}

fn did(of: &Counted) -> String {
    match (of.kind.as_str(), of.step.as_str()) {
        (ROUTE, _) => of.name.clone(),
        (PRESS, step) => format!("pressed {step} on {}", of.name),
        (EXPERIMENT, version) => format!("was given {version} of {}", of.name),
        (GOAL, _) => format!("met the goal of {}", of.name),
        (STEP, FINISHED) => format!("finished {}", of.name),
        (STEP, step) => format!("reached {step} in {}", of.name),
        (_, "") => format!("opened {}", of.name),
        (_, step) => format!("opened {} at {step}", of.name),
    }
}

fn event_json(event: &Kept) -> Json {
    Json::object([
        ("at", Json::from(jadpo_std::format_instant(event.at))),
        ("kind", Json::from(&event.of.kind)),
        ("name", Json::from(&event.of.name)),
        ("step", Json::from(&event.of.step)),
        ("status", Json::from(event.of.status)),
        ("code", Json::from(&event.of.code)),
        ("ms", Json::from(event.ms)),
        ("release", Json::from(&event.of.release)),
        ("client", Json::from(&event.of.client)),
        ("signedIn", Json::from(event.signed_in)),
        ("flags", Json::from(&event.flags)),
        ("filledIn", Json::from(&event.filled)),
    ])
}
