//! Running an action later (area 12, "Running an action later"; chunk
//! SC1): `later.run` and `later.cancel`, kept in the asking action and
//! written as it commits.
//!
//! A later run is an outbox row of its own event, `later home.end_boost`,
//! whose payload is the action's arguments, and one pending delivery to
//! the subscriber hearing it, both due at the run's time. So it waits in
//! the store, survives a restart or a deploy, and is picked up by the
//! tick's sweep and retried as any delivery is. A run with a key is also
//! kept in `jadpo_later` under it, which a later run or cancel with the
//! same key finds and withdraws while the delivery is still pending.

use std::rc::Rc;

use jadpo_std::subscriber::{EventsPlan, LATER_PREFIX, LaterPlan};
use jadpo_value::Value;

use crate::{Ctx, JsonCodecs, SqlValue, StoreError};

/// Withdraws the run waiting under key `$1`: its delivery, while it is
/// still pending, so one already started finishes.
pub const WITHDRAW: &str = "DELETE FROM \"jadpo_deliveries\" WHERE \"status\" = 'pending' AND \"id\" IN (SELECT \"delivery\" FROM \"jadpo_later\" WHERE \"key\" = $1)";

/// Forgets key `$1`.
pub const FORGET: &str = "DELETE FROM \"jadpo_later\" WHERE \"key\" = $1";

/// Keeps delivery `$2` under key `$1`.
pub const KEEP: &str = "INSERT INTO \"jadpo_later\" (\"key\", \"delivery\") VALUES ($1, $2)";

/// What an action asked for, in the order it asked: kept until it commits.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Later {
    /// The key's stored form, its type's JSON; `None` for a run with none.
    pub key: Option<String>,
    /// The run asked for; `None` for a cancel.
    pub run: Option<Run>,
}

/// A run asked for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Run {
    /// Its event's key, its subscriber's too: `later home.end_boost`.
    pub event: String,
    /// The action's arguments, by parameter, as its event's payload.
    pub payload: String,
    /// The same, as a record of the parameters.
    pub value: Value,
    /// How long after the commit it is due, in milliseconds.
    pub after_ms: i64,
}

/// `later.run`'s values, the delay, the key when it has one, then the
/// action's arguments, as what it keeps; why not, for a defect.
pub(crate) fn run(
    json: &JsonCodecs<'_>,
    events: &EventsPlan,
    event: &str,
    key: Option<u32>,
    values: &[Value],
) -> Result<Later, String> {
    let plan = events
        .later
        .iter()
        .find(|plan| plan.event == event)
        .ok_or_else(|| "a later run the plan didn't list".to_string())?;
    let (after, rest) = values
        .split_first()
        .ok_or_else(|| "a later run without its delay".to_string())?;
    let Value::Duration(after_ms) = after else {
        return Err("a later run's delay that isn't a duration".into());
    };
    let (key, args) = match key {
        Some(number) => {
            let (value, args) = rest
                .split_first()
                .ok_or_else(|| "a later run without its key".to_string())?;
            (key_text(json, number, value)?, args)
        }
        None => (None, rest),
    };
    if args.len() != plan.params.len() {
        return Err("a later run whose arguments aren't its action's".into());
    }
    let mut object = serde_json::Map::new();
    let mut fields: Vec<(Rc<str>, Value)> = Vec::with_capacity(args.len());
    for ((name, number), value) in plan.params.iter().zip(args) {
        let written = match json.write(*number, value)? {
            SqlValue::Json(text) => serde_json::from_str(&text)
                .map_err(|_| "a later run's argument that isn't JSON".to_string())?,
            _ => serde_json::Value::Null,
        };
        object.insert(name.clone(), written);
        fields.push((Rc::from(name.as_str()), value.clone()));
    }
    Ok(Later {
        key,
        run: Some(Run {
            event: event.to_string(),
            payload: serde_json::Value::Object(object).to_string(),
            value: Value::record(event, fields),
            after_ms: (*after_ms).max(0),
        }),
    })
}

