//! Schedules at a time of day and over records (area 12, "At a time of
//! day" and "At times kept in records"; chunk SC1).
//!
//! - **At a time of day.** A schedule with `at:` keeps its next run's
//!   instant on its state row, found from its clock time, days and zone:
//!   a time the clocks skip runs at the first moment after the gap, and
//!   one they show twice at the first. A changed `at:`, `on:` or `zone:`
//!   moves a run not yet due to the new time ([`RETIME`]).
//! - **Over records.** A schedule with `each:` keeps on its state row the
//!   time its records' runs are covered up to. Each tick reads every record
//!   as the system and runs, under the schedule's one lease, the action
//!   once for each record whose time came round since then, each run
//!   limited to its record's tenant and recorded on its own, then covers up
//!   to the tick. A record added, changed or deleted takes effect for its
//!   next run, with no deploy.

use jadpo_std::schedule::{At, Calendar, Each, On, SchedulePlan, ZoneOf};
use jadpo_std::subscriber::TenantFrom;
use jadpo_value::Value;

use super::{
    Claimed, Due, Leased, One, Ran, SKIP, SKIPPED, SUCCEEDED, Skipped, State, Take, lost_run,
    run_one,
};
use crate::budget::Budget;
use crate::outbox::micros;
use crate::runner::{Deferred, Job};
use crate::{Clock, Ctx, Env, Executor, Frame, Host, SqlType, SqlValue, StoreOp, Stored, System};

/// Moves schedule `$1`, at a time of day or over records, to interval
/// `$2` and next due time `$3` while its due time is still `$4`: its times
/// as the program now says them.
pub const RETIME: &str = "UPDATE \"jadpo_schedules\" SET \"every_ms\" = $2, \"next_run_at\" = $3 WHERE \"schedule\" = $1 AND \"next_run_at\" = $4 RETURNING \"schedule\"";

/// Ends as lost at `$2` with failure `$3` every run of schedule `$1` still
/// recorded as running: a schedule over records runs several under one
/// lease, so one lost worker loses them all.
pub const LOST: &str = "UPDATE \"jadpo_schedule_runs\" SET \"ended_at\" = $2, \"outcome\" = 'failed', \"failure\" = $3 WHERE \"schedule\" = $1 AND \"outcome\" = 'running' RETURNING \"id\"";

/// `calendar`'s first time after `after`, read from `record` where its
/// `at:`, `on:` or `zone:` is a field of it; `None` when it has none, a
/// record whose time is `none`, or none can be found.
pub(crate) fn next_at(calendar: &Calendar, record: Option<&Value>, after: i64) -> Option<i64> {
    let field = |path: &[String]| record.and_then(|record| field_at(record, path));
    let second = match &calendar.at {
        At::Time(second) => *second,
        At::Field(path) => match field(path)? {
            Value::None => return None,
            time => jadpo_value::calendar::clock_of(&time).ok()? / 1000,
        },
    };
    let days = match &calendar.on {
        On::Every => On::EVERY_DAY,
        On::Days(days) => *days,
        On::Field(path) => weekdays(&field(path)?),
    };
    let zone = match &calendar.zone {
        ZoneOf::Zone(name) => jadpo_std::variant_ordinal(jadpo_std::ZONE, name)?,
        ZoneOf::Field(path) => jadpo_value::temporal::zone_of(&field(path)?).ok()?,
    };
    if days == 0 {
        return None;
    }
    jadpo_value::temporal::next_calendar(second, days, zone, after).ok()
}

/// The value at `path` in `record`: the record itself for an empty path.
fn field_at(record: &Value, path: &[String]) -> Option<Value> {
    let mut at = record.clone();
    for name in path {
        at = match &at {
            Value::Record(fields) => fields.get(name)?.clone(),
            _ => return None,
        };
    }
    Some(at)
}

/// The days a list or set of `Weekday`s names, Monday the lowest bit.
fn weekdays(value: &Value) -> u8 {
    let items: &[Value] = match value {
        Value::List(items) | Value::Set(items) => items,
        _ => return 0,
    };
    items.iter().fold(0, |days, day| match day {
        Value::Variant(day) if day.ordinal < 7 => days | (1 << day.ordinal),
        _ => days,
    })
}

/// The due time `schedule`'s state row should hold at `now` when it isn't
/// what it holds, for a schedule at a time of day or over records; `None`
/// when it is, or the schedule runs by `every:`. A run already due stays
/// due, unless the schedule only now became one at a time of day.
pub(crate) fn retimed(schedule: &SchedulePlan, state: &State, now: i64) -> Option<i64> {
    let every = super::every_of(schedule);
    let want = if schedule.each.is_some() {
        state.next_run_at.min(now)
    } else {
        let calendar = schedule.calendar.as_ref()?;
        let next = next_at(calendar, None, now)?;
        if state.next_run_at <= now && state.every_ms == every {
            state.next_run_at
        } else {
            next
        }
    };
    (want != state.next_run_at || state.every_ms != every).then_some(want)
}

