//! Experiments (area 16, "Trying versions on visitors"): which version of a
//! flag with `experiment:` gets more visits to its goal, and when that is
//! known well enough to act on.
//!
//! A few hundred visitors a month never prove anything, so this doesn't wait
//! for proof. It asks how likely each version is to be better than the one
//! everyone had ([`better`]), and says to switch once that is likely enough:
//! surer at the early looks, less at the last ([`LOOKS`]). Between looks it
//! says nothing, since a number watched every day looks good on some day
//! whatever it counts.
//!
//! What it reads is each day's visits as [`Store`] counts them, so it knows
//! no more about anyone than those do. A visit is one browser on one day:
//! someone who comes back tomorrow counts again, and may see another version.

use std::collections::BTreeMap;

use super::store::{MET, start_of};
use super::{Answer, Change, DAY_MS, EXPERIMENT, HOUR_MS, PLACES, Question, Store, Total, day_of};
use crate::flags::{Held, Stored};
use crate::{Database, Host, StoreError};

/// When an experiment is looked at, in weeks, and how likely a version must
/// be to be better for it to end there. In 40,000 made-up tests of big
/// changes on 1,000 visitors a month, 7% of the switches these gave were to a
/// worse version, and 22% of small changes'.
pub const LOOKS: [(i32, f64); 3] = [(2, 0.95), (4, 0.90), (8, 0.80)];
/// How much versions usually differ, as the standard deviation of the
/// logarithm of how many times oftener one meets the goal.
const USUAL: f64 = 0.25;
/// How long after a day everything it held is taken to be counted.
const COUNTED_MS: i64 = 2 * HOUR_MS;
/// How long after it ended an experiment is still said to have.
const SAID_WITHIN_MS: i64 = 30 * DAY_MS;

/// An experiment that has been started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trial {
    pub flag: String,
    /// What everyone had: what each other version is held against.
    pub usual: String,
    /// Every version, with its share of visitors.
    pub shares: Vec<(String, u8)>,
    /// The first day that is counted: the one after it was started, so that
    /// every day counted is whole.
    pub first: i32,
}

/// What one version came to.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub value: String,
    /// How many visits were given it, and how many of those met the goal.
    pub visits: i64,
    pub met: i64,
    /// How likely it is to be better than the usual one, once the experiment
    /// has ended.
    pub better: Option<f64>,
}

/// What an experiment says to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing yet: it is looked at again as this day begins.
    Wait(i32),
    /// Give everyone this version.
    Switch(String),
    /// Keep the usual one: no other is likely enough to be better.
    Keep,
    /// The usual version, or every other, was given to nobody.
    Nothing,
}

/// An experiment as it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub trial: Trial,
    pub versions: Vec<Version>,
    pub verdict: Verdict,
    /// The day after the last that was counted, once it has ended.
    pub ended: Option<i32>,
}

/// How likely a normal number is to be under `z`.
fn under(z: f64) -> f64 {
    // Abramowitz and Stegun 7.1.26, right to a ten-millionth.
    let x = z.abs() / std::f64::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let of = [
        0.254_829_592,
        -0.284_496_736,
        1.421_413_741,
        -1.453_152_027,
        1.061_405_429,
    ];
    let sum = of.iter().rev().fold(0.0, |sum, a| (sum + a) * t);
    let far = sum * (-x * x).exp() / 2.0;
    if z < 0.0 { far } else { 1.0 - far }
}

/// How likely a version that `met` the goal in so many of its visits is to be
/// better than the usual one, both as `(met, visits)`, given how much versions
/// usually differ: a big lead on a few visits is mostly luck.
pub fn better(usual: (f64, f64), other: (f64, f64)) -> f64 {
    // Half a visit is added to each, so that none is ever nothing.
    let share = |(met, visits): (f64, f64)| (met + 0.5) / (visits + 1.0);
    let unsure = |(met, visits): (f64, f64)| 1.0 / (met + 0.5) - 1.0 / (visits + 1.0);
    let lead = (share(other) / share(usual)).ln();
    let unsure = (unsure(usual) + unsure(other)).max(1e-9);
    under(lead * USUAL / (unsure * (USUAL * USUAL + unsure)).sqrt())
}

