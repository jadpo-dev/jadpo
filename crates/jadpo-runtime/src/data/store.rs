//! The one entry point for a read or a write (area 6; docs/compiler-runtime.md
//! §2.5: `Ctx` `read` and `write`, with a plan and parameters). Either
//! executor hands the runtime a plan and the values its site worked out,
//! and gets back what the operation gave: its value, the failure it
//! raised, or the `conflict:` arm its site maps a refusal to. The plan says
//! what a missing record and each refused constraint raise
//! ([`jadpo_std::read::MissingPlan`], [`jadpo_std::write::Raises`]), so the
//! runtime raises them itself and an executor only dispatches the arm,
//! working out that arm's fields as its site writes them.
//!
//! Inside a running action the operation joins the action's transaction.
//! Called outside any action (a test's own read, later a route's display
//! read) it runs in a boundary of its own, as a one-statement action, at
//! repeatable read: a read loads what it reads, and its includes need the
//! first statement's snapshot.

use jadpo_std::read::{Cardinality, MissingPlan, MissingValue, ReadPlan};
use jadpo_std::types::FailurePlan;
use jadpo_std::write::{Raises, WritePlan};
use jadpo_value::Value;

use crate::read::{Found, Interrupt, JsonCodecs, read};
use crate::write::{Written, write};
use crate::{ActionBody, Ctx, Failure, Fault, FaultKind, Isolation, LocalFuture, Outcome, action};

