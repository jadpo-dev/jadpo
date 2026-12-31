//! Analytics in memory: the second [`Store`], which the tests hold to the
//! same answers as the database's.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use super::store::{
    Asked, Cleared, Counted, DAYS_KEPT_MS, DayRead, HOURS_KEPT_MS, Kept, MET, Sum, VISIT,
    estimated, first_kept, settled, start_of,
};
use super::{
    Answer, Batch, Change, Day, EXPERIMENT, GOAL, PLACES, Period, Question, Split, Store, Total,
    Unkept, day_of,
};
use crate::LocalFuture;

#[derive(Debug, Default)]
struct Held {
    days: BTreeMap<i32, (Day, i64, i64, Option<i64>)>,
    events: Vec<Kept>,
    totals: BTreeMap<(Period, i64, Counted), Sum>,
    changes: BTreeMap<(String, i64), String>,
}

/// Analytics held in memory, until it is dropped.
#[derive(Debug, Default)]
pub struct InMemory(RefCell<Held>);

fn apart(mut of: Counted, split: Split) -> Counted {
    if split != Split::Release {
        of.release = String::new();
    }
    if split != Split::Client {
        of.client = String::new();
    }
    of
}

/// How many visits of `day` got to each thing, met each refusal, and were
/// there at all, told apart by what `by` leaves.
fn visits(held: &Held, day: i32, by: impl Fn(Counted) -> Counted) -> BTreeMap<Counted, i64> {
    let mut met: BTreeSet<(Counted, &str)> = BTreeSet::new();
    let of_day = |event: &&Kept| day_of(event.at) == day && !event.visit.is_empty();
    for event in held.events.iter().filter(of_day) {
        let of = by(Counted {
            status: 0,
            ..event.of.clone()
        });
        let every = Counted {
            kind: VISIT.to_string(),
            release: of.release.clone(),
            client: of.client.clone(),
            ..Counted::default()
        };
        met.insert((every, &event.visit));
        if !of.code.is_empty() {
            met.insert((of.clone(), &event.visit));
        }
        let reached = Counted {
            code: String::new(),
            ..of
        };
        met.insert((reached, &event.visit));
    }
    let share = held.days.get(&day).map_or(PLACES, |(day, ..)| day.share);
    let mut counts: BTreeMap<Counted, i64> = BTreeMap::new();
    for (of, _) in met {
        *counts.entry(of).or_default() += 1;
    }
    for count in counts.values_mut() {
        *count = estimated(*count, share);
    }
    counts
}

/// How many visits of `day` met each experiment's goal once given a version.
fn met(held: &Held, day: i32) -> BTreeMap<Counted, i64> {
    let of_day = |kind: &'static str| {
        let events = held.events.iter();
        events.filter(move |event| {
            event.of.kind == kind && day_of(event.at) == day && !event.visit.is_empty()
        })
    };
    let mut met: BTreeSet<(Counted, &str)> = BTreeSet::new();
    for given in of_day(EXPERIMENT) {
        let reached = of_day(GOAL).any(|goal| {
            goal.visit == given.visit && goal.of.name == given.of.name && goal.at >= given.at
        });
        if reached {
            let of = Counted {
                kind: MET.to_string(),
                name: given.of.name.clone(),
                step: given.of.step.clone(),
                ..Counted::default()
            };
            met.insert((of, &given.visit));
        }
    }
    let share = held.days.get(&day).map_or(PLACES, |(day, ..)| day.share);
    let mut counts: BTreeMap<Counted, i64> = BTreeMap::new();
    for (of, _) in met {
        *counts.entry(of).or_default() += 1;
    }
    for count in counts.values_mut() {
        *count = estimated(*count, share);
    }
    counts
}

impl Held {
    fn forget(&mut self, before: i32) {
        for (_, (day, ..)) in self.days.range_mut(..before) {
            day.key = None;
        }
    }