/// `later.cancel(key)`'s value as what it keeps.
pub(crate) fn cancel(json: &JsonCodecs<'_>, key: u32, values: &[Value]) -> Result<Later, String> {
    let [value] = values else {
        return Err("a later cancel without its key".into());
    };
    Ok(Later {
        key: key_text(json, key, value)?,
        run: None,
    })
}

/// A key's stored form: its type's JSON; `None` for `none`.
fn key_text(json: &JsonCodecs<'_>, number: u32, value: &Value) -> Result<Option<String>, String> {
    Ok(match json.write(number, value)? {
        SqlValue::Json(text) => Some(text),
        _ => None,
    })
}

/// The arguments the payload `payload` of later event `event` holds, as
/// a record of its action's parameters; why not, by rule, never the value.
pub(crate) fn read(
    plan: &EventsPlan,
    json: &JsonCodecs<'_>,
    event: &str,
    payload: &str,
) -> Option<Result<Value, String>> {
    if !event.starts_with(LATER_PREFIX) {
        return None;
    }
    Some(read_with(
        plan.later.iter().find(|later| later.event == event),
        json,
        event,
        payload,
    ))
}

fn read_with(
    plan: Option<&LaterPlan>,
    json: &JsonCodecs<'_>,
    event: &str,
    payload: &str,
) -> Result<Value, String> {
    let plan = plan.ok_or_else(|| "a later run this build doesn't run".to_string())?;
    let serde_json::Value::Object(object) = serde_json::from_str(payload)
        .map_err(|_| "a later run's arguments that aren't one JSON document".to_string())?
    else {
        return Err("a later run's arguments that aren't an object".into());
    };
    let mut fields: Vec<(Rc<str>, Value)> = Vec::with_capacity(plan.params.len());
    for (name, number) in &plan.params {
        let value = match object.get(name) {
            None | Some(serde_json::Value::Null) => Value::None,
            Some(written) => json.read(*number, &written.to_string())?,
        };
        fields.push((Rc::from(name.as_str()), value));
    }
    Ok(Value::record(event, fields))
}

/// Writes what the committing action asked for in `transaction`, in the
/// order it asked: each key's waiting run withdrawn and forgotten, then
/// each run's event and its delivery, due `after_ms` from `now`, kept
/// under its key.
pub(crate) async fn write(
    ctx: &mut Ctx<'_>,
    laters: Vec<Later>,
    store: &str,
    now: i64,
) -> Result<(), StoreError> {
    let trace = ctx.trace();
    let depth = ctx.chain();
    for later in laters {
        let ids = match &later.run {
            Some(_) => match (ctx.new_id(), ctx.new_id()) {
                (Some(outbox), Some(delivery)) => Some((outbox, delivery)),
                _ => {
                    return Err(StoreError::Fault(
                        "no random bytes for a later run's identity".into(),
                    ));
                }
            },
            None => None,
        };
        let transaction = ctx.transaction(store).await?;
        if let Some(key) = &later.key {
            let key = SqlValue::Text(key.clone());
            transaction
                .execute(WITHDRAW, std::slice::from_ref(&key))
                .await?;
            transaction.execute(FORGET, &[key]).await?;
        }
        let (Some(run), Some((outbox, delivery))) = (later.run, ids) else {
            continue;
        };
        let due = now.saturating_add(run.after_ms);
        let sealed = crate::outbox::Sealed {
            outbox: vec![(outbox, run.event.clone(), run.payload)],
            deliveries: vec![crate::outbox::Delivery {
                store: store.to_string(),
                id: delivery,
                outbox,
                subscriber: run.event.clone(),
                event: run.event,
                value: run.value,
                emitted_at: due,
                trace,
                depth,
            }],
        };
        crate::outbox::write(transaction, &sealed, due, trace, depth).await?;
        if let Some(key) = later.key {
            transaction
                .execute(KEEP, &[SqlValue::Text(key), SqlValue::Uuid(delivery)])
                .await?;
        }
    }
    Ok(())
}