/// What a store operation runs.
#[derive(Clone, Copy, Debug)]
pub enum StoreOp<'a> {
    /// A query, or an entity's `get`.
    Read(&'a ReadPlan),
    /// A `create`, `update` or `delete`, a lifecycle's transitions among
    /// them.
    Write(&'a WritePlan),
    /// An audited entity's `history` (area 16; chunk B11).
    History(&'a jadpo_std::audit::HistoryPlan),
    /// A person's `export` (area 15, "Export").
    Export(&'a jadpo_std::erasure::ExportPlan),
}

/// How a store operation ended.
#[derive(Debug)]
pub enum Stored {
    /// What it read, or the record it wrote (`Unit` for a delete).
    Value(Value),
    /// The failure it raised: the not-found failure its plan names, a
    /// page's invalid cursor, or `unavailable`.
    Failed(Box<Failure>),
    /// The store refused a write with a rule its site's `conflict:` arm at
    /// `arm` maps: the executor raises that arm's failure, with `cause`,
    /// the store's refusal, as its internal cause (area 4).
    Conflict {
        arm: u32,
        cause: Box<Failure>,
    },
    Fault(Box<Fault>),
}

/// Runs `op` with `args`, the values its site worked out (a read's
/// arguments, a write's inputs in the order its plan lists them), called
/// from site `site` of the frame on top of `ctx`. `failures` are the
/// program's failure plans, by number, which a missing record's failure is
/// raised from; `json` the codecs a JSON-held column is written and read
/// with, as `json.read` is given them (chunk 5.5w2b).
pub async fn store(
    ctx: &mut Ctx<'_>,
    op: StoreOp<'_>,
    failures: &[FailurePlan],
    json: JsonCodecs<'_>,
    args: &[Value],
    site: u32,
) -> Stored {
    // Its span (chunk 10.3c), at its site in the frame on top.
    let kind = match op {
        StoreOp::Read(_) | StoreOp::History(_) | StoreOp::Export(_) => crate::spans::Kind::Read,
        StoreOp::Write(_) => crate::spans::Kind::Write,
    };
    let frame = ctx.span_frame(site);
    let begun = ctx.span_begin(kind, frame);
    if ctx.watching() {
        ctx.name_span(begun, op);
        ctx.timeline_input(begun, args);
    }
    // Boxed as each step down is ([`crate::boxed`]): every read and write
    // runs under these frames.
    let stored = crate::boxed(|| stored(ctx, op, failures, json, args, site)).await;
    if let (StoreOp::Read(plan), Stored::Value(value)) = (op, &stored)
        && ctx.watching()
    {
        ctx.timeline_records(plan, value);
    }
    if let Stored::Value(value) = &stored
        && ctx.watching()
    {
        ctx.timeline_output(begun, value);
    }
    let (rows, ended) = match &stored {
        Stored::Value(value) => (Some(rows(op, value)), crate::spans::Ended::Value),
        Stored::Failed(failure) => (None, crate::spans::Ended::failed(failure)),
        Stored::Conflict { cause, .. } => (None, crate::spans::Ended::failed(cause)),
        Stored::Fault(fault) => (None, crate::spans::Ended::fault(fault)),
    };
    ctx.span_end(begun, rows, ended);
    stored
}

/// How many records `op` gave or wrote, as it gave `value`.
fn rows(op: StoreOp<'_>, value: &Value) -> u64 {
    let count = |list: &Value| match list {
        Value::List(items) => items.len() as u64,
        _ => 0,
    };
    match op {
        // A write gives the record it wrote, `Unit` for a delete.
        StoreOp::Write(_) => 1,
        StoreOp::History(_) => match value {
            Value::Record(record) => record.get("items").map_or(0, count),
            _ => 0,
        },
        StoreOp::Export(_) => match value {
            Value::Record(record) => match record.get("records") {
                Some(Value::Int(records)) => u64::try_from(*records).unwrap_or(0),
                _ => 0,
            },
            _ => 0,
        },
        StoreOp::Read(plan) => match plan.cardinality {
            Cardinality::One => 1,
            Cardinality::Optional => u64::from(*value != Value::None),
            // A map layer's features, as one collection.
            Cardinality::List if plan.layer => match value {
                Value::Record(record) => record.fields.first().map_or(0, |(_, list)| count(list)),
                _ => 0,
            },
            Cardinality::List => count(value),
            Cardinality::Page => match value {
                Value::Record(record) => record.get("items").map_or(0, count),
                _ => 0,
            },
        },
    }
}

/// [`store`], its span kept by the caller.
async fn stored(
    ctx: &mut Ctx<'_>,
    op: StoreOp<'_>,
    failures: &[FailurePlan],
    json: JsonCodecs<'_>,
    args: &[Value],
    site: u32,
) -> Stored {
    if ctx.in_action() {
        return crate::boxed(|| run(ctx, op, failures, json, args, site)).await;
    }
    let mut alone = Alone {
        op,
        failures,
        json,
        args,
        site,
        conflict: None,
    };
    match action(ctx, &mut alone).await {
        Outcome::Value(value) => Stored::Value(value),
        // The refusal it kept, unless the boundary ended otherwise, such as
        // `unavailable` after concurrent changes.
        Outcome::Failed(failure) => match alone.conflict.take() {
            Some((arm, cause)) if cause == failure => Stored::Conflict { arm, cause },
            _ => Stored::Failed(failure),
        },
        Outcome::Fault(fault) => Stored::Fault(fault),
        Outcome::Assertion(_) => Stored::Fault(ctx.fault(
            FaultKind::Defect("an assertion from a store operation".into()),
            site,
        )),
    }
}

/// A store operation run outside any action, as its own boundary's body.
struct Alone<'o> {
    op: StoreOp<'o>,
    failures: &'o [FailurePlan],
    json: JsonCodecs<'o>,
    args: &'o [Value],
    site: u32,
    /// A refusal its site maps, kept while the boundary rolls back.
    conflict: Option<(u32, Box<Failure>)>,
}

impl<'p> ActionBody<'p> for Alone<'_> {
    fn isolation(&self) -> Isolation {
        Isolation::RepeatableRead
    }

    fn json(&self) -> JsonCodecs<'_> {
        self.json
    }

    fn one_read(&self) -> bool {
        matches!(self.op, StoreOp::Read(plan) if crate::read::one_statement(plan))
    }

    fn run<'c>(&'c mut self, ctx: &'c mut Ctx<'p>) -> LocalFuture<'c, Outcome> {
        Box::pin(async move {
            self.conflict = None;
            let (op, failures, json, args, site) =
                (self.op, self.failures, self.json, self.args, self.site);
            match crate::boxed(|| run(ctx, op, failures, json, args, site)).await {
                Stored::Value(value) => Outcome::Value(value),
                Stored::Failed(failure) => Outcome::Failed(failure),
                // Failed, so the boundary rolls the refused statement back.
                Stored::Conflict { arm, cause } => {
                    self.conflict = Some((arm, cause.clone()));
                    Outcome::Failed(cause)
                }
                Stored::Fault(fault) => Outcome::Fault(fault),
            }
        })
    }
}

