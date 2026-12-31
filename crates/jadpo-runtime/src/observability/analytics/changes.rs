//! Noticing that something really changed (area 16, "When something really
//! changed"; chunk AN5): each hour, the app's main numbers of the last two
//! full hours are held against the same hours of earlier weeks.
//!
//! A number is said to have changed only when it is far from what every
//! earlier week had, by more than chance gives, in both hours. Until there
//! are four earlier weeks nothing is said at all. A change is one line of
//! the log and one row for `jadpo analytics`, and is sent nowhere.

use std::collections::{BTreeMap, BTreeSet};

use super::store::{Counted, Cleared};
use super::{Answer, Change, DAY_MS, HOUR_MS, PAGE, PRESS, Period, Question, ROUTE, STEP, Split, Store};
use crate::{Host, StoreError};

/// The most numbers watched, those with the most behind them first.
pub const MOST_NUMBERS: usize = 50;
/// How many earlier weeks a number is held against, and the fewest.
const WEEKS: i64 = 8;
const FEWEST_WEEKS: usize = 4;
/// How many times more, or fewer, times something happened is a change.
const TIMES: f64 = 3.0;
/// How many times more often it was refused or slow is one, and by how much
/// of all of them at least.
const OFTENER: f64 = 2.0;
const OFTENER_BY: f64 = 0.05;
/// How many standard deviations from what chance gives.
const FAR: f64 = 5.0;
/// The fewest that are expected of a number for its fall or rise to say
/// anything.
const FEWEST: f64 = 10.0;
/// How long a change that lasts is not said again for.
const SAID_FOR_MS: i64 = DAY_MS;
/// How long after an hour everything it held is taken to be written.
const SETTLED_MS: i64 = 2 * 60_000;

/// What a number counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum What {
    /// How many times it happened.
    Happened,
    /// How many of those were refused or failed.
    Refused,
    /// How many of those took a second or more.
    Slow,
}

impl What {
    pub fn word(self) -> &'static str {
        match self {
            What::Happened => "happened",
            What::Refused => "refused",
            What::Slow => "slow",
        }
    }
}

/// What is counted: a route, a page's stage, a form's step or a button.
type Of = (String, String, String);

/// One thing in one hour.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hour {
    pub happened: i64,
    pub slow: i64,
    /// How many were answered with each code.
    pub refused: BTreeMap<String, i64>,
}

impl Hour {
    fn count(&self, what: What) -> i64 {
        match what {
            What::Happened => self.happened,
            What::Refused => self.refused.values().sum(),
            What::Slow => self.slow,
        }
    }
}

/// Everything that happened in one hour.
pub type Seen = BTreeMap<Of, Hour>;

/// A number that is not what earlier weeks had.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub what: What,
    pub of: Of,
    /// How many were expected, and how many there were.
    pub expected: f64,
    pub counted: i64,
    /// How many times it happened at all.
    pub happened: i64,
    /// The code that grew most, of a number of refusals.
    pub code: Option<String>,
}

impl Found {
    /// What the number is called wherever it is kept: `refused route POST
    /// /orders`.
    pub fn number(&self) -> String {
        let (kind, name, step) = &self.of;
        let mut out = format!("{} {kind} {name}", self.what.word());
        if !step.is_empty() {
            out.push(' ');
            out.push_str(step);
        }
        out
    }

    fn fields(&self) -> serde_json::Map<String, serde_json::Value> {
        let (kind, name, step) = &self.of;
        let mut out = serde_json::Map::new();
        out.insert("what".into(), self.what.word().into());
        out.insert("kind".into(), kind.as_str().into());
        out.insert("name".into(), name.as_str().into());
        if !step.is_empty() {
            out.insert("step".into(), step.as_str().into());
        }
        out.insert("count".into(), self.counted.into());
        // Never an endless fraction: a count is expected to the nearest one.
        out.insert("expected".into(), (self.expected.round() as i64).into());
        out.insert("happened".into(), self.happened.into());
        if let Some(code) = &self.code {
            out.insert("code".into(), code.as_str().into());
        }
        out
    }
}

fn median(mut of: Vec<i64>) -> f64 {
    of.sort_unstable();
    let middle = of.len() / 2;
    let at = |place: usize| of.get(place).copied().unwrap_or(0) as f64;
    match of.len() % 2 {
        0 if !of.is_empty() => f64::midpoint(at(middle - 1), at(middle)),
        _ => at(middle),
    }
}

