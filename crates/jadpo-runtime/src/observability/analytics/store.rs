//! Where analytics are kept: [`Store`], the one interface to it, and
//! [`InDatabase`], which keeps them in the app's own database. Nothing else
//! reads or writes its tables, so another store can take its place.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_std::SqlType;

use super::{DAY_MS, Event, HOUR_MS, PLACES, code, day_of, place};
use crate::outbox::micros;
use crate::{Database, LocalFuture, Row, SqlValue, StoreError};

/// The most events an app holds, whatever days they are of.
pub const MOST_EVENTS: i64 = 1_000_000;
/// How long the hours, and the days, are kept.
pub const HOURS_KEPT_MS: i64 = 90 * DAY_MS;
pub const DAYS_KEPT_MS: i64 = 3 * 365 * DAY_MS;
/// The times a total counts how many were under, in milliseconds.
pub const UNDER_MS: [u32; 4] = [100, 300, 1_000, 3_000];

/// How many deletes go at once, and the most times one call does.
const DELETE_BATCH: i64 = 5_000;
const DELETE_BATCHES: usize = 400;
/// The most rows one statement writes: SQLite pairs a statement's lists by
/// looking through each for every row.
const ROWS: usize = 500;
const ROWS_ON_SQLITE: usize = 50;

/// How many of one day's events are kept when they are kept for `days` after
/// it, so that every day kept is within [`MOST_EVENTS`].
pub fn most_a_day(days: i32) -> i64 {
    MOST_EVENTS / i64::from(days.max(1) + 1)
}

/// Half of `share`, while that is any.
pub fn halved(share: i32) -> Option<i32> {
    (share > 1).then_some(share / 2)
}

/// What one day is counted with.
#[derive(Clone, PartialEq, Eq)]
pub struct Day {
    /// What its visits' codes are made from: `None` once it is over.
    pub key: Option<String>,
    /// How many in [`PLACES`] of its visits have their events kept.
    pub share: i32,
}

impl std::fmt::Debug for Day {
    /// Never its key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Day")
            .field("share", &self.share)
            .finish_non_exhaustive()
    }
}

/// Which totals one is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Period {
    Hour,
    Day,
    /// A day's visits: how many visits, not how many times.
    Visits,
}

impl Period {
    fn name(self) -> &'static str {
        match self {
            Period::Hour => "hour",
            Period::Day => "day",
            Period::Visits => "visits",
        }
    }
}

/// What totals are told apart by besides what was answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Split {
    #[default]
    None,
    Release,
    Client,
}

impl Split {
    /// Every way there is.
    pub const ALL: [Split; 3] = [Split::None, Split::Release, Split::Client];
}

/// What is counted together.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Counted {
    pub kind: String,
    pub name: String,
    pub step: String,
    pub status: i32,
    pub code: String,
    pub release: String,
    pub client: String,
}

/// How many, and how long they took.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sum {
    pub count: i64,
    pub ms: i64,
    pub under: [i64; 4],
}

impl Sum {
    pub fn add(&mut self, other: Sum) {
        self.count = self.count.saturating_add(other.count);
        self.ms = self.ms.saturating_add(other.ms);
        for (held, more) in self.under.iter_mut().zip(other.under) {
            *held = held.saturating_add(more);
        }
    }
}

/// A line of an answer to [`Question::Totals`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Total {
    /// When it began, when each was asked for apart.
    pub start: Option<i64>,
    pub of: Counted,
    pub sum: Sum,
}

/// An event as it is kept: [`Event`] with its visit's code in place of whose
/// it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub id: [u8; 16],
    pub at: i64,
    pub place: i32,
    pub visit: String,
    pub of: Counted,
    pub ms: i64,
    pub signed_in: bool,
    pub flags: String,
    pub filled: String,
}

/// Events of one day, and what they add to its totals.
#[derive(Clone, Debug, Default)]
pub struct Batch {
    pub day: i32,
    pub events: Vec<Kept>,
    pub totals: BTreeMap<(Period, i64, Counted), Sum>,
    pub dropped: i64,
}

impl Batch {
    /// `events` of `day`, counted with `counted`, answered by `release`.
    pub fn of(day: i32, counted: &Day, events: &[Event], release: &str, dropped: u64) -> Batch {
        let mut batch = Batch {
            day,
            dropped: i64::try_from(dropped).unwrap_or(i64::MAX),
            ..Batch::default()
        };
        for event in events {
            let of = Counted {
                kind: event.kind.to_string(),
                name: event.name.clone(),
                step: event.step.clone(),
                status: i32::from(event.status),
                code: event.code.clone(),
                release: release.to_string(),
                client: event.client.to_string(),
            };
            let one = Sum {
                count: 1,
                ms: i64::from(event.ms),
                under: UNDER_MS.map(|under| i64::from(event.ms < under)),
            };
            for (period, long) in [(Period::Hour, HOUR_MS), (Period::Day, DAY_MS)] {
                let start = event.at.div_euclid(long).saturating_mul(long);
                let key = (period, start, of.clone());
                batch.totals.entry(key).or_default().add(one);
            }
            let visit = match (&counted.key, &event.visitor) {
                (Some(key), Some(visitor)) => code(key, visitor),
                _ => String::new(),
            };
            let place = place(&visit, &event.id);
            if place < counted.share {
                batch.events.push(Kept {
                    id: event.id,
                    at: event.at,
                    place,
                    visit,
                    of,
                    ms: i64::from(event.ms),
                    signed_in: event.signed_in,
                    flags: event.flags.clone(),
                    filled: event.filled.clone(),
                });
            }
        }
        batch
    }
}