/// Every record a schedule over records reads, as the system, in the
/// order of their ids; the failure's code or fault's kind when they can't
/// be read.
pub(crate) async fn read(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    each: &Each,
) -> Result<Vec<Value>, String> {
    let plan = executor.plan();
    ctx.become_system(System { tenant: None });
    match crate::store(
        ctx,
        StoreOp::Read(&each.read),
        plan.failures,
        plan.json,
        &[],
        Frame::ENTRY,
    )
    .await
    {
        Stored::Value(Value::List(records)) => Ok(records.to_vec()),
        Stored::Value(_) => Err("internal_fault".into()),
        Stored::Failed(failure) | Stored::Conflict { cause: failure, .. } => Err(failure.code),
        Stored::Fault(fault) => Err(fault.kind.classification().to_string()),
    }
}

/// The call of `schedule`'s action for `record`: its arguments read
/// through the record, as the system limited to the record's tenant.
pub(crate) fn job(schedule: &SchedulePlan, each: &Each, record: &Value) -> Option<Job> {
    let jadpo_std::schedule::ScheduleRun::Action(callable) = schedule.run else {
        return None;
    };
    let args = each
        .args
        .iter()
        .map(|path| field_at(record, path).unwrap_or(Value::None))
        .collect();
    let tenant = match &each.tenant {
        TenantFrom::Untenanted => None,
        TenantFrom::Nowhere => Some(crate::outbox::NO_TENANT),
        TenantFrom::Field(field) => {
            let held = field_at(record, std::slice::from_ref(field));
            Some(crate::outbox::named_tenant(held.iter()))
        }
    };
    Some(Job {
        callable,
        args,
        system: System { tenant },
    })
}

/// Takes `schedule`, over `each`'s records, at `now` within `budget`: the
/// runs of the records whose times came round since its state row's
/// cover, skipped together while it is paused or leased, then the run an
/// operator asked for, of every record, when the lease is free. How each
/// went and the work it left.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn take(
    executor: &dyn Executor,
    host: &dyn Host,
    budget: &Budget<'_>,
    store: &str,
    schedule: &SchedulePlan,
    each: &Each,
    state: State,
    now: i64,
) -> Vec<(Due, Vec<Deferred>)> {
    let Some(database) = host.database(store) else {
        return Vec::new();
    };
    let env = Env {
        seed: None,
        clock: Clock::fixed(now),
    };
    let mut ctx = Ctx::of(executor, host, env);
    let records = match read(executor, &mut ctx, each).await {
        Ok(records) => records,
        // Unread, nothing is covered: the next tick reads them again.
        Err(code) => {
            return vec![(
                Due {
                    schedule: schedule.key.clone(),
                    due_slot: state.next_run_at,
                    ran: Ran::Failed { code, kind: None },
                    started: now,
                    ended: now,
                    trace: None,
                    items: None,
                    batches: Vec::new(),
                    partitions: None,
                    by_hand: false,
                },
                Vec::new(),
            )];
        }
    };
    let Some(calendar) = &schedule.calendar else {
        return Vec::new();
    };
    let covered = state.next_run_at;
    let mut due: Vec<(i64, Value)> = records
        .iter()
        .filter_map(|record| {
            let at = next_at(calendar, Some(record), covered)?;
            (at <= now).then(|| (at, record.clone()))
        })
        .collect();
    let leased = state.lease_until.is_some_and(|until| until > now);
    let key = SqlValue::Text(schedule.key.clone());
    let mut out = Vec::new();
    if due.is_empty() || state.paused || leased {
        let moved = database
            .query_once(SKIP, &[key.clone(), micros(covered), micros(now)])
            .await;
        if !moved.is_ok_and(|rows| !rows.is_empty()) {
            return out;
        }
        if let Some(&(slot, _)) = due.iter().min_by_key(|(slot, _)| *slot) {
            let why = if state.paused {
                Skipped::Paused
            } else {
                Skipped::LeaseHeld
            };
            if let Some(id) = ctx.new_id() {
                let _ = database
                    .query_once(
                        super::RECORD,
                        &[
                            SqlValue::Uuid(id),
                            key,
                            micros(slot),
                            micros(now),
                            micros(now),
                            SqlValue::Text(SKIPPED.into()),
                            SqlValue::Text(why.word().into()),
                            SqlValue::Null(SqlType::Json),
                            SqlValue::Null(SqlType::Int4),
                            SqlValue::Null(SqlType::Text),
                        ],
                    )
                    .await;
            }
            out.push((skipped(schedule, slot, why, now), Vec::new()));
        }
    } else {
        let Some(run) = ctx.new_id() else {
            return out;
        };
        let lease = Leased {
            key: schedule.key.clone(),
            run,
            take: Take::Due {
                slot: covered,
                next: now,
            },
            succeeded: None,
        };
        if !matches!(
            crate::lease::claim(database, budget, &lease, now).await,
            Ok(Some(_))
        ) {
            return out;
        }
        due.sort_by_key(|(slot, _)| *slot);
        let claimed = Claimed {
            lease,
            due_slot: covered,
            lost: state.run.map(|lost| (lost, state.lease_until)),
            reason: None,
        };
        out.extend(
            run_records(
                executor, budget, database, schedule, each, claimed, due, now,
            )
            .await,
        );
        return out;
    }
    // The run an operator asked for, of every record, once no run holds
    // the lease.
    if let Some(run) = state.requested
        && !leased
    {
        let lease = Leased {
            key: schedule.key.clone(),
            run,
            take: Take::Requested,
            succeeded: None,
        };
        if matches!(
            crate::lease::claim(database, budget, &lease, now).await,
            Ok(Some(_))
        ) {
            let claimed = Claimed {
                lease,
                due_slot: now,
                lost: state.run.map(|lost| (lost, state.lease_until)),
                reason: Some(super::BY_HAND),
            };
            let every = records.into_iter().map(|record| (now, record)).collect();
            out.extend(
                run_records(
                    executor, budget, database, schedule, each, claimed, every, now,
                )
                .await,
            );
        }
    }
    out
}