/// Whether `what` of `of` in `now` is far from what `before`, the same hour
/// of earlier weeks, had: how many were expected when it is.
fn far(what: What, of: &Of, now: &Seen, before: &[Seen]) -> Option<f64> {
    let none = Hour::default();
    let of_now = now.get(of).unwrap_or(&none);
    let earlier: Vec<&Hour> = before
        .iter()
        .map(|seen| seen.get(of).unwrap_or(&none))
        .collect();
    let count = of_now.count(what) as f64;
    if what == What::Happened {
        let expected = median(earlier.iter().map(|hour| hour.happened).collect());
        let least = earlier.iter().map(|hour| hour.happened).min()? as f64;
        let most = earlier.iter().map(|hour| hour.happened).max()? as f64;
        // Something new has nothing to be held against.
        if expected < FEWEST {
            return None;
        }
        let far = (count - expected).abs() > FAR * (expected + count).sqrt();
        let fell = count < least && count * TIMES < expected;
        let rose = count > most && count > expected * TIMES;
        return (far && (fell || rose)).then_some(expected);
    }
    // Held against how many there were to refuse or to be slow with.
    let known: f64 = earlier.iter().map(|hour| hour.happened as f64).sum();
    let happened = of_now.happened as f64;
    if known < FEWEST * 2.0 || happened < 1.0 {
        return None;
    }
    let share = earlier
        .iter()
        .map(|hour| hour.count(what) as f64)
        .sum::<f64>()
        / known;
    let most = earlier
        .iter()
        .filter(|hour| hour.happened as f64 >= FEWEST)
        .map(|hour| hour.count(what) as f64 / hour.happened as f64)
        .fold(share, f64::max);
    let now = count / happened;
    let expected = happened * share;
    // What chance gives both this hour and what is known of earlier ones.
    let chance = (happened * share * (1.0 - share) * (1.0 + happened / known) + 1.0).sqrt();
    let oftener = now > most && now > share * OFTENER && now > share + OFTENER_BY;
    (oftener && count - expected > FAR * chance).then_some(expected)
}

/// What changed in the hours `now`, the latest last, each held against the
/// same hour of earlier weeks in `before`.
pub fn found(now: &[Seen], before: &[Vec<Seen>]) -> Vec<Found> {
    // A week with nothing at all is one before the app kept any.
    let weeks: Vec<&Vec<Seen>> = before
        .iter()
        .filter(|hours| hours.iter().any(|seen| !seen.is_empty()))
        .collect();
    let Some(last) = now.last() else {
        return Vec::new();
    };
    if weeks.len() < FEWEST_WEEKS {
        return Vec::new();
    }
    let mut numbers: BTreeMap<(What, Of), i64> = BTreeMap::new();
    for seen in weeks.iter().flat_map(|hours| hours.iter()).chain(now) {
        for (of, hour) in seen {
            let whats: &[What] = match of.0.as_str() {
                ROUTE => &[What::Happened, What::Refused, What::Slow],
                _ => &[What::Happened],
            };
            for what in whats {
                *numbers.entry((*what, of.clone())).or_default() += hour.happened;
            }
        }
    }
    let mut numbers: Vec<((What, Of), i64)> = numbers.into_iter().collect();
    numbers.sort_by_key(|(_, happened)| std::cmp::Reverse(*happened));
    numbers.truncate(MOST_NUMBERS);
    let mut out = Vec::new();
    for ((what, of), _) in numbers {
        let expected: Option<Vec<f64>> = now
            .iter()
            .enumerate()
            .map(|(at, seen)| {
                let before: Vec<Seen> = weeks
                    .iter()
                    .map(|hours| hours.get(at).cloned().unwrap_or_default())
                    .collect();
                far(what, &of, seen, &before)
            })
            .collect();
        let Some(expected) = expected.and_then(|each| each.last().copied()) else {
            continue;
        };
        let hour = last.get(&of).cloned().unwrap_or_default();
        let code = (what == What::Refused)
            .then(|| grew(&of, &hour, &weeks))
            .flatten();
        out.push(Found {
            what,
            counted: hour.count(what),
            happened: hour.happened,
            expected,
            code,
            of,
        });
    }
    out
}

/// The code `hour` was refused with most often beside earlier `weeks`.
fn grew(of: &Of, hour: &Hour, weeks: &[&Vec<Seen>]) -> Option<String> {
    let before = |code: &str| -> i64 {
        weeks
            .iter()
            .filter_map(|hours| hours.last()?.get(of)?.refused.get(code))
            .sum()
    };
    let weeks = i64::try_from(weeks.len().max(1)).unwrap_or(1);
    hour.refused
        .iter()
        .max_by_key(|(code, count)| *count - before(code) / weeks)
        .map(|(code, _)| code.clone())
}