/// Why a batch wasn't kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unkept {
    /// Nothing of it was, so it may be tried again.
    Not,
    /// It may have been.
    Unknown,
}

/// A main number that really changed (chunk AN5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub number: String,
    pub at: i64,
    /// What it was and what was expected, as JSON.
    pub detail: String,
}

/// What a day was made with, for whoever reads its numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DayRead {
    pub day: i32,
    pub share: i32,
    pub dropped: i64,
    pub cleared_at: Option<i64>,
    /// Whether its key is still there, never the key.
    pub keyed: bool,
}

/// What can be asked of analytics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// The totals of `period` from `from` until `to`, added together or, with
    /// `each`, apart.
    Totals {
        period: Period,
        from: i64,
        to: i64,
        split: Split,
        each: bool,
    },
    /// The visits of a day whose events are still kept, counted now.
    VisitsNow { day: i32, split: Split },
    /// How many visits each experiment gave each version, and how many of
    /// those then met its goal ([`MET`]), a day at a time from `from` until
    /// `to`.
    Tried { from: i64, to: i64 },
    /// The latest `most` visits' events, or those of visits that met `code`.
    Latest { code: Option<String>, most: i64 },
    /// Each day from `from` on.
    Days { from: i32 },
    /// What changed since `from`, the latest first.
    Changes { from: i64 },
}

/// What was asked for, by its question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Totals(Vec<Total>),
    Events(Vec<Kept>),
    Days(Vec<DayRead>),
    Changes(Vec<Change>),
}

/// What clearing did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cleared {
    pub events: u64,
    pub totals: u64,
    /// Whether nothing was left to clear.
    pub done: bool,
}

pub type Asked<'a, T> = LocalFuture<'a, Result<T, StoreError>>;

/// Where analytics are kept. Everything that records, asks or clears them
/// goes through this.
pub trait Store {
    /// What `day` is counted with, made with `key` when it is new. The keys
    /// of the days before it are deleted.
    fn open(&self, day: i32, key: Option<String>) -> Asked<'_, Day>;
    /// Keeps `batch`, all of it or none, giving how many of its day's events
    /// are kept now.
    fn add<'a>(&'a self, batch: &'a Batch) -> LocalFuture<'a, Result<i64, Unkept>>;
    /// Keeps only `share` in [`PLACES`] of `day`'s visits from now on, when
    /// `from` is what was kept until now, and deletes the others' events.
    fn thin(&self, day: i32, from: i32, share: i32) -> Asked<'_, ()>;
    fn ask<'a>(&'a self, question: &'a Question) -> Asked<'a, Answer>;
    /// Counts each kept day's visits, then deletes what is past its time at
    /// `now`, with events kept `event_days` after their own.
    fn clear(&self, now: i64, event_days: i32) -> Asked<'_, Cleared>;
    /// Keeps `change`: `false` when it was already said.
    fn say<'a>(&'a self, change: &'a Change) -> Asked<'a, bool>;
}

/// When `day` begins.
pub fn start_of(day: i32) -> i64 {
    i64::from(day).saturating_mul(DAY_MS)
}

/// The first day whose events are kept at `now`.
pub fn first_kept(now: i64, event_days: i32) -> i32 {
    day_of(now).saturating_sub(event_days)
}

/// Whether `day`, last counted at `counted`, was over by then, with time for
/// its last events to be written.
pub(super) fn settled(day: i32, counted: Option<i64>) -> bool {
    counted.is_some_and(|at| at >= start_of(day.saturating_add(1)).saturating_add(HOUR_MS))
}

/// `count` visits of a share of a day's, as all of them would be.
pub fn estimated(count: i64, share: i32) -> i64 {
    let share = i64::from(share.clamp(1, PLACES));
    count
        .saturating_mul(i64::from(PLACES))
        .saturating_add(share / 2)
        / share
}

/// A statement and what it is given.
type Write = (&'static str, Vec<SqlValue>);

/// Analytics in the app's own database, PostgreSQL or D1.
pub struct InDatabase<'d>(pub &'d dyn Database);

impl std::fmt::Debug for InDatabase<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("InDatabase")
    }
}

