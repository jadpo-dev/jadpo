//! One query or action run from outside a route (area 17, "Running a
//! query or action: `jadpo call`"; chunk E0d), as `jadpo call` runs it,
//! with either executor: what it runs as, how it runs, and what it
//! answers.
//!
//! - **Who calls.** `--as <user id>` signs in as that user through the
//!   principal a route builds from a session ([`signed_in`]): their record
//!   found by its `id` through its entity's `get`, read as Jadpo looks a
//!   caller up, and the caller made from it as `Principal.user(user)`
//!   makes one, signed in by magic link with one factor. Without it the
//!   caller is someone who isn't signed in. Either way policy applies:
//!   nothing here runs a statement without it, so what a call may do a
//!   route may too.
//! - **Running.** An action runs as a route runs it, in a boundary of its
//!   own ([`call`]); a query is read as a route's display read is, outside
//!   any action. `--rollback` is [`Ctx::roll_back_actions`]: the action
//!   runs up to its commit and rolls back there.
//! - **Answering.** A value is written by its type's codec as JSON; a
//!   failure is the envelope a route would answer with, its status from
//!   its kind and its client fields written ([`answer`]), so a refused
//!   grant reads exactly as it would through a route. A secret is written
//!   as its kind alone, as everywhere but a provider's wire.

use jadpo_std::http::CodecId;
use jadpo_std::read::ReadPlan;
use jadpo_value::Value;
use jadpo_value::json::Problem;

use crate::{Caller, Ctx, Executor, Frame, Outcome, StoreOp, Stored};

/// What a call runs.
#[derive(Clone, Copy, Debug)]
pub enum Target<'a> {
    /// An action, by its callable number.
    Action(u32),
    /// A query's read.
    Query(&'a ReadPlan),
}

/// The caller `--as <user id>` names: the user whose record `get`, the
/// user entity's `Entity.get(id)`, finds by `id`, read in `ctx` as Jadpo
/// reads a caller's record, without policy, and made a caller as a route
/// makes one from a session. `Ok(None)` when no record the lifecycle
/// shows has that id, or the program signs no user in; `Err` with the
/// reason the record couldn't be read.
pub async fn signed_in(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    get: &ReadPlan,
    id: Value,
) -> Result<Option<Caller>, String> {
    use jadpo_std::http::PrincipalKind;
    let plan = executor.plan();
    let Some(principal) = plan
        .routes
        .and_then(|routes| routes.identity.as_ref())
        .and_then(|identity| identity.user.as_ref())
    else {
        return Ok(None);
    };
    let app = plan.app();
    ctx.set_unpoliced();
    let stored = crate::store(
        ctx,
        StoreOp::Read(get),
        app.failures,
        app.json,
        &[id.clone()],
        Frame::ENTRY,
    )
    .await;
    ctx.set_caller(None);
    let record = match stored {
        Stored::Value(Value::None) | Stored::Failed(_) | Stored::Conflict { .. } => {
            return Ok(None);
        }
        Stored::Value(record) => record,
        Stored::Fault(fault) => return Err(fault.kind.classification().to_string()),
    };
    let Some(value) =
        crate::http::identity::caller_from_record(principal, PrincipalKind::User, &record)
    else {
        return Ok(None);
    };
    let id = match id {
        Value::Uuid(id) => id.to_string(),
        _ => String::new(),
    };
    Ok(Some(Caller {
        value,
        key: format!("{} {id}", PrincipalKind::User.name()),
        session: None,
        sign_in: Some(jadpo_std::SignInMethod::MagicLink.name().to_string()),
        multi_factor: false,
        scopes: None,
    }))
}

/// Runs `target` with `args`, one per parameter, in `ctx`, whose caller
/// is already set: an action in a boundary of its own, as a route runs
/// it; a query's read outside any action, as a route's display read is.
pub async fn call(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    target: Target<'_>,
    args: Vec<Value>,
) -> Outcome {
    let outcome = ran(executor, ctx, target, args).await;
    // The failure that ended it, and whether policy concealed its record,
    // kept in the timeline as a route's is, for `jadpo why`.
    if let Outcome::Failed(failure) = &outcome {
        ctx.timeline_raised(failure);
    }
    outcome
}

async fn ran(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    target: Target<'_>,
    args: Vec<Value>,
) -> Outcome {
    match target {
        Target::Action(callable) => executor.run(ctx, callable, args).await,
        Target::Query(read) => {
            let app = executor.plan().app();
            match crate::store(
                ctx,
                StoreOp::Read(read),
                app.failures,
                app.json,
                &args,
                Frame::ENTRY,
            )
            .await
            {
                Stored::Value(value) => Outcome::Value(value),
                Stored::Failed(failure) => Outcome::Failed(failure),
                Stored::Conflict { cause, .. } => Outcome::Failed(cause),
                Stored::Fault(fault) => Outcome::Fault(fault),
            }
        }
    }
}

/// What a call answered, as a route would have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The status a route would answer with: 200 for a value.
    pub status: u16,
    /// The failure's code, `None` for a value.
    pub code: Option<String>,
    /// One JSON document: the value, or the failure's envelope.
    pub body: String,
}

/// `outcome` answered: a value written by codec `result` of the plan's
/// JSON table, a failure as the envelope a route answers it with, with
/// `request_id`, and a fault as `internal_fault`.
pub fn answer(
    executor: &dyn Executor,
    outcome: &Outcome,
    result: CodecId,
    request_id: &str,
) -> Answer {
    let plan = executor.plan();
    let response = match outcome {
        Outcome::Value(value) => {
            let mut body = String::new();
            plan.json.codecs.write(result, value, &mut body);
            return Answer {
                status: 200,
                code: None,
                body,
            };
        }
        Outcome::Failed(failure) => crate::http::declared_failure(&plan.app(), failure, request_id),
        Outcome::Fault(_) | Outcome::Assertion(_) => {
            crate::http::runtime_failure(crate::http::INTERNAL_FAULT, request_id, None)
        }
    };
    answered(response)
}

/// The answer a route gives input that isn't its parameters' types:
/// 422 `invalid_input`, each problem its field's path and the rule, never
/// the value.
pub fn invalid_input(request_id: &str, problems: &[Problem]) -> Answer {
    answered(crate::http::invalid_input(request_id, problems))
}

fn answered(response: crate::http::Response) -> Answer {
    Answer {
        status: response.status,
        code: response.code,
        body: String::from_utf8_lossy(&response.body).into_owned(),
    }
}