/// Which release or kind of client is behind `found`, when one is: more than
/// half of it came with one that more than half of the rest didn't.
async fn behind(
    store: &dyn Store,
    found: &Found,
    split: Split,
    full: i64,
) -> Result<Option<(&'static str, String)>, StoreError> {
    let question = Question::Totals {
        period: Period::Hour,
        from: full.saturating_sub(HOUR_MS),
        to: full,
        split,
        each: false,
    };
    let Answer::Totals(totals) = store.ask(&question).await? else {
        return Ok(None);
    };
    if found.what == What::Happened {
        return Ok(None);
    }
    let mut each: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    for total in totals {
        let of = total.of;
        if (&of.kind, &of.name, &of.step) != (&found.of.0, &found.of.1, &found.of.2) {
            continue;
        }
        let [_, _, quick, _] = total.sum.under;
        let part = match found.what {
            What::Slow => total.sum.count.saturating_sub(quick),
            _ if Some(&of.code) == found.code.as_ref() => total.sum.count,
            _ => 0,
        };
        let by = if split == Split::Release {
            of.release
        } else {
            of.client
        };
        let held = each.entry(by).or_default();
        held.0 += part;
        held.1 += total.sum.count - part;
    }
    let parts: i64 = each.values().map(|(part, _)| part).sum();
    let rest: i64 = each.values().map(|(_, rest)| rest).sum();
    let what = match split {
        Split::Release => "release",
        _ => "client",
    };
    Ok(each
        .into_iter()
        .find(|(_, (part, others))| part * 2 > parts && others * 2 < rest)
        .map(|(by, _)| (what, by)))
}

/// The two hours from `from`, as they were counted.
async fn hours(store: &dyn Store, from: i64) -> Result<Vec<Seen>, StoreError> {
    let question = Question::Totals {
        period: Period::Hour,
        from,
        to: from.saturating_add(2 * HOUR_MS),
        split: Split::None,
        each: true,
    };
    let mut out = vec![Seen::new(), Seen::new()];
    let Answer::Totals(totals) = store.ask(&question).await? else {
        return Ok(out);
    };
    for total in totals {
        let Counted {
            kind,
            name,
            step,
            code,
            ..
        } = total.of;
        let at = usize::from(total.start.is_some_and(|start| start > from));
        if ![ROUTE, PAGE, STEP, PRESS].contains(&kind.as_str()) {
            continue;
        }
        let Some(seen) = out.get_mut(at) else {
            continue;
        };
        let hour = seen.entry((kind, name, step)).or_default();
        hour.happened = hour.happened.saturating_add(total.sum.count);
        let [_, _, quick, _] = total.sum.under;
        let slow = total.sum.count.saturating_sub(quick);
        hour.slow = hour.slow.saturating_add(slow);
        if !code.is_empty() {
            let refused = hour.refused.entry(code).or_default();
            *refused = refused.saturating_add(total.sum.count);
        }
    }
    Ok(out)
}

/// Looks at the last two full hours before `now`, and says each number that
/// really changed: once a day for as long as it lasts.
pub async fn look(store: &dyn Store, host: &dyn Host, now: i64) -> Result<Vec<Found>, StoreError> {
    let full = now.saturating_sub(SETTLED_MS).div_euclid(HOUR_MS) * HOUR_MS;
    let from = full.saturating_sub(2 * HOUR_MS);
    let latest = hours(store, from).await?;
    let mut before = Vec::new();
    for week in 1..=WEEKS {
        before.push(hours(store, from.saturating_sub(week * 7 * DAY_MS)).await?);
    }
    let found = found(&latest, &before);
    if found.is_empty() {
        return Ok(found);
    }
    let from = now.saturating_sub(SAID_FOR_MS);
    let said: BTreeSet<String> = match store.ask(&Question::Changes { from }).await? {
        Answer::Changes(changes) => changes.into_iter().map(|change| change.number).collect(),
        _ => BTreeSet::new(),
    };
    let mut out = Vec::new();
    for found in found {
        let number = found.number();
        if said.contains(&number) {
            continue;
        }
        let mut fields = found.fields();
        for split in [Split::Release, Split::Client] {
            if let Some((what, of)) = behind(store, &found, split, full).await? {
                fields.insert(what.into(), of.into());
            }
        }
        let change = Change {
            number,
            at: full.saturating_sub(HOUR_MS),
            detail: serde_json::Value::Object(fields.clone()).to_string(),
        };
        // Another instance may have said it first.
        if store.say(&change).await? {
            host.log("analytics.changed", fields);
            out.push(found);
        }
    }
    Ok(out)
}