const OPEN: &str = "INSERT INTO \"jadpo_analytics_days\" AS \"held\" (\"day\", \"visit_key\", \"share\", \"kept\", \"dropped\", \"cleared_at\") VALUES ($1, $2, $3, 0, 0, NULL) ON CONFLICT (\"day\") DO UPDATE SET \"visit_key\" = COALESCE(\"held\".\"visit_key\", EXCLUDED.\"visit_key\") RETURNING \"visit_key\", \"share\"";
/// Deletes the key of every day before `$1`.
const FORGET: &str = "UPDATE \"jadpo_analytics_days\" SET \"visit_key\" = NULL WHERE \"day\" < $1 AND \"visit_key\" IS NOT NULL";
const KEEP: &str = "INSERT INTO \"jadpo_analytics_events\" (\"id\", \"at\", \"bucket\", \"visit\", \"kind\", \"name\", \"step\", \"status\", \"code\", \"ms\", \"release\", \"client\", \"signed_in\", \"flags\", \"filled\") SELECT \"e\".\"id\", \"e\".\"at\", \"e\".\"bucket\", \"e\".\"visit\", \"e\".\"kind\", \"e\".\"name\", \"e\".\"step\", \"e\".\"status\", \"e\".\"code\", \"e\".\"ms\", \"e\".\"release\", \"e\".\"client\", \"e\".\"signed_in\", \"e\".\"flags\", \"e\".\"filled\" FROM unnest($1::uuid[], $2::timestamptz[], $3::int4[], $4::text[], $5::text[], $6::text[], $7::text[], $8::int4[], $9::text[], $10::int8[], $11::text[], $12::text[], $13::bool[], $14::text[], $15::text[]) AS \"e\"(\"id\", \"at\", \"bucket\", \"visit\", \"kind\", \"name\", \"step\", \"status\", \"code\", \"ms\", \"release\", \"client\", \"signed_in\", \"flags\", \"filled\")";
const COUNT: &str = "INSERT INTO \"jadpo_analytics_totals\" AS \"held\" (\"period\", \"start\", \"kind\", \"name\", \"step\", \"status\", \"code\", \"release\", \"client\", \"count\", \"ms\", \"under_100\", \"under_300\", \"under_1000\", \"under_3000\") SELECT \"t\".\"period\", \"t\".\"start\", \"t\".\"kind\", \"t\".\"name\", \"t\".\"step\", \"t\".\"status\", \"t\".\"code\", \"t\".\"release\", \"t\".\"client\", \"t\".\"count\", \"t\".\"ms\", \"t\".\"under_100\", \"t\".\"under_300\", \"t\".\"under_1000\", \"t\".\"under_3000\" FROM unnest($1::text[], $2::timestamptz[], $3::text[], $4::text[], $5::text[], $6::int4[], $7::text[], $8::text[], $9::text[], $10::int8[], $11::int8[], $12::int8[], $13::int8[], $14::int8[], $15::int8[]) AS \"t\"(\"period\", \"start\", \"kind\", \"name\", \"step\", \"status\", \"code\", \"release\", \"client\", \"count\", \"ms\", \"under_100\", \"under_300\", \"under_1000\", \"under_3000\") WHERE TRUE ON CONFLICT (\"period\", \"start\", \"kind\", \"name\", \"step\", \"status\", \"code\", \"release\", \"client\") DO UPDATE SET \"count\" = \"held\".\"count\" + EXCLUDED.\"count\", \"ms\" = \"held\".\"ms\" + EXCLUDED.\"ms\", \"under_100\" = \"held\".\"under_100\" + EXCLUDED.\"under_100\", \"under_300\" = \"held\".\"under_300\" + EXCLUDED.\"under_300\", \"under_1000\" = \"held\".\"under_1000\" + EXCLUDED.\"under_1000\", \"under_3000\" = \"held\".\"under_3000\" + EXCLUDED.\"under_3000\"";
const KEPT: &str = "UPDATE \"jadpo_analytics_days\" SET \"kept\" = \"kept\" + $2, \"dropped\" = \"dropped\" + $3 WHERE \"day\" = $1 RETURNING \"kept\"";
const THIN: &str = "UPDATE \"jadpo_analytics_days\" SET \"share\" = $3, \"kept\" = \"kept\" * $3::integer / $2::integer WHERE \"day\" = $1 AND \"share\" = $2 RETURNING \"share\"";
/// Deletes at most `$4` events from `$1` until `$2` past the share `$3`.
const PAST_SHARE: &str = "DELETE FROM \"jadpo_analytics_events\" WHERE \"id\" IN (SELECT \"id\" FROM \"jadpo_analytics_events\" WHERE \"at\" >= $1 AND \"at\" < $2 AND \"bucket\" >= $3 LIMIT $4) RETURNING 1";
const OLD_EVENTS: &str = "DELETE FROM \"jadpo_analytics_events\" WHERE \"id\" IN (SELECT \"id\" FROM \"jadpo_analytics_events\" WHERE \"at\" < $1 ORDER BY \"at\" LIMIT $2) RETURNING 1";
const OLD_TOTALS: &str =
    "DELETE FROM \"jadpo_analytics_totals\" WHERE \"period\" = $1 AND \"start\" < $2";
const OLD_DAYS: &str = "DELETE FROM \"jadpo_analytics_days\" WHERE \"day\" < $1";
const OLD_CHANGES: &str = "DELETE FROM \"jadpo_analytics_changes\" WHERE \"at\" < $1";
const DAYS: &str = "SELECT \"day\", \"share\", \"dropped\", \"cleared_at\", (\"visit_key\" IS NOT NULL) AS \"keyed\" FROM \"jadpo_analytics_days\" WHERE \"day\" >= $1 ORDER BY \"day\"";
const UNCOUNT: &str =
    "DELETE FROM \"jadpo_analytics_totals\" WHERE \"period\" = 'visits' AND \"start\" = $1";