/// Runs, by hand under the lease `claimed` holds, `schedule`'s action for
/// every one of `each`'s records at `now` (`jadpo schedules run`; area 14,
/// "`jadpo schedules`"). How each went and the work it left.
pub(crate) async fn run_every(
    executor: &dyn Executor,
    budget: &Budget<'_>,
    database: &dyn crate::Database,
    schedule: &SchedulePlan,
    each: &Each,
    claimed: Claimed,
    now: i64,
) -> Vec<(Due, Vec<Deferred>)> {
    let env = Env {
        seed: None,
        clock: Clock::fixed(now),
    };
    let mut ctx = Ctx::of(executor, budget.host(), env);
    let records = read(executor, &mut ctx, each).await.unwrap_or_default();
    let every = records.into_iter().map(|record| (now, record)).collect();
    run_records(
        executor, budget, database, schedule, each, claimed, every, now,
    )
    .await
}

/// Runs `schedule`'s action for each of `due`'s records at its due time,
/// side by side under the one lease `claimed` holds, each recorded on its
/// own, the first with the lease's run id; then gives the lease back. A
/// run of no record is recorded as one that succeeded, so whoever waits on
/// the lease's run id finds it.
#[allow(clippy::too_many_arguments)]
async fn run_records(
    executor: &dyn Executor,
    budget: &Budget<'_>,
    database: &dyn crate::Database,
    schedule: &SchedulePlan,
    each: &Each,
    claimed: Claimed,
    due: Vec<(i64, Value)>,
    now: i64,
) -> Vec<(Due, Vec<Deferred>)> {
    let Claimed {
        mut lease,
        lost,
        reason,
        ..
    } = claimed;
    lost_run(database, &schedule.key, lost, now).await;
    let host = budget.host();
    let mut out = Vec::new();
    if due.is_empty() {
        let _ = database
            .query_once(
                super::RECORD,
                &[
                    SqlValue::Uuid(lease.run),
                    SqlValue::Text(schedule.key.clone()),
                    micros(now),
                    micros(now),
                    micros(now),
                    SqlValue::Text(SUCCEEDED.into()),
                    reason.map_or(SqlValue::Null(SqlType::Text), |reason| {
                        SqlValue::Text(reason.into())
                    }),
                    SqlValue::Null(SqlType::Json),
                    SqlValue::Int4(0),
                    SqlValue::Null(SqlType::Text),
                ],
            )
            .await;
    }
    let first = lease.run;
    let runs: Vec<_> = due
        .into_iter()
        .enumerate()
        .map(|(at, (slot, record))| async move {
            let env = Env {
                seed: None,
                clock: Clock::fixed(now),
            };
            let mut ctx = Ctx::of(executor, host, env);
            let run = if at == 0 { Some(first) } else { ctx.new_id() }?;
            let one = One {
                run,
                due_slot: slot,
                reason,
                job: Some(job(schedule, each, &record)?),
            };
            Some(run_one(executor, budget, database, schedule, one, ctx, now).await)
        })
        .collect();
    out.extend(crate::race::join_all(runs).await.into_iter().flatten());
    lease.succeeded = out
        .iter()
        .any(|(due, _)| matches!(due.ran, Ran::Succeeded { .. }))
        .then_some(now);
    crate::lease::release(database, &lease, now).await;
    out
}

/// A skipped tick of `schedule` due at `slot`, for `why`, at `now`.
fn skipped(schedule: &SchedulePlan, slot: i64, why: Skipped, now: i64) -> Due {
    Due {
        schedule: schedule.key.clone(),
        due_slot: slot,
        ran: Ran::Skipped(why),
        started: now,
        ended: now,
        trace: None,
        items: None,
        batches: Vec::new(),
        partitions: None,
        by_hand: false,
    }
}