/// What each hour's housekeeping does with `store`: counts and clears, then
/// looks at what changed.
pub(super) async fn hourly(
    store: &dyn Store,
    host: &dyn Host,
    now: i64,
) -> Result<Cleared, StoreError> {
    let cleared = store.clear(now, super::event_days(host)).await?;
    look(store, host, now).await?;
    Ok(cleared)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers that look made up by chance, the same each time.
    struct Chance(u64);

    impl Chance {
        fn next(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) as f64 + 0.5) / f64::from(1u32 << 31)
        }

        fn normal(&mut self) -> f64 {
            (-2.0 * self.next().ln()).sqrt() * (std::f64::consts::TAU * self.next()).cos()
        }

        /// How many happen when `mean` are expected.
        fn many(&mut self, mean: f64) -> i64 {
            if mean > 30.0 {
                return (mean + mean.sqrt() * self.normal()).round().max(0.0) as i64;
            }
            let (least, mut product, mut count) = ((-mean).exp(), self.next(), 0);
            while product > least {
                product *= self.next();
                count += 1;
            }
            count
        }
    }

    const HOURS_A_WEEK: usize = 7 * 24;

    /// An hour of a shop: busier by day and at the end of the week, growing,
    /// with good and bad days, a few refusals and a few slow answers.
    fn shop(chance: &mut Chance, hour: usize, day: f64) -> Seen {
        let by_day = 1.0 + 0.9 * (std::f64::consts::TAU * (hour % 24) as f64 / 24.0).sin();
        let by_week = if hour / 24 % 7 > 4 { 1.5 } else { 1.0 };
        let growing = 1.0 + 0.01 * (hour / HOURS_A_WEEK) as f64;
        (0..20)
            .map(|route| {
                let mean = 400.0 / f64::from(route + 1) * by_day * by_week * growing * day;
                let happened = chance.many(mean);
                let share = 0.02 * f64::from(route % 5) * (0.2 * chance.normal()).exp();
                let refused = chance.many(happened as f64 * share).min(happened);
                let slow = chance.many(happened as f64 * 0.01).min(happened);
                let of = (ROUTE.to_string(), format!("GET /{route}"), String::new());
                let refused = BTreeMap::from([("not_found".to_string(), refused)]);
                (
                    of,
                    Hour {
                        happened,
                        slow,
                        refused,
                    },
                )
            })
            .collect()
    }

    fn year(chance: &mut Chance) -> Vec<Seen> {
        let mut day = 1.0;
        (0..52 * HOURS_A_WEEK)
            .map(|hour| {
                if hour % 24 == 0 {
                    day = (0.15 * chance.normal()).exp();
                }
                shop(chance, hour, day)
            })
            .collect()
    }

    fn at(hours: &[Seen], hour: usize) -> Vec<Found> {
        let two = |hour: usize| hours[hour - 1..=hour].to_vec();
        let before: Vec<Vec<Seen>> = (1..=WEEKS as usize)
            .filter_map(|week| hour.checked_sub(week * HOURS_A_WEEK).filter(|at| *at > 0))
            .map(two)
            .collect();
        found(&two(hour), &before)
    }

    #[test]
    fn a_year_of_ups_and_downs_raises_a_false_alarm_a_month_or_fewer() {
        for seed in 1..=3 {
            let hours = year(&mut Chance(seed));
            let mut said: BTreeMap<String, usize> = BTreeMap::new();
            let mut alarms = 0;
            for hour in 1..hours.len() {
                for found in at(&hours, hour) {
                    let last = said.insert(found.number(), hour);
                    alarms += usize::from(last.is_none_or(|last| hour - last > 24));
                }
            }
            assert!(alarms <= 12, "{alarms} in the year from {seed}");
        }
    }

    #[test]
    fn a_planted_fault_is_found_and_traced_to_its_refusal() {
        let mut hours = year(&mut Chance(7));
        let faulty = 20 * HOURS_A_WEEK + 14;
        let of = (ROUTE.to_string(), "GET /3".to_string(), String::new());
        for seen in &mut hours[faulty - 1..=faulty] {
            let hour = seen.get_mut(&of).expect("the route");
            hour.refused.insert("card_declined".into(), hour.happened / 3);
        }
        let found = at(&hours, faulty);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].number(), "refused route GET /3");
        assert_eq!(found[0].code.as_deref(), Some("card_declined"));
        // One hour of it isn't enough to be sure.
        assert!(at(&hours, faulty - 1).is_empty());
    }

    #[test]
    fn a_route_nobody_reaches_any_more_is_found() {
        let mut hours = year(&mut Chance(8));
        let stopped = 20 * HOURS_A_WEEK + 14;
        let of = (ROUTE.to_string(), "GET /1".to_string(), String::new());
        for seen in &mut hours[stopped - 1..=stopped] {
            seen.remove(&of);
        }
        let found = at(&hours, stopped);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].number(), "happened route GET /1");
    }

    #[test]
    fn nothing_is_said_until_there_are_four_weeks() {
        let mut hours = year(&mut Chance(9));
        for week in 1..5 {
            let hour = week * HOURS_A_WEEK + 14;
            let kept = hours[hour - 1..=hour].to_vec();
            hours[hour - 1].clear();
            hours[hour].clear();
            let found = at(&hours, hour);
            assert_eq!(found.is_empty(), week < 4, "after {week} weeks: {found:?}");
            hours[hour - 1..=hour].clone_from_slice(&kept);
        }
    }
}