const CLEARED: &str = "UPDATE \"jadpo_analytics_days\" SET \"cleared_at\" = $2 WHERE \"day\" = $1";
const SAY: &str = "INSERT INTO \"jadpo_analytics_changes\" (\"number\", \"at\", \"detail\") VALUES ($1, $2, $3) ON CONFLICT (\"number\", \"at\") DO NOTHING RETURNING 1";
const CHANGES: &str = "SELECT \"number\", \"at\", \"detail\" FROM \"jadpo_analytics_changes\" WHERE \"at\" >= $1 ORDER BY \"at\" DESC, \"number\" LIMIT 100";
const LATEST: &str = "SELECT \"visit\" FROM \"jadpo_analytics_events\" WHERE \"visit\" <> '' GROUP BY \"visit\" ORDER BY max(\"at\") DESC, \"visit\" LIMIT $1";
const LATEST_WITH: &str = "SELECT \"visit\" FROM \"jadpo_analytics_events\" WHERE \"visit\" <> '' AND \"code\" = $2 GROUP BY \"visit\" ORDER BY max(\"at\") DESC, \"visit\" LIMIT $1";
const EVENTS: &str = "SELECT \"id\", \"at\", \"bucket\", \"visit\", \"kind\", \"name\", \"step\", \"status\", \"code\", \"ms\", \"release\", \"client\", \"signed_in\", \"flags\", \"filled\" FROM \"jadpo_analytics_events\" WHERE \"visit\" = ANY($1::text[]) ORDER BY \"at\", \"id\" LIMIT 5000";

/// What totals are read with: their period `$1`, from `$2` until `$3`.
///
/// A day's visits are kept counted each way they are asked for, since one
/// that met two releases is one visit and yet one of each: `visits` reads
/// those counted by `split`, whose other columns are empty.
fn totals(split: Split, each: bool, visits: bool) -> String {
    let mut by = vec!["kind", "name", "step", "status", "code"];
    by.extend(match split {
        Split::None => None,
        Split::Release => Some("release"),
        Split::Client => Some("client"),
    });
    by.extend(each.then_some("start"));
    let by: Vec<String> = by.iter().map(|name| format!("\"{name}\"")).collect();
    let by = by.join(", ");
    let counted = match (visits, split) {
        (false, _) => "",
        (true, Split::None) => " AND \"release\" = '' AND \"client\" = ''",
        (true, Split::Release) => " AND \"release\" <> '' AND \"client\" = ''",
        (true, Split::Client) => " AND \"release\" = '' AND \"client\" <> ''",
    };
    let sums = [
        "count",
        "ms",
        "under_100",
        "under_300",
        "under_1000",
        "under_3000",
    ]
    .map(|name| format!("sum(\"{name}\")::int8 AS \"{name}\""))
    .join(", ");
    format!(
        "SELECT {sums}, {by} FROM \"jadpo_analytics_totals\" WHERE \"period\" = $1 AND \"start\" >= $2 AND \"start\" < $3{counted} GROUP BY {by}"
    )
}

/// How the visits of a day are counted: those that got to each thing, those
/// that met each refusal there, and all of them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum VisitsBy {
    Reached,
    Refused,
    All,
}

const VISITS_BY: [VisitsBy; 3] = [VisitsBy::Reached, VisitsBy::Refused, VisitsBy::All];

/// A visit's own kind among a day's visits: every visit, wherever it got to.
pub const VISIT: &str = "visit";
/// The kind, among a day's visits, of those that met an experiment's goal
/// once they had been given a version of it.
pub const MET: &str = "met";

/// The visits from `$1` until `$2` that were given a version of an experiment
/// and met its goal then or later.
const MET_AFTER: &str = "SELECT count(*)::int8 AS \"count\", \"name\", \"step\" FROM (SELECT DISTINCT \"e\".\"visit\", \"e\".\"name\", \"e\".\"step\" FROM \"jadpo_analytics_events\" AS \"e\" JOIN \"jadpo_analytics_events\" AS \"g\" ON \"g\".\"visit\" = \"e\".\"visit\" AND \"g\".\"name\" = \"e\".\"name\" AND \"g\".\"at\" >= \"e\".\"at\" WHERE \"e\".\"at\" >= $1 AND \"e\".\"at\" < $2 AND \"g\".\"at\" >= $1 AND \"g\".\"at\" < $2 AND \"e\".\"visit\" <> '' AND \"e\".\"kind\" = 'experiment' AND \"g\".\"kind\" = 'goal') AS \"seen\" GROUP BY \"name\", \"step\"";
/// What each experiment's versions came to, by the day.
const TRIED: &str = "SELECT \"count\", \"start\", \"kind\", \"name\", \"step\" FROM \"jadpo_analytics_totals\" WHERE \"period\" = 'visits' AND \"start\" >= $1 AND \"start\" < $2 AND \"release\" = '' AND \"client\" = '' AND \"kind\" IN ('experiment', 'met')";