    fn past_share(&mut self, day: i32, share: i32) -> u64 {
        let before = self.events.len();
        self.events
            .retain(|event| day_of(event.at) != day || event.place < share);
        (before - self.events.len()) as u64
    }

    fn ask(&self, question: &Question) -> Answer {
        match question {
            Question::Totals {
                period,
                from,
                to,
                split,
                each,
            } => {
                let mut out: BTreeMap<(Option<i64>, Counted), Sum> = BTreeMap::new();
                for ((held, start, of), sum) in &self.totals {
                    // A day's visits are kept counted each way they are asked for.
                    let counted = *period != Period::Visits
                        || (of.release.is_empty() != (*split == Split::Release)
                            && of.client.is_empty() != (*split == Split::Client));
                    if held == period && counted && (*from..*to).contains(start) {
                        let key = (each.then_some(*start), apart(of.clone(), *split));
                        out.entry(key).or_default().add(*sum);
                    }
                }
                let total = |((start, of), sum)| Total { start, of, sum };
                Answer::Totals(out.into_iter().map(total).collect())
            }
            Question::VisitsNow { day, split } => Answer::Totals(
                visits(self, *day, |of| apart(of, *split))
                    .into_iter()
                    .map(|(of, count)| Total {
                        start: None,
                        of,
                        sum: Sum {
                            count,
                            ..Sum::default()
                        },
                    })
                    .collect(),
            ),
            Question::Tried { from, to } => Answer::Totals(
                self.totals
                    .iter()
                    .filter(|((period, start, of), _)| {
                        *period == Period::Visits
                            && (*from..*to).contains(start)
                            && of.release.is_empty()
                            && of.client.is_empty()
                            && [EXPERIMENT, MET].contains(&of.kind.as_str())
                    })
                    .map(|((_, start, of), sum)| Total {
                        start: Some(*start),
                        of: of.clone(),
                        sum: *sum,
                    })
                    .collect(),
            ),
            Question::Latest { code, most } => {
                let mut latest: BTreeMap<&str, i64> = BTreeMap::new();
                for event in &self.events {
                    let met = code.as_ref().is_none_or(|code| *code == event.of.code);
                    if met && !event.visit.is_empty() {
                        let at = latest.entry(&event.visit).or_insert(event.at);
                        *at = event.at.max(*at);
                    }
                }
                let mut latest: Vec<(&str, i64)> = latest.into_iter().collect();
                latest.sort_by_key(|(visit, at)| (std::cmp::Reverse(*at), *visit));
                latest.truncate(usize::try_from(*most).unwrap_or(0));
                let mut events: Vec<Kept> = self
                    .events
                    .iter()
                    .filter(|event| latest.iter().any(|(visit, _)| *visit == event.visit))
                    .cloned()
                    .collect();
                events.sort_by_key(|event| (event.at, event.id));
                Answer::Events(events)
            }
            Question::Days { from } => Answer::Days(
                self.days
                    .range(*from..)
                    .map(|(at, (day, _, dropped, cleared_at))| DayRead {
                        day: *at,
                        share: day.share,
                        dropped: *dropped,
                        cleared_at: *cleared_at,
                        keyed: day.key.is_some(),
                    })
                    .collect(),
            ),
            Question::Changes { from } => {
                let mut changes: Vec<Change> = self
                    .changes
                    .iter()
                    .filter(|((_, at), _)| at >= from)
                    .map(|((number, at), detail)| Change {
                        number: number.clone(),
                        at: *at,
                        detail: detail.clone(),
                    })
                    .collect();
                changes.sort_by_key(|change| std::cmp::Reverse(change.at));
                Answer::Changes(changes)
            }
        }
    }