/// Remembers the record `plan` is about to change, when a page's request
/// runs it and nothing has read that record
/// ([`crate::http::reports::Trail::changes`]). Out of line, so a write
/// keeps no room for it.
#[cold]
#[inline(never)]
fn page_record(ctx: &mut Ctx<'_>, plan: &WritePlan, args: &[Value]) {
    let Some(watch) = ctx.watch() else { return };
    let Some(record) = crate::write::changed_by_id(plan, args) else {
        return;
    };
    if watch.has_read(&record.id) {
        return;
    }
    if let Some(trail) = ctx.trail_mut() {
        trail.changes(record);
    }
}

/// Runs `op` in the running action's transaction.
async fn run(
    ctx: &mut Ctx<'_>,
    op: StoreOp<'_>,
    failures: &[FailurePlan],
    json: JsonCodecs<'_>,
    args: &[Value],
    site: u32,
) -> Stored {
    let defect = |ctx: &mut Ctx<'_>, what: &str| {
        Stored::Fault(ctx.fault(FaultKind::Defect(what.into()), site))
    };
    // A listed query's line, checked as it starts (area 9, "Listing a
    // query"): a caller it doesn't let in is refused before its
    // statement runs.
    if let StoreOp::Read(ReadPlan {
        gate: Some(gate), ..
    }) = op
    {
        match crate::admit(ctx, gate, site).await {
            Stored::Value(_) => {}
            refused => return refused,
        }
    }
    match op {
        StoreOp::History(plan) => {
            match crate::boxed(|| crate::audit::history(ctx, plan, args, site)).await {
                Ok(value) => Stored::Value(value),
                Err(stop) => interrupted(stop),
            }
        }
        StoreOp::Export(plan) => {
            match crate::boxed(|| crate::export::export(ctx, plan, json, args, site)).await {
                Ok(value) => Stored::Value(value),
                Err(stop) => interrupted(stop),
            }
        }
        StoreOp::Read(plan) => match match &plan.redis {
            // An entity in Redis (area 6, "Reading and writing entities in
            // Redis"; chunk Q10).
            Some(redis) if crate::parts::REDIS => {
                crate::boxed(|| crate::redis::read(ctx, plan, redis, json, args, site)).await
            }
            _ => crate::boxed(|| read(ctx, plan, json, args, site)).await,
        } {
            Ok(Found::Value(value)) => Stored::Value(value),
            // A read for exactly one record found none: the failure its
            // plan names, its fields from the read's arguments.
            Ok(Found::Missing(concealed)) => not_found(ctx, plan, failures, args, concealed, site),
            Err(stop) => interrupted(stop),
        },
        StoreOp::Write(plan) => match match crate::write::rules_kept(ctx, plan, args, site) {
            // A rule across the entity's fields refuses it before anything
            // is sent (chunk Q14).
            Ok(Some(refused)) => Ok(refused),
            Err(stop) => Err(stop),
            Ok(None) => match &plan.redis {
                Some(redis) if crate::parts::REDIS => {
                    crate::boxed(|| crate::redis::write(ctx, plan, redis, json, args, site)).await
                }
                _ => {
                    if ctx.trail().is_some() {
                        page_record(ctx, plan, args);
                    }
                    crate::boxed(|| write(ctx, plan, json, args, site)).await
                }
            },
        } {
            Ok(Written::Value(value)) => {
                if plan.op == jadpo_std::write::WriteOp::Create
                    && let Some(trail) = ctx.trail_mut()
                {
                    trail.created(&value);
                }
                // What a write to Redis may have changed in a cache, cleared
                // once the action commits (area 5, "Caches"; chunk Q9); a
                // statement's write works its clears out from its row
                // (`crate::write`).
                if plan.redis.is_some()
                    && !plan.clears.is_empty()
                    && let Some(boundary) = ctx.boundary_mut()
                {
                    boundary.clearing(&plan.clears);
                }
                Stored::Value(value)
            }
            // By `id`, no record has it: the entity's not-found failure.
            Ok(Written::Missing(concealed)) => {
                match missing(ctx, plan.missing.as_ref(), failures, args) {
                    Some(failure) => Stored::Failed(ctx.fail(concealing(failure, concealed), site)),
                    None => defect(ctx, "a write by id with no failure for none"),
                }
            }
            Ok(Written::NotPermitted) => {
                Stored::Failed(ctx.fail(crate::read::not_permitted(), site))
            }
            Ok(Written::Refused { at, cause }) => {
                match plan
                    .refusals
                    .get(at as usize)
                    .map(|refusal| &refusal.raises)
                {
                    Some(Raises::Arm(arm)) => Stored::Conflict { arm: *arm, cause },
                    Some(Raises::NotFound(plan)) => {
                        match missing(ctx, Some(plan), failures, args) {
                            Some(mut failure) => {
                                failure.cause = Some(cause);
                                Stored::Failed(ctx.fail(failure, site))
                            }
                            None => defect(ctx, "a reference with no failure for none"),
                        }
                    }
                    // Deleted while an outside call was out, after the
                    // snapshot that loaded it closed: a concurrent change,
                    // as repeatable read would find it (chunk 7.4).
                    Some(Raises::Gone(_)) if ctx.loaded_before_call() => {
                        ctx.concurrent_change();
                        defect(ctx, "a concurrent change")
                    }
                    Some(Raises::Gone(what)) => {
                        Stored::Fault(ctx.fault(FaultKind::Store(what.clone()), site))
                    }
                    None => defect(ctx, "a refusal the plan doesn't list"),
                }
            }
            Err(stop) => interrupted(stop),
        },
    }
}