fn visits(how: VisitsBy, split: Split) -> String {
    let mut by = match how {
        VisitsBy::Reached => vec!["kind", "name", "step"],
        VisitsBy::Refused => vec!["kind", "name", "step", "code"],
        VisitsBy::All => Vec::new(),
    };
    by.extend(match split {
        Split::None => None,
        Split::Release => Some("release"),
        Split::Client => Some("client"),
    });
    let by: Vec<String> = by.iter().map(|name| format!("\"{name}\"")).collect();
    let with = match how {
        VisitsBy::Refused => " AND \"code\" <> ''",
        _ => "",
    };
    let columns: String = by.iter().map(|name| format!(", {name}")).collect();
    let group = match by.is_empty() {
        true => String::new(),
        false => format!(" GROUP BY {}", by.join(", ")),
    };
    // Each visit once first, then counted: on a million events PostgreSQL
    // takes half the time of `count(DISTINCT)` by group.
    format!(
        "SELECT count(*)::int8 AS \"count\"{columns} FROM (SELECT DISTINCT \"visit\"{columns} FROM \"jadpo_analytics_events\" WHERE \"at\" >= $1 AND \"at\" < $2 AND \"visit\" <> ''{with}) AS \"seen\"{group}"
    )
}

/// Every statement run on the tables, each with a name, for the test that
/// prepares them on both databases.
pub(crate) fn statements() -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = [
        ("analytics::store::OPEN", OPEN),
        ("analytics::store::FORGET", FORGET),
        ("analytics::store::KEEP", KEEP),
        ("analytics::store::COUNT", COUNT),
        ("analytics::store::KEPT", KEPT),
        ("analytics::store::THIN", THIN),
        ("analytics::store::PAST_SHARE", PAST_SHARE),
        ("analytics::store::OLD_EVENTS", OLD_EVENTS),
        ("analytics::store::OLD_TOTALS", OLD_TOTALS),
        ("analytics::store::OLD_DAYS", OLD_DAYS),
        ("analytics::store::OLD_CHANGES", OLD_CHANGES),
        ("analytics::store::DAYS", DAYS),
        ("analytics::store::UNCOUNT", UNCOUNT),
        ("analytics::store::CLEARED", CLEARED),
        ("analytics::store::SAY", SAY),
        ("analytics::store::CHANGES", CHANGES),
        ("analytics::store::LATEST", LATEST),
        ("analytics::store::LATEST_WITH", LATEST_WITH),
        ("analytics::store::EVENTS", EVENTS),
        ("analytics::store::MET_AFTER", MET_AFTER),
        ("analytics::store::TRIED", TRIED),
    ]
    .map(|(name, sql)| (name, sql.to_string()))
    .to_vec();
    for split in Split::ALL {
        for visits in [false, true] {
            out.extend(
                [false, true].map(|each| ("analytics::store::totals", totals(split, each, visits))),
            );
        }
        out.extend(VISITS_BY.map(|how| ("analytics::store::visits", visits(how, split))));
    }
    out
}

fn text(value: Option<&SqlValue>) -> String {
    match value {
        Some(SqlValue::Text(text)) => text.clone(),
        _ => String::new(),
    }
}

fn int(value: Option<&SqlValue>) -> i64 {
    match value {
        Some(SqlValue::Int8(n)) => *n,
        Some(SqlValue::Int4(n)) => i64::from(*n),
        _ => 0,
    }
}

fn int4(value: Option<&SqlValue>) -> i32 {
    i32::try_from(int(value)).unwrap_or(i32::MAX)
}

fn at(value: Option<&SqlValue>) -> Option<i64> {
    match value {
        Some(SqlValue::Timestamp(micros)) => Some(micros.div_euclid(1000)),
        _ => None,
    }
}

fn texts<'a>(of: impl Iterator<Item = &'a str>) -> SqlValue {
    SqlValue::Array(
        SqlType::Text,
        of.map(|text| SqlValue::Text(text.to_string())).collect(),
    )
}

fn int8s(of: impl Iterator<Item = i64>) -> SqlValue {
    SqlValue::Array(SqlType::Int8, of.map(SqlValue::Int8).collect())
}

fn int4s(of: impl Iterator<Item = i32>) -> SqlValue {
    SqlValue::Array(SqlType::Int4, of.map(SqlValue::Int4).collect())
}

fn times(of: impl Iterator<Item = i64>) -> SqlValue {
    SqlValue::Array(SqlType::Timestamp, of.map(micros).collect())
}

fn event_lists(events: &[Kept]) -> Vec<SqlValue> {
    let each = || events.iter();
    vec![
        SqlValue::Array(
            SqlType::Uuid,
            each().map(|event| SqlValue::Uuid(event.id)).collect(),
        ),
        times(each().map(|event| event.at)),
        int4s(each().map(|event| event.place)),
        texts(each().map(|event| event.visit.as_str())),
        texts(each().map(|event| event.of.kind.as_str())),
        texts(each().map(|event| event.of.name.as_str())),
        texts(each().map(|event| event.of.step.as_str())),
        int4s(each().map(|event| event.of.status)),
        texts(each().map(|event| event.of.code.as_str())),
        int8s(each().map(|event| event.ms)),
        texts(each().map(|event| event.of.release.as_str())),
        texts(each().map(|event| event.of.client.as_str())),
        SqlValue::Array(
            SqlType::Bool,
            each()
                .map(|event| SqlValue::Bool(event.signed_in))
                .collect(),
        ),
        texts(each().map(|event| event.flags.as_str())),
        texts(each().map(|event| event.filled.as_str())),
    ]
}