/// What `trial` came to on each day, by version: visits and those that met
/// the goal.
type Days = BTreeMap<(String, i32), (i64, i64)>;

fn days_of(trial: &Trial, totals: &[Total]) -> Days {
    let mut out = Days::new();
    for total in totals.iter().filter(|total| total.of.name == trial.flag) {
        let Some(start) = total.start else { continue };
        let held = out
            .entry((total.of.step.clone(), day_of(start)))
            .or_default();
        match total.of.kind.as_str() {
            EXPERIMENT => held.0 += total.sum.count,
            MET => held.1 += total.sum.count,
            _ => {}
        }
    }
    out
}

/// How `trial` stands at `now`, from the days' visits in `totals`. `kept` is
/// the smallest share, in [`PLACES`], of any day's visits those were counted
/// from: fewer visits make it less sure.
pub fn read(trial: &Trial, totals: &[Total], kept: i32, now: i64) -> Reading {
    let days = days_of(trial, totals);
    let seen = |value: &str, until: i32| -> (i64, i64) {
        let held = days
            .iter()
            .filter(|((of, day), _)| of == value && *day >= trial.first && *day < until);
        held.fold((0, 0), |(visits, met), (_, day)| {
            (visits + day.0, met + day.1)
        })
    };
    let versions = |until: i32, judged: bool| -> Vec<Version> {
        let kept = f64::from(kept.clamp(1, PLACES)) / f64::from(PLACES);
        let counted = |(visits, met): (i64, i64)| (met as f64 * kept, visits as f64 * kept);
        let usual = seen(&trial.usual, until);
        trial
            .shares
            .iter()
            .map(|(value, _)| {
                let (visits, met) = seen(value, until);
                let held = judged && *value != trial.usual && visits > 0 && usual.0 > 0;
                Version {
                    value: value.clone(),
                    visits,
                    met,
                    better: held.then(|| better(counted(usual), counted((visits, met)))),
                }
            })
            .collect()
    };
    for (at, (weeks, sure)) in LOOKS.into_iter().enumerate() {
        let until = trial.first.saturating_add(weeks * 7);
        if now < start_of(until).saturating_add(COUNTED_MS) {
            return Reading {
                trial: trial.clone(),
                versions: versions(i32::MAX, false),
                verdict: Verdict::Wait(until),
                ended: None,
            };
        }
        let versions = versions(until, true);
        let best = versions
            .iter()
            .filter_map(|version| Some((version.better?, &version.value)))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let last = at + 1 == LOOKS.len();
        let verdict = match best {
            Some((likely, value)) if likely >= sure => Verdict::Switch(value.clone()),
            Some((likely, _)) if last || likely <= 1.0 - sure => Verdict::Keep,
            None if last => Verdict::Nothing,
            _ => continue,
        };
        return Reading {
            trial: trial.clone(),
            versions,
            verdict,
            ended: Some(until),
        };
    }
    // The last look always ends it.
    Reading {
        trial: trial.clone(),
        versions: Vec::new(),
        verdict: Verdict::Nothing,
        ended: None,
    }
}

/// The experiments being tried, of the flags `flags` names with their
/// `default:`, from their state in `database`.
pub async fn trials(
    database: &dyn Database,
    flags: &[(String, String)],
) -> Result<Vec<Trial>, StoreError> {
    let stored = crate::flags::stored(database).await?;
    let mut out = Vec::new();
    for (flag, default) in flags {
        let Some(Stored { kept, .. }) = stored.iter().find(|row| row.flag == *flag) else {
            continue;
        };
        let shares: Vec<(String, u8)> = kept
            .shares
            .iter()
            .filter(|(_, percent)| *percent > 0)
            .cloned()
            .collect();
        if shares.is_empty() {
            continue;
        }
        let Some(began) = crate::flags::shared_at(database, flag).await? else {
            continue;
        };
        out.push(Trial {
            flag: flag.clone(),
            usual: kept.value.clone().unwrap_or_else(|| default.clone()),
            shares,
            first: day_of(began).saturating_add(1),
        });
    }
    Ok(out)
}