    fn clear(&mut self, now: i64, event_days: i32) -> Cleared {
        self.forget(day_of(now));
        let first = first_kept(now, event_days);
        let days: Vec<i32> = self
            .days
            .iter()
            .filter(|(day, (_, _, _, counted))| !settled(**day, *counted))
            .map(|(day, _)| *day)
            .collect();
        for day in days {
            let counted: Vec<(Counted, i64)> = Split::ALL
                .iter()
                .flat_map(|split| visits(self, day, |of| apart(of, *split)))
                .chain(met(self, day))
                .collect();
            let start = start_of(day);
            self.totals
                .retain(|(period, at, _), _| *period != Period::Visits || *at != start);
            for (of, count) in counted {
                let sum = Sum {
                    count,
                    ..Sum::default()
                };
                self.totals.insert((Period::Visits, start, of), sum);
            }
            if let Some((_, _, _, cleared_at)) = self.days.get_mut(&day) {
                *cleared_at = Some(now);
            }
        }
        let (events, totals) = (self.events.len(), self.totals.len());
        self.events.retain(|event| event.at >= start_of(first));
        self.totals.retain(|(period, at, _), _| {
            let kept = match period {
                Period::Hour => HOURS_KEPT_MS,
                Period::Day | Period::Visits => DAYS_KEPT_MS,
            };
            *at >= now - kept
        });
        self.days
            .retain(|day, _| *day >= day_of(now - DAYS_KEPT_MS));
        self.changes.retain(|(_, at), _| *at >= now - HOURS_KEPT_MS);
        Cleared {
            events: (events - self.events.len()) as u64,
            totals: (totals - self.totals.len()) as u64,
            done: true,
        }
    }
}

impl Store for InMemory {
    fn open(&self, day: i32, key: Option<String>) -> Asked<'_, Day> {
        let mut held = self.0.borrow_mut();
        if key.is_some() {
            held.forget(day);
        }
        let new = Day {
            key: None,
            share: PLACES,
        };
        let (opened, ..) = held.days.entry(day).or_insert((new, 0, 0, None));
        opened.key = opened.key.take().or(key);
        let opened = opened.clone();
        Box::pin(std::future::ready(Ok(opened)))
    }

    fn add<'a>(&'a self, batch: &'a Batch) -> LocalFuture<'a, Result<i64, Unkept>> {
        let mut held = self.0.borrow_mut();
        held.events.extend(batch.events.iter().cloned());
        for (key, sum) in &batch.totals {
            held.totals.entry(key.clone()).or_default().add(*sum);
        }
        let mut now = 0;
        if let Some((_, kept, dropped, _)) = held.days.get_mut(&batch.day) {
            *kept += batch.events.len() as i64;
            *dropped += batch.dropped;
            now = *kept;
        }
        Box::pin(std::future::ready(Ok(now)))
    }

    fn thin(&self, day: i32, from: i32, share: i32) -> Asked<'_, ()> {
        let mut held = self.0.borrow_mut();
        if let Some((opened, kept, ..)) = held.days.get_mut(&day)
            && opened.share == from
        {
            opened.share = share;
            *kept = *kept * i64::from(share) / i64::from(from.max(1));
            held.past_share(day, share);
        }
        Box::pin(std::future::ready(Ok(())))
    }

    fn ask<'a>(&'a self, question: &'a Question) -> Asked<'a, Answer> {
        let answer = self.0.borrow().ask(question);
        Box::pin(std::future::ready(Ok(answer)))
    }

    fn clear(&self, now: i64, event_days: i32) -> Asked<'_, Cleared> {
        let cleared = self.0.borrow_mut().clear(now, event_days);
        Box::pin(std::future::ready(Ok(cleared)))
    }

    fn say<'a>(&'a self, change: &'a Change) -> Asked<'a, bool> {
        let mut held = self.0.borrow_mut();
        let key = (change.number.clone(), change.at);
        let new = !held.changes.contains_key(&key);
        held.changes
            .entry(key)
            .or_insert_with(|| change.detail.clone());
        Box::pin(std::future::ready(Ok(new)))
    }
}