type Line<'a> = (&'a (Period, i64, Counted), &'a Sum);

fn total_lists(lines: &[Line<'_>]) -> Vec<SqlValue> {
    let each = || lines.iter();
    let mut out = vec![
        texts(each().map(|((period, ..), _)| period.name())),
        times(each().map(|((_, start, _), _)| *start)),
        texts(each().map(|((.., of), _)| of.kind.as_str())),
        texts(each().map(|((.., of), _)| of.name.as_str())),
        texts(each().map(|((.., of), _)| of.step.as_str())),
        int4s(each().map(|((.., of), _)| of.status)),
        texts(each().map(|((.., of), _)| of.code.as_str())),
        texts(each().map(|((.., of), _)| of.release.as_str())),
        texts(each().map(|((.., of), _)| of.client.as_str())),
        int8s(each().map(|(_, sum)| sum.count)),
        int8s(each().map(|(_, sum)| sum.ms)),
    ];
    for at in 0..UNDER_MS.len() {
        out.push(int8s(
            each().map(|(_, sum)| sum.under.get(at).copied().unwrap_or(0)),
        ));
    }
    out
}

fn kept(row: &Row) -> Option<Kept> {
    let Some(SqlValue::Uuid(id)) = row.first() else {
        return None;
    };
    Some(Kept {
        id: *id,
        at: at(row.get(1))?,
        place: int4(row.get(2)),
        visit: text(row.get(3)),
        of: Counted {
            kind: text(row.get(4)),
            name: text(row.get(5)),
            step: text(row.get(6)),
            status: int4(row.get(7)),
            code: text(row.get(8)),
            release: text(row.get(10)),
            client: text(row.get(11)),
        },
        ms: int(row.get(9)),
        signed_in: matches!(row.get(12), Some(SqlValue::Bool(true))),
        flags: text(row.get(13)),
        filled: text(row.get(14)),
    })
}

/// What was reached, met or counted, read from `row` as [`visits`] orders them.
fn visited(how: VisitsBy, row: &Row) -> (Counted, usize) {
    let mut of = Counted {
        kind: VISIT.to_string(),
        ..Counted::default()
    };
    if how == VisitsBy::All {
        return (of, 1);
    }
    of.kind = text(row.get(1));
    of.name = text(row.get(2));
    of.step = text(row.get(3));
    if how == VisitsBy::Reached {
        return (of, 4);
    }
    of.code = text(row.get(4));
    (of, 5)
}

impl InDatabase<'_> {
    fn rows(&self) -> usize {
        match self.0.speaks_sqlite() {
            true => ROWS_ON_SQLITE,
            false => ROWS,
        }
    }

    /// The writes that add `totals`, in one order whoever writes them, so
    /// two instances never wait for each other in a circle.
    fn counting(&self, totals: &BTreeMap<(Period, i64, Counted), Sum>) -> Vec<Write> {
        let lines: Vec<Line<'_>> = totals.iter().collect();
        lines
            .chunks(self.rows())
            .map(|lines| (COUNT, total_lists(lines).to_vec()))
            .collect()
    }

    /// Runs the delete `sql` with `params` and a limit until nothing is left,
    /// giving how many went and whether that was all.
    async fn delete(&self, sql: &str, params: &[SqlValue]) -> Result<(u64, bool), StoreError> {
        let mut params = params.to_vec();
        params.push(SqlValue::Int8(DELETE_BATCH));
        let mut gone = 0u64;
        for _ in 0..DELETE_BATCHES {
            let rows = self.0.query_once(sql, &params).await?.len();
            gone = gone.saturating_add(rows as u64);
            if (rows as i64) < DELETE_BATCH {
                return Ok((gone, true));
            }
        }
        Ok((gone, false))
    }

    async fn past_share(&self, day: i32, share: i32) -> Result<(u64, bool), StoreError> {
        let params = [
            micros(start_of(day)),
            micros(start_of(day.saturating_add(1))),
            SqlValue::Int4(share),
        ];
        self.delete(PAST_SHARE, &params).await
    }

    async fn days(&self, from: i32) -> Result<Vec<DayRead>, StoreError> {
        let rows = self.0.query_once(DAYS, &[SqlValue::Date(from)]).await?;
        Ok(rows
            .iter()
            .filter_map(|row| {
                let Some(SqlValue::Date(day)) = row.first() else {
                    return None;
                };
                Some(DayRead {
                    day: *day,
                    share: int4(row.get(1)),
                    dropped: int(row.get(2)),
                    cleared_at: at(row.get(3)),
                    keyed: matches!(row.get(4), Some(SqlValue::Bool(true))),
                })
            })
            .collect())
    }

    /// Counts `day`'s visits from its events, in place of what was counted
    /// before.
    async fn recount(&self, day: &DayRead) -> Result<(), StoreError> {
        let within = [
            micros(start_of(day.day)),
            micros(start_of(day.day.saturating_add(1))),
        ];
        let mut totals = BTreeMap::new();
        for split in Split::ALL {
            for total in self.visits_of(&within, split, day.share).await? {
                totals.insert((Period::Visits, start_of(day.day), total.of), total.sum);
            }
        }
        for row in self.0.query_once(MET_AFTER, &within).await? {
            let of = Counted {
                kind: MET.to_string(),
                name: text(row.get(1)),
                step: text(row.get(2)),
                ..Counted::default()
            };
            let sum = Sum {
                count: estimated(int(row.first()), day.share),
                ..Sum::default()
            };
            totals.insert((Period::Visits, start_of(day.day), of), sum);
        }
        let mut writes = vec![(UNCOUNT, vec![micros(start_of(day.day))])];
        writes.extend(self.counting(&totals));
        self.0.write_all(&writes).await.map_err(|why| why.error)
    }

    /// The visits whose events are `within`, counted by `split` from the
    /// `share` of them that is kept.
    async fn visits_of(
        &self,
        within: &[SqlValue],
        split: Split,
        share: i32,
    ) -> Result<Vec<Total>, StoreError> {
        let mut out = Vec::new();
        for how in VISITS_BY {
            for row in self.0.query_once(&visits(how, split), within).await? {
                let (mut of, next) = visited(how, &row);
                match split {
                    Split::None => {}
                    Split::Release => of.release = text(row.get(next)),
                    Split::Client => of.client = text(row.get(next)),
                }
                let count = estimated(int(row.first()), share);
                if count > 0 {
                    let sum = Sum {
                        count,
                        ..Sum::default()
                    };
                    let start = None;
                    out.push(Total { start, of, sum });
                }
            }
        }
        Ok(out)
    }

    async fn asked(&self, question: &Question) -> Result<Answer, StoreError> {
        match question {
            Question::Totals {
                period,
                from,
                to,
                split,
                each,
            } => {
                let params = [
                    SqlValue::Text(period.name().to_string()),
                    micros(*from),
                    micros(*to),
                ];
                let rows = self
                    .0
                    .query_once(&totals(*split, *each, *period == Period::Visits), &params)
                    .await?;
                let total = |row: &Row| {
                    let under = [2, 3, 4, 5].map(|place| int(row.get(place)));
                    let split_by = text(row.get(11));
                    let (release, client) = match split {
                        Split::None => (String::new(), String::new()),
                        Split::Release => (split_by, String::new()),
                        Split::Client => (String::new(), split_by),
                    };
                    Total {
                        start: each.then(|| at(row.last())).flatten(),
                        of: Counted {
                            kind: text(row.get(6)),
                            name: text(row.get(7)),
                            step: text(row.get(8)),
                            status: int4(row.get(9)),
                            code: text(row.get(10)),
                            release,
                            client,
                        },
                        sum: Sum {
                            count: int(row.first()),
                            ms: int(row.get(1)),
                            under,
                        },
                    }
                };
                Ok(Answer::Totals(rows.iter().map(total).collect()))
            }
            Question::VisitsNow { day, split } => {
                let share = self
                    .days(*day)
                    .await?
                    .iter()
                    .find(|held| held.day == *day)
                    .map_or(PLACES, |held| held.share);
                let within = [
                    micros(start_of(*day)),
                    micros(start_of(day.saturating_add(1))),
                ];
                let visits = self.visits_of(&within, *split, share).await?;
                Ok(Answer::Totals(visits))
            }
            Question::Tried { from, to } => {
                let within = [micros(*from), micros(*to)];
                let rows = self.0.query_once(TRIED, &within).await?;
                let total = |row: &Row| Total {
                    start: at(row.get(1)),
                    of: Counted {
                        kind: text(row.get(2)),
                        name: text(row.get(3)),
                        step: text(row.get(4)),
                        ..Counted::default()
                    },
                    sum: Sum {
                        count: int(row.first()),
                        ..Sum::default()
                    },
                };
                Ok(Answer::Totals(rows.iter().map(total).collect()))
            }
            Question::Latest { code, most } => {
                let mut params = vec![SqlValue::Int8(*most)];
                params.extend(code.clone().map(SqlValue::Text));
                let sql = match code {
                    Some(_) => LATEST_WITH,
                    None => LATEST,
                };
                let rows = self.0.query_once(sql, &params).await?;
                let visits: BTreeSet<String> = rows.iter().map(|row| text(row.first())).collect();
                let visits = [texts(visits.iter().map(String::as_str))];
                let rows = self.0.query_once(EVENTS, &visits).await?;
                Ok(Answer::Events(rows.iter().filter_map(kept).collect()))
            }
            Question::Days { from } => Ok(Answer::Days(self.days(*from).await?)),
            Question::Changes { from } => {
                let rows = self.0.query_once(CHANGES, &[micros(*from)]).await?;
                Ok(Answer::Changes(
                    rows.iter()
                        .filter_map(|row| {
                            Some(Change {
                                number: text(row.first()),
                                at: at(row.get(1))?,
                                detail: text(row.get(2)),
                            })
                        })
                        .collect(),
                ))
            }
        }
    }
}