/// A not-found failure for a record policy hid, which its log says (area
/// 4, "Concealing records"): the client sees the same failure as for a
/// record that isn't there.
/// What `plan`, a read for exactly one record called from site `site` with
/// `args`, raises when it finds none: the failure it names, its fields
/// from the read's arguments, saying so when policy hid the record
/// (`concealed`). A record cache's read raises it too (chunk Q9b).
pub(crate) fn not_found(
    ctx: &mut Ctx<'_>,
    plan: &ReadPlan,
    failures: &[FailurePlan],
    args: &[Value],
    concealed: bool,
    site: u32,
) -> Stored {
    match missing(ctx, plan.missing.as_ref(), failures, args) {
        Some(failure) => Stored::Failed(ctx.fail(concealing(failure, concealed), site)),
        None => Stored::Fault(ctx.fault(
            FaultKind::Defect("a read for one record with no failure for none".into()),
            site,
        )),
    }
}

fn concealing(mut failure: Failure, concealed: bool) -> Failure {
    if concealed {
        failure
            .internal
            .push(("concealed_by".to_string(), Value::text("policy")));
        failure.shown.push("concealed_by".to_string());
    }
    failure
}

fn interrupted(stop: Interrupt) -> Stored {
    match stop {
        Interrupt::Failed(failure) => Stored::Failed(failure),
        Interrupt::Fault(fault) => Stored::Fault(fault),
    }
}

/// The failure `plan` names for a record that isn't there, its fields from
/// the operation's arguments, constants and clock, before it is raised.
fn missing(
    ctx: &Ctx<'_>,
    plan: Option<&MissingPlan>,
    failures: &[FailurePlan],
    args: &[Value],
) -> Option<Failure> {
    let plan = plan?;
    let slots: Vec<Option<u32>> = plan.fields.iter().map(|(slot, _)| *slot).collect();
    let values: Vec<Value> = plan
        .fields
        .iter()
        .map(|(_, value)| match value {
            MissingValue::Arg { index, path } => {
                let mut value = args.get(*index as usize).cloned().unwrap_or(Value::None);
                for name in path {
                    value = match &value {
                        Value::Record(record) => record.get(name).cloned().unwrap_or(Value::None),
                        _ => Value::None,
                    };
                }
                value
            }
            MissingValue::Constant(constant) => Value::constant(constant),
            MissingValue::Now => Value::Instant(ctx.now()),
        })
        .collect();
    Failure::of(failures.get(plan.failure.0 as usize)?, &slots, values)
}