/// How each of `trials` stands at `now`.
pub async fn readings(
    store: &dyn Store,
    trials: &[Trial],
    now: i64,
) -> Result<Vec<Reading>, StoreError> {
    let Some(first) = trials.iter().map(|trial| trial.first).min() else {
        return Ok(Vec::new());
    };
    let from = start_of(first);
    let to = start_of(day_of(now).saturating_add(1));
    let Answer::Totals(totals) = store.ask(&Question::Tried { from, to }).await? else {
        return Ok(Vec::new());
    };
    let Answer::Days(days) = store.ask(&Question::Days { from: first }).await? else {
        return Ok(Vec::new());
    };
    let of = |trial: &Trial| {
        let days = days.iter().filter(|day| day.day >= trial.first);
        let kept = days.map(|day| day.share).min().unwrap_or(PLACES);
        read(trial, &totals, kept, now)
    };
    Ok(trials.iter().map(of).collect())
}

/// Says, once, in the log that an experiment has ended and what it came to.
pub(super) async fn look(
    store: &dyn Store,
    flags: &Held,
    host: &dyn Host,
    now: i64,
) -> Result<(), StoreError> {
    let named: Vec<(String, String)> = flags
        .trying()
        .into_iter()
        .map(|(_, flag)| {
            let usual = flag.values.get(flag.default as usize).cloned();
            (flag.name.clone(), usual.unwrap_or_default())
        })
        .collect();
    if named.is_empty() {
        return Ok(());
    }
    let Some(database) = flags.store().and_then(|name| host.database(name)) else {
        return Ok(());
    };
    let trials = trials(database, &named).await?;
    for reading in readings(store, &trials, now).await? {
        let Some(at) = reading.ended.map(start_of) else {
            continue;
        };
        if now.saturating_sub(at) > SAID_WITHIN_MS {
            continue;
        }
        let mut fields = serde_json::Map::new();
        fields.insert("flag".into(), reading.trial.flag.as_str().into());
        let (says, to) = match &reading.verdict {
            Verdict::Switch(value) => ("switch", value),
            _ => ("keep", &reading.trial.usual),
        };
        fields.insert("says".into(), says.into());
        fields.insert("version".into(), to.as_str().into());
        let change = Change {
            number: format!("{EXPERIMENT} {}", reading.trial.flag),
            at,
            detail: serde_json::Value::Object(fields.clone()).to_string(),
        };
        // Another instance may have said it first.
        if store.say(&change).await? {
            host.log("experiment.ended", fields);
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a test stops at the first thing wrong")]
mod tests {
    use super::super::store::{Counted, Sum};
    use super::*;

    const FIRST: i32 = 20_000;

    fn trial() -> Trial {
        Trial {
            flag: "layout".into(),
            usual: "narrow".into(),
            shares: vec![("narrow".into(), 50), ("wide".into(), 50)],
            first: FIRST,
        }
    }

    /// The same number of visits, and of those that met the goal, on each of
    /// `days`.
    fn each_day(days: i32, of: &[(&str, i64, i64)]) -> Vec<Total> {
        let mut out = Vec::new();
        for day in 0..days {
            for (value, visits, met) in of {
                for (kind, count) in [(EXPERIMENT, visits), (MET, met)] {
                    out.push(Total {
                        start: Some(start_of(FIRST + day)),
                        of: Counted {
                            kind: kind.into(),
                            name: "layout".into(),
                            step: value.to_string(),
                            ..Counted::default()
                        },
                        sum: Sum {
                            count: *count,
                            ..Sum::default()
                        },
                    });
                }
            }
        }
        out
    }

    fn at(day: i32) -> i64 {
        start_of(FIRST + day) + 3 * HOUR_MS
    }

    #[test]
    fn how_likely_is_what_the_simulation_worked_out() {
        // From the same sums in numpy, with the exact error function.
        for (usual, other, likely) in [
            ((20.0, 100.0), (20.0, 100.0), 0.5),
            ((20.0, 100.0), (30.0, 100.0), 0.871_55),
            ((3.0, 10.0), (0.0, 10.0), 0.409_87),
            ((200.0, 1000.0), (260.0, 1000.0), 0.998_69),
        ] {
            let found = better(usual, other);
            assert!((found - likely).abs() < 1e-4, "{usual:?} {other:?} {found}");
        }
    }

    #[test]
    fn nothing_is_said_between_looks() {
        // So far apart that any look would end it.
        let totals = each_day(60, &[("narrow", 100, 10), ("wide", 100, 40)]);
        let early = read(&trial(), &totals, PLACES, at(13));
        assert_eq!(early.verdict, Verdict::Wait(FIRST + 14));
        assert!(
            early
                .versions
                .iter()
                .all(|version| version.better.is_none())
        );
        let first = read(&trial(), &totals, PLACES, at(14));
        assert_eq!(first.verdict, Verdict::Switch("wide".into()));
        assert_eq!(first.ended, Some(FIRST + 14));
        // What it ended with stays, whatever is counted later.
        assert_eq!(
            (first.versions[1].visits, first.versions[1].met),
            (1400, 560)
        );
        assert_eq!(read(&trial(), &totals, PLACES, at(59)), first);
    }

    #[test]
    fn a_quiet_site_is_told_to_switch_by_what_would_prove_nothing() {
        // Two visits a day each, and 22 goals beside 34, in eight weeks.
        let mut totals = each_day(56, &[("narrow", 2, 0), ("wide", 2, 0)]);
        for total in totals.iter_mut().filter(|total| total.of.kind == MET) {
            let day = day_of(total.start.expect("a day")) - FIRST;
            let met = if total.of.step == "wide" { 34 } else { 22 };
            total.sum.count = i64::from(day < met);
        }
        assert_eq!(
            read(&trial(), &totals, PLACES, at(28)).verdict,
            Verdict::Wait(FIRST + 56)
        );
        let last = read(&trial(), &totals, PLACES, at(56));
        assert_eq!(last.verdict, Verdict::Switch("wide".into()));
        let likely = last.versions[1].better.expect("judged");
        assert!((0.80..0.95).contains(&likely), "{likely}");
        // From an eighth of the visits, the same numbers say less.
        let thin = read(&trial(), &totals, PLACES / 8, at(56));
        assert_eq!(thin.verdict, Verdict::Keep);
    }

    #[test]
    fn a_worse_version_ends_it_early_and_no_difference_keeps_the_usual() {
        let worse = each_day(60, &[("narrow", 100, 40), ("wide", 100, 10)]);
        let worse = read(&trial(), &worse, PLACES, at(14));
        assert_eq!(
            (worse.verdict, worse.ended),
            (Verdict::Keep, Some(FIRST + 14))
        );
        let same = each_day(60, &[("narrow", 100, 20), ("wide", 100, 20)]);
        let still = read(&trial(), &same, PLACES, at(28));
        assert_eq!(still.verdict, Verdict::Wait(FIRST + 56));
        let same = read(&trial(), &same, PLACES, at(56));
        assert_eq!(
            (same.verdict, same.ended),
            (Verdict::Keep, Some(FIRST + 56))
        );
    }

    #[test]
    fn a_version_nobody_was_given_says_nothing() {
        let alone = each_day(60, &[("wide", 100, 40)]);
        assert_eq!(
            read(&trial(), &alone, PLACES, at(56)).verdict,
            Verdict::Nothing
        );
        assert_eq!(
            read(&trial(), &[], PLACES, at(56)).verdict,
            Verdict::Nothing
        );
    }
}