impl Store for InDatabase<'_> {
    fn open(&self, day: i32, key: Option<String>) -> Asked<'_, Day> {
        Box::pin(async move {
            // Only today's is made with a key, and it is the last there is.
            let made = key.is_some();
            let key = key.map_or(SqlValue::Null(SqlType::Text), SqlValue::Text);
            let rows = self
                .0
                .query_once(OPEN, &[SqlValue::Date(day), key, SqlValue::Int4(PLACES)])
                .await?;
            if made {
                self.0.query_once(FORGET, &[SqlValue::Date(day)]).await?;
            }
            let row = rows.first();
            Ok(Day {
                key: match row.and_then(|row| row.first()) {
                    Some(SqlValue::Text(key)) => Some(key.clone()),
                    _ => None,
                },
                share: row.map_or(PLACES, |row| int4(row.get(1))),
            })
        })
    }

    fn add<'a>(&'a self, batch: &'a Batch) -> LocalFuture<'a, Result<i64, Unkept>> {
        Box::pin(async move {
            let mut writes: Vec<Write> = batch
                .events
                .chunks(self.rows())
                .map(|events| (KEEP, event_lists(events).to_vec()))
                .collect();
            writes.extend(self.counting(&batch.totals));
            let more = i64::try_from(batch.events.len()).unwrap_or(i64::MAX);
            let day = SqlValue::Date(batch.day);
            let counts = [SqlValue::Int8(more), SqlValue::Int8(batch.dropped)];
            writes.push((KEPT, [vec![day], counts.to_vec()].concat()));
            self.0
                .write_all(&writes)
                .await
                .map_err(|why| match why.perhaps {
                    true => Unkept::Unknown,
                    false => Unkept::Not,
                })?;
            let kept = self
                .0
                .query_once(
                    KEPT,
                    &[
                        SqlValue::Date(batch.day),
                        SqlValue::Int8(0),
                        SqlValue::Int8(0),
                    ],
                )
                .await;
            Ok(kept.map_or(0, |rows| int(rows.first().and_then(|row| row.first()))))
        })
    }

    fn thin(&self, day: i32, from: i32, share: i32) -> Asked<'_, ()> {
        Box::pin(async move {
            let params = [
                SqlValue::Date(day),
                SqlValue::Int4(from),
                SqlValue::Int4(share),
            ];
            // One instance does it, whichever is first.
            if !self.0.query_once(THIN, &params).await?.is_empty() {
                self.past_share(day, share).await?;
            }
            Ok(())
        })
    }

    fn ask<'a>(&'a self, question: &'a Question) -> Asked<'a, Answer> {
        Box::pin(self.asked(question))
    }

    fn clear(&self, now: i64, event_days: i32) -> Asked<'_, Cleared> {
        Box::pin(async move {
            let today = day_of(now);
            let first = first_kept(now, event_days);
            let mut out = Cleared {
                done: true,
                ..Cleared::default()
            };
            self.0.query_once(FORGET, &[SqlValue::Date(today)]).await?;
            // Counted before any goes, a day at a time, with those a tick
            // missed.
            for day in self
                .days(first.saturating_sub(super::MOST_EVENT_DAYS))
                .await?
            {
                if day.share < PLACES {
                    let (gone, all) = self.past_share(day.day, day.share).await?;
                    out.events += gone;
                    out.done &= all;
                }
                if !settled(day.day, day.cleared_at) {
                    self.recount(&day).await?;
                    self.0
                        .query_once(CLEARED, &[SqlValue::Date(day.day), micros(now)])
                        .await?;
                }
            }
            let (gone, all) = self.delete(OLD_EVENTS, &[micros(start_of(first))]).await?;
            out.events += gone;
            out.done &= all;
            let mut transaction = self.0.begin().await?;
            for (period, kept) in [
                (Period::Hour, HOURS_KEPT_MS),
                (Period::Day, DAYS_KEPT_MS),
                (Period::Visits, DAYS_KEPT_MS),
            ] {
                let params = [
                    SqlValue::Text(period.name().to_string()),
                    micros(now.saturating_sub(kept)),
                ];
                out.totals += transaction.execute(OLD_TOTALS, &params).await?;
            }
            let oldest = day_of(now.saturating_sub(DAYS_KEPT_MS));
            transaction
                .execute(OLD_DAYS, &[SqlValue::Date(oldest)])
                .await?;
            transaction
                .execute(OLD_CHANGES, &[micros(now.saturating_sub(HOURS_KEPT_MS))])
                .await?;
            transaction.commit().await?;
            Ok(out)
        })
    }

    fn say<'a>(&'a self, change: &'a Change) -> Asked<'a, bool> {
        Box::pin(async move {
            let params = [
                SqlValue::Text(change.number.clone()),
                micros(change.at),
                SqlValue::Text(change.detail.clone()),
            ];
            Ok(!self.0.query_once(SAY, &params).await?.is_empty())
        })
    }
}
