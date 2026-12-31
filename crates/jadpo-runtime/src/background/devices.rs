//! The devices on the app's Matter fabric (area 11, "Pairing Matter
//! devices" and "Devices and endpoints"; chunk MT3): an action's
//! `home.devices.pair`, `get`, `list` and `remove`, and what the server
//! holding the fabric does with each pairing's steps, each device's reports
//! ([`super::reports`], chunk MT6) and each operator's request from `jadpo
//! matter`.
//!
//! What is kept is in the events store, beside the outbox
//! ([`jadpo_std::system::MATTER`]): a device's row is written as `pairing`,
//! with the node id it is given, before the controller is handed the code,
//! so a server that stops mid-pairing never leaves a device holding a
//! certificate Jadpo doesn't know; it becomes `paired` with the device's
//! record, in one transaction with `Matter.DeviceAdded`. A removal is
//! written as `removing` before the device is told, and deleted once it
//! answers, or is forgotten; one whose caller was gone before the device
//! answered is finished by the server holding the fabric. The code is never
//! kept: it goes from the call to the controller and no further.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use jadpo_std::RuleKey;
use jadpo_std::matter::{self, MatterPlan, model};
use jadpo_value::Value;
use serde_json::{Value as Json, json};

use crate::fabric::{
    Asked, Controller, Description, Fabric, Happening, Next, Pairing, Radio, Removed, Report,
    ReportEndpoint, Request, Revocation, Shared,
};
use crate::holding::{About, Duty};
use crate::outbox::{Delivery, Sealed};
use crate::runner::Deferred;
use crate::{
    Beside, Ctx, Database as _, Executor, Host, SqlType, SqlValue, StoreError, Transaction,
};

/// Takes the fabric's next node id: the one after the last given, or `$2`,
/// the time in milliseconds since 1970, when that is more. A device keeps
/// its certificate, which names its node id for good, so an id is never
/// given twice: not even after the store is restored from a copy that
/// doesn't know the last ones, all of them less than the time now.
pub(crate) const NEXT_NODE: &str = "UPDATE \"jadpo_matter_fabric\" SET \"next_node_id\" = GREATEST(\"next_node_id\", $2) + 1 WHERE \"fabric_id\" = $1 RETURNING \"next_node_id\" - 1";

/// A pairing, queued for the controller.
pub(crate) const START: &str = "INSERT INTO \"jadpo_matter_pairings\" (\"id\", \"fabric_id\", \"node_id\", \"device_id\", \"step\", \"started_by\", \"label\", \"started_at\", \"fail_safe_until\") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, NULL)";

/// The device's row, written as `pairing` before its certificate is.
pub(crate) const KEEP_PAIRING: &str = "INSERT INTO \"jadpo_matter_devices\" (\"fabric_id\", \"node_id\", \"device_id\", \"state\", \"certificate\", \"record\", \"changed_at\") VALUES ($1, $2, $3, 'pairing', NULL, NULL, $4)";

/// A pairing's step, and when the device's fail-safe passes once armed.
pub(crate) const STEP: &str = "UPDATE \"jadpo_matter_pairings\" SET \"step\" = $2, \"fail_safe_until\" = COALESCE($3, \"fail_safe_until\") WHERE \"id\" = $1 RETURNING \"id\"";

/// What a pairing keeps of itself: the device id, who started it and the
/// label it gives.
pub(crate) const PAIRING: &str = "SELECT \"device_id\", \"started_by\", \"label\" FROM \"jadpo_matter_pairings\" WHERE \"id\" = $1";

/// The device joined, answering: its record and its certificate.
pub(crate) const PAIRED: &str = "UPDATE \"jadpo_matter_devices\" SET \"state\" = 'paired', \"certificate\" = $3, \"record\" = $4, \"reachable\" = TRUE, \"changed_at\" = $5, \"attested_by\" = $6 WHERE \"fabric_id\" = $1 AND \"node_id\" = $2";

/// A pairing done with.
pub(crate) const ENDED: &str = "DELETE FROM \"jadpo_matter_pairings\" WHERE \"id\" = $1";

/// A device's row, by node id.
pub(crate) const DROP_NODE: &str =
    "DELETE FROM \"jadpo_matter_devices\" WHERE \"fabric_id\" = $1 AND \"node_id\" = $2";

/// A device that may hold the fabric's certificate, to be removed.
pub(crate) const HELD_ANYWAY: &str = "UPDATE \"jadpo_matter_devices\" SET \"state\" = 'removing', \"changed_at\" = $3 WHERE \"fabric_id\" = $1 AND \"node_id\" = $2";

/// The pairings a stopped server left.
pub(crate) const STOPPED_PAIRINGS: &str = "SELECT \"id\", \"node_id\", \"step\", \"fail_safe_until\" FROM \"jadpo_matter_pairings\" WHERE \"fabric_id\" = $1 ORDER BY \"node_id\"";

/// The devices being removed that a pairing left, which no one is told
/// of and so are told again.
pub(crate) const UNFINISHED: &str = "SELECT \"d\".\"node_id\" FROM \"jadpo_matter_devices\" AS \"d\" WHERE \"d\".\"fabric_id\" = $1 AND \"d\".\"state\" = 'removing' AND \"d\".\"record\" IS NULL AND NOT EXISTS (SELECT 1 FROM \"jadpo_matter_pairings\" AS \"p\" WHERE \"p\".\"fabric_id\" = \"d\".\"fabric_id\" AND \"p\".\"node_id\" = \"d\".\"node_id\")";

/// The devices whose removal was asked for before `$2` and never ended:
/// what asked was cut off, or its server stopped.
pub(crate) const INTERRUPTED_REMOVALS: &str = "SELECT \"device_id\" FROM \"jadpo_matter_devices\" WHERE \"fabric_id\" = $1 AND \"state\" = 'removing' AND \"record\" IS NOT NULL AND \"changed_at\" < $2 ORDER BY \"node_id\"";

/// One paired device's record.
pub(crate) const DEVICE: &str = "SELECT \"node_id\", \"record\" FROM \"jadpo_matter_devices\" WHERE \"fabric_id\" = $1 AND \"device_id\" = $2 AND \"state\" = 'paired'";

/// A page of paired devices, newest first: a node id only grows, so the
/// newest device has the largest.
pub(crate) const DEVICES: &str = "SELECT \"node_id\", \"record\" FROM \"jadpo_matter_devices\" WHERE \"fabric_id\" = $1 AND \"state\" = 'paired' AND ($2::bigint IS NULL OR \"node_id\" < $2) ORDER BY \"node_id\" DESC LIMIT $3";

/// Each device that joined, holding a certificate: what its attestation was
/// checked by, whether it is marked revoked already, and its record's
/// vendor.
pub(crate) const JOINED: &str = "SELECT \"node_id\", \"device_id\", \"attested_by\", \"revoked_at\" IS NOT NULL, \"record\" FROM \"jadpo_matter_devices\" WHERE \"fabric_id\" = $1 AND \"record\" IS NOT NULL AND \"certificate\" IS NOT NULL ORDER BY \"node_id\"";

/// A device found revoked, marked for good: nothing clears it but the
/// device's removal, and whether it answers is no longer known.
pub(crate) const MARK_REVOKED: &str = "UPDATE \"jadpo_matter_devices\" SET \"revoked_at\" = $3, \"reachable\" = NULL WHERE \"fabric_id\" = $1 AND \"node_id\" = $2 AND \"revoked_at\" IS NULL RETURNING \"node_id\"";

/// Every device, whatever its state, with the label a pairing gives,
/// whether it answers, when a report last changed what is kept of it,
/// whether it joined as a device with certificates and when it was found
/// revoked, for `jadpo matter devices`.
pub(crate) const EVERY_DEVICE: &str = "SELECT \"d\".\"node_id\", \"d\".\"device_id\", \"d\".\"state\", \"d\".\"record\", \"p\".\"label\", \"d\".\"reachable\", (SELECT max(\"s\".\"reported_at\") FROM \"jadpo_matter_state\" AS \"s\" WHERE \"s\".\"fabric_id\" = \"d\".\"fabric_id\" AND \"s\".\"node_id\" = \"d\".\"node_id\"), (\"d\".\"record\" IS NOT NULL AND \"d\".\"certificate\" IS NOT NULL), \"d\".\"revoked_at\" FROM \"jadpo_matter_devices\" AS \"d\" LEFT JOIN \"jadpo_matter_pairings\" AS \"p\" ON \"p\".\"fabric_id\" = \"d\".\"fabric_id\" AND \"p\".\"node_id\" = \"d\".\"node_id\" WHERE \"d\".\"fabric_id\" = $1 ORDER BY \"d\".\"node_id\" DESC LIMIT $2";

/// A device marked `removing` before it is told, one marked already whose
/// removal never ended among them: its node id, whether it ever joined or
/// is one a failed pairing left, and whether it is a simulated one, which
/// holds no certificate.
pub(crate) const MARK_REMOVING: &str = "UPDATE \"jadpo_matter_devices\" SET \"state\" = 'removing', \"changed_at\" = $3 WHERE \"fabric_id\" = $1 AND \"device_id\" = $2 AND \"state\" IN ('paired', 'removing') RETURNING \"node_id\", \"record\" IS NOT NULL, \"certificate\" IS NULL";

/// A removal the device didn't answer, put back: its record.
pub(crate) const UNMARK: &str = "UPDATE \"jadpo_matter_devices\" SET \"state\" = 'paired', \"changed_at\" = $3 WHERE \"fabric_id\" = $1 AND \"device_id\" = $2 AND \"state\" = 'removing' AND \"record\" IS NOT NULL RETURNING \"record\"";

/// What is kept of one device's endpoints' state.
pub(crate) const DROP_STATE: &str =
    "DELETE FROM \"jadpo_matter_state\" WHERE \"fabric_id\" = $1 AND \"node_id\" = $2";

/// How many devices the fabric has, and how many of them answer.
pub(crate) const COUNT: &str = "SELECT count(*), count(*) FILTER (WHERE \"reachable\") FROM \"jadpo_matter_devices\" WHERE \"fabric_id\" = $1";

/// The tag of a page cursor `home.devices.list` gives.
const CURSOR_TAG: u64 = 0x6d61_7474_6572_6476;

/// How a device call ended, for [`crate::calls::matter`].
#[derive(Debug)]
pub(crate) enum Ended {
    Value(Value),
    /// A condition its `attempt` maps: `device_gone`, `unreachable`.
    Broke(RuleKey),
    /// A page cursor this call didn't make.
    BadCursor,
    Store(StoreError),
    Defect(String),
    /// Called while the action's transaction was open.
    InTransaction,
}

/// The fabric this server holds, as a call or the hold loop reaches it.
pub(crate) struct Held<'a> {
    pub(crate) controller: Rc<dyn Controller>,
    pub(crate) fabric_id: String,
    pub(crate) store: String,
    pub(crate) plan: &'a MatterPlan,
}

/// The connection's plan, whether or not this server holds the fabric.
pub(crate) fn plan(executor: &dyn Executor) -> Option<&MatterPlan> {
    jadpo_std::connections::matter_plan(executor.plan().connections).map(|(_, plan)| plan)
}

/// The fabric of connection `connection`, when this server holds it.
pub(crate) fn held<'a>(
    executor: &'a dyn Executor,
    host: &dyn Host,
    connection: &str,
) -> Option<Held<'a>> {
    known(executor, host, connection)
        .filter(|held| held.controller.standing() == jadpo_std::matter::Standing::Held)
}

/// The fabric of connection `connection`, whether this server holds it or
/// another has just taken it, as one still answering a request may find:
/// what the store keeps of its devices is read either way. `None` for
/// `jadpo dev`'s stand-in, which has none.
pub(crate) fn known<'a>(
    executor: &'a dyn Executor,
    host: &dyn Host,
    connection: &str,
) -> Option<Held<'a>> {
    let controller = host.matter(connection)?;
    Some(Held {
        fabric_id: controller.fabric_id()?,
        store: crate::fabric::store(executor)?,
        plan: plan(executor)?,
        controller,
    })
}

// --- an action's calls ------------------------------------------------------

/// `home.devices.<op>(args)` from an action.
pub(crate) async fn call(
    ctx: &mut Ctx<'_>,
    connection: &str,
    op: matter::DevicesOp,
    args: &[Value],
) -> Ended {
    let Some(executor) = ctx.executor() else {
        return Ended::Defect("a Matter call with no program".into());
    };
    if op == matter::DevicesOp::Make {
        return match made(ctx, executor, connection, args).await {
            Ok(value) => Ended::Value(value),
            Err(Stop::Store(error)) => Ended::Store(error),
            Err(Stop::Defect(what)) => Ended::Defect(what),
        };
    }
    if op.changes() {
        // What a `GET` runs was proved to make no changing call (chunk G2).
        if ctx.running_read_only() {
            return Ended::Defect(crate::boundary::READ_ONLY_CHANGE.into());
        }
        // An outside call holds no transaction (area 6, chunk 7.4).
        if ctx.close_snapshot().await.is_err() {
            return Ended::Store(StoreError::Unavailable);
        }
        if ctx.transaction_open() {
            return Ended::InTransaction;
        }
    }
    let host = ctx.host();
    let known = known(executor, host, connection);
    // The arguments as written: those in order, then the one by name if
    // it was given (the checker allows no other).
    let named = args.get(1).cloned().unwrap_or(Value::None);
    let first = args.first().cloned().unwrap_or(Value::None);
    let args: &[Value] = match op {
        matter::DevicesOp::List if args.len() <= 1 => &[first],
        matter::DevicesOp::Get if args.len() == 1 => &[first],
        matter::DevicesOp::Pair | matter::DevicesOp::Remove if matches!(args.len(), 1 | 2) => {
            &[first, named]
        }
        _ => {
            return Ended::Defect(format!(
                "`{connection}.devices.{}` called with the wrong arguments",
                op.name()
            ));
        }
    };
    match (op, args) {
        (matter::DevicesOp::Pair, [code, label]) => {
            let Some(code) = setup_code(code) else {
                return Ended::Defect("a pairing code that doesn't read".into());
            };
            let label = match label {
                Value::None => None,
                Value::Text(text) => Some(text.to_string()),
                _ => return Ended::Defect("a device's label that isn't text".into()),
            };
            let Some(pairing) = ctx.new_id() else {
                return Ended::Defect("a pairing's id with no randomness to make it".into());
            };
            match start(ctx, executor, known.as_ref(), pairing, code, label, true).await {
                Ok(_) => Ended::Value(Value::uuid(&crate::uuid_text(&pairing))),
                Err(error) => Ended::Store(error),
            }
        }
        (matter::DevicesOp::Get, [device]) => {
            let Some(device) = uuid(device) else {
                return Ended::Defect("a device id that isn't a UUID".into());
            };
            let Some(held) = known else {
                return Ended::Broke(RuleKey::DeviceGone);
            };
            match one(executor, ctx.beside(&held.store), &held, &device).await {
                Ok(Some((_, record))) => Ended::Value(record),
                Ok(None) => Ended::Broke(RuleKey::DeviceGone),
                Err(Stop::Store(error)) => Ended::Store(error),
                Err(Stop::Defect(what)) => Ended::Defect(what),
            }
        }
        (matter::DevicesOp::List, [after]) => {
            let after = match after {
                Value::None => None,
                Value::Text(text) => {
                    match crate::cursor::decode(text, CURSOR_TAG, &[(0, SqlType::Int8)])
                        .and_then(|values| values.into_iter().next())
                    {
                        Some(SqlValue::Int8(node)) => Some(node),
                        _ => return Ended::BadCursor,
                    }
                }
                _ => return Ended::Defect("a page cursor that isn't text".into()),
            };
            let Some(held) = known else {
                return Ended::Value(page(Vec::new(), None));
            };
            match listed(executor, ctx.beside(&held.store), &held, after).await {
                Ok(value) => Ended::Value(value),
                Err(Stop::Store(error)) => Ended::Store(error),
                Err(Stop::Defect(what)) => Ended::Defect(what),
            }
        }
        (matter::DevicesOp::Remove, [device, forget]) => {
            let Some(device) = uuid(device) else {
                return Ended::Defect("a device id that isn't a UUID".into());
            };
            let forget = matches!(forget, Value::Bool(true));
            let Some(held) = known else {
                return Ended::Broke(RuleKey::DeviceGone);
            };
            // Another server has just taken the fabric: only it can tell
            // the device.
            if held.controller.standing() != jadpo_std::matter::Standing::Held {
                return Ended::Broke(RuleKey::Unreachable);
            }
            match remove(ctx, executor, &held, &device, forget).await {
                Ok(Gone::Removed(reason)) => Ended::Value(removal_value(reason)),
                Ok(Gone::NotThere) => Ended::Broke(RuleKey::DeviceGone),
                Ok(Gone::Unreachable) => Ended::Broke(RuleKey::Unreachable),
                Err(Stop::Store(error)) => Ended::Store(error),
                Err(Stop::Defect(what)) => Ended::Defect(what),
            }
        }
        _ => Ended::Defect(format!(
            "`{connection}.devices.{}` called with the wrong arguments",
            op.name()
        )),
    }
}

/// A test's fabric row, made with its first device.
pub(crate) const SIMULATED_FABRIC: &str = "INSERT INTO \"jadpo_matter_fabric\" (\"fabric_id\", \"next_node_id\", \"made_at\") VALUES ($1, 1, $2) ON CONFLICT (\"fabric_id\") DO NOTHING";

/// A simulated device, paired as it is made.
pub(crate) const SIMULATED_DEVICE: &str = "INSERT INTO \"jadpo_matter_devices\" (\"fabric_id\", \"node_id\", \"device_id\", \"state\", \"certificate\", \"record\", \"reachable\", \"changed_at\") VALUES ($1, $2, $3, 'paired', NULL, $4, TRUE, $5)";

/// The test vendor and product a simulated device says it is.
const SIMULATED_VENDOR: u16 = 0xFFF1;
const SIMULATED_PRODUCT: u16 = 0x8000;

/// `make.Matter.Device { device_types:, clusters:, features:, label: }`
/// in a test (area 11, "Matter in development and tests"; chunk MT5): a
/// device paired on the test's simulated fabric, an endpoint for each
/// device type from 1 with the clusters and features it requires; the
/// clusters given join the first endpoint, and each feature given every
/// endpoint with its cluster, or the first with it when none has it.
async fn made(
    ctx: &mut Ctx<'_>,
    executor: &dyn Executor,
    connection: &str,
    args: &[Value],
) -> Result<Value, Stop> {
    let host = ctx.host();
    let Some(held) = held(executor, host, connection) else {
        return Err(Stop::Defect(
            "`make.Matter.Device` with no simulated fabric".into(),
        ));
    };
    let report = simulated(args).ok_or_else(|| {
        Stop::Defect(
            "`make.Matter.Device` given what isn't a device type, cluster or feature".into(),
        )
    })?;
    let label = match args.get(3) {
        Some(Value::Text(text)) => Some(text.to_string()),
        _ => None,
    };
    let record = kept_simulated(ctx, executor, &held, label.as_deref(), &report, false).await?;
    read_record(executor, &held, &record.to_string())
}

/// A simulated device's row, paired as it is made on the fabric `held`,
/// with `Matter.DeviceAdded` in the same transaction when `announce`, as
/// `jadpo matter simulate` adds one: its record's JSON.
async fn kept_simulated(
    ctx: &mut Ctx<'_>,
    executor: &dyn Executor,
    held: &Held<'_>,
    label: Option<&str>,
    report: &Report,
    announce: bool,
) -> Result<Json, Stop> {
    let Some(device) = device_id(ctx) else {
        return Err(Stop::Store(StoreError::Unavailable));
    };
    let Some(database) = ctx.beside(&held.store) else {
        return Err(Stop::Store(StoreError::Unavailable));
    };
    let now = ctx.now();
    let fabric = SqlValue::Text(held.fabric_id.clone());
    let mut transaction = database.begin().await?;
    let before = ctx.take_deferred();
    let written = async {
        transaction
            .execute(
                SIMULATED_FABRIC,
                &[fabric.clone(), crate::outbox::micros(now)],
            )
            .await?;
        // A test's devices are numbered from 1, whatever its clock says.
        let least = if held.controller.simulated() {
            0
        } else {
            crate::steps::wall(ctx)
        };
        let rows = transaction
            .query(NEXT_NODE, &[fabric.clone(), SqlValue::Int8(least)])
            .await?;
        let Some(node) = rows.first().and_then(|row| int(row.first())) else {
            return Err(StoreError::Fault(
                "the fabric has no row to take a node id from".into(),
            ));
        };
        let record = record_json(&device, node, label, report, now);
        transaction
            .execute(
                SIMULATED_DEVICE,
                &[
                    fabric.clone(),
                    SqlValue::Int8(node),
                    SqlValue::Uuid(device),
                    SqlValue::Json(record.to_string()),
                    crate::outbox::micros(now),
                ],
            )
            .await?;
        if announce {
            let event = emitted(
                executor,
                held.plan.events.added.as_ref(),
                &json!({ "device": record, "pairing": Json::Null }),
            );
            seal(
                ctx,
                &held.store,
                transaction.as_mut(),
                event.into_iter().collect(),
            )
            .await?;
        }
        Ok(record)
    }
    .await;
    let kept = match written {
        Ok(record) => transaction.commit().await.map(|()| record),
        Err(error) => {
            let _ = transaction.rollback().await;
            Err(error)
        }
    };
    let mine = ctx.take_deferred();
    for work in before {
        ctx.defer(work);
    }
    let record = kept?;
    for work in mine {
        ctx.defer(work);
    }
    Ok(record)
}

/// What a simulated device made from `args` reports of itself.
fn simulated(args: &[Value]) -> Option<Report> {
    let variants = |value: Option<&Value>| -> Option<Vec<(String, String)>> {
        match value {
            None | Some(Value::None) => Some(Vec::new()),
            Some(Value::List(items) | Value::Set(items)) => items
                .iter()
                .map(|item| match item {
                    Value::Variant(variant) => {
                        Some((variant.ty.to_string(), variant.name.to_string()))
                    }
                    _ => None,
                })
                .collect(),
            _ => None,
        }
    };
    let types: Vec<String> = variants(args.first())?
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    let clusters: Vec<String> = variants(args.get(1))?
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    // Each feature's cluster comes beside it, as its value names only
    // the feature.
    let of: Vec<String> = match args.get(4) {
        Some(Value::List(items)) => items
            .iter()
            .map(|item| match item {
                Value::Text(text) => Some(text.to_string()),
                _ => None,
            })
            .collect::<Option<_>>()?,
        _ => Vec::new(),
    };
    let given = variants(args.get(2))?;
    if given.len() != of.len() {
        return None;
    }
    let features: Vec<(String, String)> = of
        .into_iter()
        .zip(given)
        .map(|(cluster, (_, feature))| (cluster, feature))
        .collect();
    report_of(&types, &clusters, &features)
}

/// What a simulated device reports of itself: an endpoint for each of
/// `types`, device types by their snake-case names, from 1, with the
/// clusters and features each requires; `clusters`, by snake-case name,
/// joining the first; and each of `features`, its cluster's Pascal-case
/// name and its own, every endpoint with that cluster, or the first.
fn report_of(
    types: &[String],
    clusters: &[String],
    features: &[(String, String)],
) -> Option<Report> {
    let cluster_id = |pascal: &str| {
        model::CLUSTERS
            .iter()
            .find(|c| c.name == pascal)
            .map(|c| c.id)
    };
    let mut endpoints: Vec<ReportEndpoint> = Vec::new();
    for (number, name) in (1u16..).zip(types) {
        let ty = jadpo_std::matter::data::device_type(name)?;
        let clusters: Vec<u32> = ty
            .clusters
            .iter()
            .filter(|(_, must)| *must)
            .filter_map(|(cluster, _)| cluster_id(cluster))
            .collect();
        let mut maps: Vec<(u32, u32)> = Vec::new();
        for required in ty.features {
            let (cluster, feature) = required.split_once('.')?;
            let cluster = model::CLUSTERS.iter().find(|c| c.name == cluster)?;
            let bit = cluster.features.iter().find(|f| f.name == feature)?.bit;
            add_bit(&mut maps, cluster.id, bit);
        }
        endpoints.push(ReportEndpoint {
            number,
            device_types: vec![ty.id],
            clusters,
            features: maps,
        });
    }
    let first = endpoints.first_mut()?;
    for name in clusters {
        let cluster = model::CLUSTERS.iter().find(|c| c.snake == name)?;
        if !first.clusters.contains(&cluster.id) {
            first.clusters.push(cluster.id);
        }
    }
    let mut placing: Vec<(u32, u32)> = Vec::new();
    for (pascal, name) in features {
        let cluster = model::CLUSTERS.iter().find(|c| c.name == *pascal)?;
        let bit = cluster.features.iter().find(|f| f.name == *name)?.bit;
        placing.push((cluster.id, bit));
    }
    for (cluster, bit) in placing {
        let mut placed = false;
        for endpoint in endpoints.iter_mut() {
            if endpoint.clusters.contains(&cluster) {
                add_bit(&mut endpoint.features, cluster, bit);
                placed = true;
            }
        }
        if !placed {
            let first = endpoints.first_mut()?;
            first.clusters.push(cluster);
            add_bit(&mut first.features, cluster, bit);
        }
    }
    Some(Report {
        vendor_id: SIMULATED_VENDOR,
        product_id: SIMULATED_PRODUCT,
        network: "wifi",
        attestation: "test",
        attested_by: None,
        unread: Vec::new(),
        description: Description {
            vendor_name: Some("Jadpo".to_string()),
            product_name: Some("Simulated device".to_string()),
            serial_number: None,
            unique_id: None,
            software_version: None,
            endpoints,
        },
    })
}

fn add_bit(maps: &mut Vec<(u32, u32)>, cluster: u32, bit: u32) {
    match maps.iter_mut().find(|(id, _)| *id == cluster) {
        Some((_, map)) => *map |= 1 << bit,
        None => maps.push((cluster, 1 << bit)),
    }
}

/// A new device's id: random, not ordered by time as a record's is, so
/// the first eight characters `jadpo matter` names a device by tell two
/// paired the same minute apart (area 14, "`jadpo matter`").
fn device_id(ctx: &mut Ctx<'_>) -> Option<[u8; 16]> {
    let mut id = [0u8; 16];
    if !ctx.random_bytes(&mut id) {
        return None;
    }
    id[6] = (id[6] & 0x0F) | 0x40;
    id[8] = (id[8] & 0x3F) | 0x80;
    Some(id)
}

/// Why a step stopped.
#[derive(Debug)]
enum Stop {
    Store(StoreError),
    Defect(String),
}

impl From<StoreError> for Stop {
    fn from(error: StoreError) -> Stop {
        Stop::Store(error)
    }
}

/// The parts of a `Matter.SetupCode` value; `None` for anything else.
fn setup_code(value: &Value) -> Option<jadpo_std::matter::setup_code::SetupCodeParts> {
    match value {
        Value::Secret(secret)
            if secret.kind() == jadpo_std::standard::security::MATTER_SETUP_CODE =>
        {
            jadpo_std::matter::setup_code::parse(secret.expose())
        }
        _ => None,
    }
}

pub(crate) fn uuid(value: &Value) -> Option<[u8; 16]> {
    match value {
        Value::Uuid(text) => crate::http::magic_links::parse_uuid(text),
        _ => None,
    }
}

/// Starts pairing `pairing` from `code`: the device's node id taken and
/// its rows written as `pairing`, then the controller handed the code.
/// On `jadpo dev`'s stand-in it fails at once as `not_found`, since no
/// device on it can be found, and where another server has just taken the
/// fabric as `interrupted`. `Ok` the node id given, `None` when it failed
/// at once.
async fn start(
    ctx: &mut Ctx<'_>,
    executor: &dyn Executor,
    known: Option<&Held<'_>>,
    pairing: [u8; 16],
    code: jadpo_std::matter::setup_code::SetupCodeParts,
    label: Option<String>,
    by_action: bool,
) -> Result<Option<i64>, StoreError> {
    // A test's simulated fabric pairs nothing: its devices are made
    // (area 11, "Matter in development and tests").
    let known = known.filter(|held| !held.controller.simulated());
    let Some(held) =
        known.filter(|held| held.controller.standing() == jadpo_std::matter::Standing::Held)
    else {
        if by_action && let Some(store) = crate::fabric::store(executor) {
            let reason = match known {
                Some(_) => "interrupted",
                None => "not_found",
            };
            let failed = failed_event(executor, &pairing, reason);
            publish(ctx, &store, failed).await;
        }
        return Ok(None);
    };
    let Some(device) = device_id(ctx) else {
        return Err(StoreError::Unavailable);
    };
    let Some(database) = ctx.beside(&held.store) else {
        return Err(StoreError::Unavailable);
    };
    let wall = crate::steps::wall(ctx);
    let now = crate::outbox::micros(wall);
    let mut transaction = database.begin().await?;
    let node = async {
        let rows = transaction
            .query(
                NEXT_NODE,
                &[SqlValue::Text(held.fabric_id.clone()), SqlValue::Int8(wall)],
            )
            .await?;
        let Some(node) = rows.first().and_then(|row| int(row.first())) else {
            return Err(StoreError::Fault(
                "the fabric has no row to take a node id from".into(),
            ));
        };
        transaction
            .execute(
                START,
                &[
                    SqlValue::Uuid(pairing),
                    SqlValue::Text(held.fabric_id.clone()),
                    SqlValue::Int8(node),
                    SqlValue::Uuid(device),
                    SqlValue::Text(matter::STEP_QUEUED.to_string()),
                    SqlValue::Text(
                        if by_action {
                            matter::STARTED_BY_ACTION
                        } else {
                            matter::STARTED_BY_OPERATOR
                        }
                        .to_string(),
                    ),
                    label.map_or(SqlValue::Null(SqlType::Text), SqlValue::Text),
                    now.clone(),
                ],
            )
            .await?;
        transaction
            .execute(
                KEEP_PAIRING,
                &[
                    SqlValue::Text(held.fabric_id.clone()),
                    SqlValue::Int8(node),
                    SqlValue::Uuid(device),
                    now.clone(),
                ],
            )
            .await?;
        Ok(node)
    }
    .await;
    let node = match node {
        Ok(node) => node,
        Err(error) => {
            let _ = transaction.rollback().await;
            return Err(error);
        }
    };
    transaction.commit().await?;
    let handed = held.controller.pair(Pairing {
        pairing,
        node_id: node,
        code,
    });
    if !handed {
        // The controller stopped between: nothing was asked of a device.
        let mut ctx = crate::receiving::system_ctx(executor, ctx.host(), ctx.now());
        let _ = ended(
            &mut ctx,
            executor,
            held,
            pairing,
            node,
            "interrupted",
            false,
        )
        .await;
        let work = ctx.take_deferred();
        crate::runner::run_deferred(executor, ctx.host(), work).await;
        return Ok(None);
    }
    Ok(Some(node))
}

/// One paired device's node id and record.
async fn one(
    executor: &dyn Executor,
    database: Option<Beside<'_>>,
    held: &Held<'_>,
    device: &[u8; 16],
) -> Result<Option<(i64, Value)>, Stop> {
    let Some(database) = database else {
        return Err(Stop::Store(StoreError::Unavailable));
    };
    let rows = database
        .query_once(
            DEVICE,
            &[
                SqlValue::Text(held.fabric_id.clone()),
                SqlValue::Uuid(*device),
            ],
        )
        .await?;
    let Some(row) = rows.first() else {
        return Ok(None);
    };
    let (Some(node), Some(record)) = (int(row.first()), json_text(row.get(1))) else {
        return Err(Stop::Defect("a device's row with no record".into()));
    };
    Ok(Some((node, read_record(executor, held, &record)?)))
}

/// A page of paired devices after node `after`, newest first.
async fn listed(
    executor: &dyn Executor,
    database: Option<Beside<'_>>,
    held: &Held<'_>,
    after: Option<i64>,
) -> Result<Value, Stop> {
    let Some(database) = database else {
        return Err(Stop::Store(StoreError::Unavailable));
    };
    let size = i64::try_from(matter::PAGE_SIZE).unwrap_or(100);
    let rows = database
        .query_once(
            DEVICES,
            &[
                SqlValue::Text(held.fabric_id.clone()),
                after.map_or(SqlValue::Null(SqlType::Int8), SqlValue::Int8),
                SqlValue::Int8(size + 1),
            ],
        )
        .await?;
    let more = rows.len() > matter::PAGE_SIZE;
    let mut items = Vec::new();
    let mut last = None;
    for row in rows.iter().take(matter::PAGE_SIZE) {
        let (Some(node), Some(record)) = (int(row.first()), json_text(row.get(1))) else {
            return Err(Stop::Defect("a device's row with no record".into()));
        };
        items.push(read_record(executor, held, &record)?);
        last = Some(node);
    }
    let next = match (more, last) {
        (true, Some(node)) => crate::cursor::encode(CURSOR_TAG, &[SqlValue::Int8(node)]),
        _ => None,
    };
    Ok(page(items, next))
}

fn page(items: Vec<Value>, next: Option<String>) -> Value {
    Value::record(
        crate::PAGE,
        vec![
            (Rc::from("items"), Value::list(items)),
            (
                Rc::from("next"),
                next.map_or(Value::None, |text| Value::text(&text)),
            ),
        ],
    )
}

/// A device's record, as kept, read with its type.
fn read_record(executor: &dyn Executor, held: &Held<'_>, record: &str) -> Result<Value, Stop> {
    let Some(number) = held.plan.device_json else {
        return Err(Stop::Defect(
            "a device's record with no codec to read it".into(),
        ));
    };
    executor
        .plan()
        .json
        .read(number, &with_every_cluster(record))
        .map_err(Stop::Defect)
}

/// `record` with a set of features for each cluster this release knows: one
/// kept by an earlier release has none for the clusters added since, until
/// the device answers and is read afresh.
fn with_every_cluster(record: &str) -> std::borrow::Cow<'_, str> {
    let Ok(mut read) = serde_json::from_str::<Json>(record) else {
        return record.into();
    };
    let mut added = false;
    let endpoints = read.get_mut("endpoints").and_then(Json::as_array_mut);
    for endpoint in endpoints.into_iter().flatten() {
        let Some(features) = endpoint.get_mut("features").and_then(Json::as_object_mut) else {
            continue;
        };
        for cluster in model::CLUSTERS {
            if !features.contains_key(cluster.snake) {
                features.insert(cluster.snake.to_string(), json!([]));
                added = true;
            }
        }
    }
    if added {
        read.to_string().into()
    } else {
        record.into()
    }
}

/// How a removal ended.
#[derive(Debug, PartialEq, Eq)]
enum Gone {
    /// The device left the fabric, for this reason: `removed`, `left` or
    /// `forgotten`.
    Removed(&'static str),
    /// No device on the fabric has that id.
    NotThere,
    /// It didn't answer, and wasn't to be forgotten.
    Unreachable,
}

/// Takes device `device` off the fabric: marked `removing`, told, then
/// deleted with `Matter.DeviceRemoved`; one that doesn't answer put back
/// as it was unless `forget`. Cut off while the device is told, it is
/// finished later by the server holding the fabric ([`Work`]).
async fn remove(
    ctx: &mut Ctx<'_>,
    executor: &dyn Executor,
    held: &Held<'_>,
    device: &[u8; 16],
    forget: bool,
) -> Result<Gone, Stop> {
    let Some(database) = ctx.beside(&held.store) else {
        return Err(Stop::Store(StoreError::Unavailable));
    };
    let now = crate::outbox::micros(crate::steps::wall(ctx));
    let fabric = SqlValue::Text(held.fabric_id.clone());
    let rows = database
        .query_once(
            MARK_REMOVING,
            &[fabric.clone(), SqlValue::Uuid(*device), now.clone()],
        )
        .await?;
    let Some((node, joined, simulated)) = rows.first().and_then(|row| {
        let told = |at: usize| matches!(row.get(at), Some(SqlValue::Bool(true)));
        Some((int(row.first())?, told(1), told(1) && told(2)))
    }) else {
        return Ok(Gone::NotThere);
    };
    // A simulated device is on no network to be told on.
    let answered = if simulated {
        Removed::Removed
    } else {
        held.controller.remove(node).await
    };
    let reason = match answered {
        Removed::Removed => "removed",
        Removed::Left => "left",
        Removed::Unreachable if forget => "forgotten",
        // One a failed pairing left never joined, so there is nothing to
        // put it back as.
        Removed::Unreachable if !joined => return Ok(Gone::Unreachable),
        Removed::Unreachable => {
            let rows = database
                .query_once(UNMARK, &[fabric, SqlValue::Uuid(*device), now])
                .await?;
            let Some(record) = rows.first().and_then(|row| json_text(row.first())) else {
                // Another removal of it ended meanwhile.
                return Ok(Gone::NotThere);
            };
            if let Ok(record) = serde_json::from_str(&record) {
                super::reports::watch(held, node, &record);
            }
            return Ok(Gone::Unreachable);
        }
    };
    let event = if joined {
        removed_event(executor, device, reason)
    } else {
        None
    };
    Ok(if forgotten(ctx, held, node, event).await? {
        Gone::Removed(reason)
    } else {
        Gone::NotThere
    })
}

/// Deletes node `node`'s rows, with `event`, in one transaction: `false`,
/// with no event, when they were gone already.
async fn forgotten(
    ctx: &mut Ctx<'_>,
    held: &Held<'_>,
    node: i64,
    event: Option<Emitted>,
) -> Result<bool, Stop> {
    let Some(database) = ctx.beside(&held.store) else {
        return Err(Stop::Store(StoreError::Unavailable));
    };
    let fabric = SqlValue::Text(held.fabric_id.clone());
    let mut transaction = database.begin().await?;
    let before = ctx.take_deferred();
    let written = async {
        let dropped = transaction
            .execute(DROP_NODE, &[fabric.clone(), SqlValue::Int8(node)])
            .await?;
        transaction
            .execute(DROP_STATE, &[fabric.clone(), SqlValue::Int8(node)])
            .await?;
        let event = event.filter(|_| dropped > 0);
        seal(
            ctx,
            &held.store,
            transaction.as_mut(),
            event.into_iter().collect(),
        )
        .await?;
        Ok(dropped > 0)
    }
    .await;
    let kept = match written {
        Ok(dropped) => transaction.commit().await.map(|()| dropped),
        Err(error) => {
            let _ = transaction.rollback().await;
            Err(error)
        }
    };
    let mine = ctx.take_deferred();
    for work in before {
        ctx.defer(work);
    }
    let dropped = kept?;
    for work in mine {
        ctx.defer(work);
    }
    held.controller.unwatch(node);
    count(ctx.host(), held).await;
    Ok(dropped)
}

/// Tells the controller how many devices the fabric has now, and how many
/// answer.
async fn count(host: &dyn Host, held: &Held<'_>) {
    let Some(database) = host.database(&held.store) else {
        return;
    };
    if let Ok(rows) = database
        .query_once(COUNT, &[SqlValue::Text(held.fabric_id.clone())])
        .await
        && let Some(row) = rows.first()
        && let (Some(devices), Some(reachable)) = (int(row.first()), int(row.get(1)))
    {
        held.controller.counted(devices, reachable);
    }
}

/// `Matter.RemovalReason`'s value `name`.
fn removal_value(name: &str) -> Value {
    let ordinal = matter::REMOVAL_REASONS
        .iter()
        .position(|known| *known == name)
        .and_then(|at| u32::try_from(at).ok())
        .unwrap_or(0);
    Value::variant(matter::REMOVAL_REASON, ordinal, name, Vec::new())
}

// --- events -------------------------------------------------------------------

/// An event the controller emits, read with its type.
pub(crate) struct Emitted {
    /// Its id in the outbox: `None` draws one.
    pub(crate) id: Option<[u8; 16]>,
    pub(crate) key: String,
    pub(crate) payload: String,
    pub(crate) value: Value,
}

/// Event `key`'s value from `payload`, its JSON, for the subscribers that
/// hear it; `None` when none does, or the app names no such event.
pub(crate) fn emitted(
    executor: &dyn Executor,
    key: Option<&String>,
    payload: &Json,
) -> Option<Emitted> {
    let key = key?;
    let events = executor.plan().events()?;
    events.plan.subscribers_of(key).next()?;
    let number = events
        .numbers
        .iter()
        .find(|known| known.key == *key)?
        .number;
    let payload = payload.to_string();
    let value = events.json.read(number, &payload).ok()?;
    Some(Emitted {
        id: None,
        key: key.clone(),
        payload,
        value,
    })
}

fn failed_event(executor: &dyn Executor, pairing: &[u8; 16], reason: &str) -> Option<Emitted> {
    let key = plan(executor).and_then(|plan| plan.events.failed.as_ref());
    emitted(
        executor,
        key,
        &json!({ "pairing": crate::uuid_text(pairing), "reason": reason }),
    )
}

pub(crate) fn removed_event(
    executor: &dyn Executor,
    device: &[u8; 16],
    reason: &str,
) -> Option<Emitted> {
    let key = plan(executor).and_then(|plan| plan.events.removed.as_ref());
    emitted(
        executor,
        key,
        &json!({ "device_id": crate::uuid_text(device), "reason": reason }),
    )
}

/// Writes `events` in `transaction`, each with a delivery for each
/// subscriber, and leaves the deliveries for once it commits.
pub(crate) async fn seal(
    ctx: &mut Ctx<'_>,
    store: &str,
    transaction: &mut dyn Transaction,
    events: Vec<Emitted>,
) -> Result<(), StoreError> {
    let Some(executor) = ctx.executor() else {
        return Ok(());
    };
    let Some(plan) = executor.plan().events() else {
        return Ok(());
    };
    let now = ctx.now();
    let trace = ctx.trace();
    let mut sealed = Sealed {
        outbox: Vec::new(),
        deliveries: Vec::new(),
    };
    for event in events {
        let Some(outbox) = event.id.or_else(|| ctx.new_id()) else {
            return Err(StoreError::Unavailable);
        };
        for subscriber in plan.plan.subscribers_of(&event.key) {
            let Some(id) = ctx.new_id() else {
                return Err(StoreError::Unavailable);
            };
            sealed.deliveries.push(Delivery {
                store: store.to_string(),
                id,
                outbox,
                subscriber: subscriber.key.clone(),
                event: event.key.clone(),
                value: event.value.clone(),
                emitted_at: now,
                trace,
                depth: 0,
            });
        }
        sealed.outbox.push((outbox, event.key, event.payload));
    }
    if sealed.outbox.is_empty() {
        return Ok(());
    }
    crate::outbox::write(transaction, &sealed, now, trace, 0).await?;
    ctx.defer(Deferred::Deliveries(sealed.deliveries));
    Ok(())
}

/// Publishes `event` in a transaction of its own in `store`.
pub(crate) async fn publish(ctx: &mut Ctx<'_>, store: &str, event: Option<Emitted>) {
    let Some(event) = event else {
        return;
    };
    let Some(database) = ctx.beside(store) else {
        return;
    };
    let Ok(mut transaction) = database.begin().await else {
        return;
    };
    let before = ctx.take_deferred();
    let written = seal(ctx, store, transaction.as_mut(), vec![event]).await;
    let kept = written.is_ok() && transaction.commit().await.is_ok();
    let mine = ctx.take_deferred();
    for work in before {
        ctx.defer(work);
    }
    if kept {
        for work in mine {
            ctx.defer(work);
        }
    }
}

// --- the server holding the fabric ---------------------------------------------

/// A pairing that ended with no device, whose end isn't kept yet: the
/// device's fail-safe hasn't passed, or the store couldn't be reached.
struct Ending {
    pairing: [u8; 16],
    node: i64,
    refusal: &'static str,
    /// Whether the device may hold the fabric's certificate.
    holds: bool,
    /// Not before then, in milliseconds.
    from: i64,
}

/// Why the fabric's devices couldn't be asked about in this release's
/// revocation lists, so that it isn't taken.
pub(crate) enum Unchecked {
    /// The store didn't say which there are, or keep what was found.
    Store,
    /// The lists don't read, for this reason.
    Lists(String),
}

/// What the server holding the fabric does, a piece at a time
/// ([`crate::holding`]): each pairing's steps and end, each device's
/// reports, each operator's request, and what each check of the lock finds
/// to do.
pub(crate) struct Work<'p> {
    fabric: &'p Fabric<'p>,
    /// The operators watching their own pairings, by pairing id.
    watching: RefCell<Vec<([u8; 16], Request)>>,
    ending: RefCell<Vec<Ending>>,
    /// Devices a report of which couldn't be kept, by node id: watched
    /// afresh at the lock's next check, since a new subscription's first
    /// report is the whole state.
    missed: RefCell<BTreeSet<i64>>,
    /// Devices that left the fabric, which couldn't be kept yet.
    leaving: RefCell<BTreeSet<i64>>,
    /// Whether the controller has every paired device to watch.
    watched: Cell<bool>,
    /// Whether what a stopped server left has been read.
    begun: Cell<bool>,
    /// The commands sent before then have an outcome in the log.
    settled: Cell<i64>,
    /// Why the controller didn't start, as last logged.
    failed: RefCell<Option<String>>,
    /// The devices of which this release's lists don't say whether they are
    /// revoked, by node id.
    unknown: RefCell<BTreeSet<i64>>,
}

impl<'p> Work<'p> {
    pub(crate) fn new(fabric: &'p Fabric<'p>) -> Work<'p> {
        Work {
            fabric,
            watching: RefCell::default(),
            ending: RefCell::default(),
            missed: RefCell::default(),
            leaving: RefCell::default(),
            watched: Cell::new(false),
            begun: Cell::new(false),
            settled: Cell::new(0),
            failed: RefCell::default(),
            unknown: RefCell::default(),
        }
    }

    fn host(&self) -> &'p dyn Host {
        self.fabric.host.as_ref()
    }

    fn executor(&self) -> &'p dyn Executor {
        self.fabric.executor.as_ref()
    }

    fn held(&self) -> Option<Held<'p>> {
        Some(Held {
            controller: Rc::clone(self.fabric.controller),
            fabric_id: self.fabric.fabric_id.to_string(),
            store: self.fabric.store.to_string(),
            plan: plan(self.executor())?,
        })
    }

    fn ctx(&self) -> Ctx<'p> {
        crate::receiving::system_ctx(
            self.executor(),
            self.host(),
            self.host().now_ms().unwrap_or_default(),
        )
    }

    /// The deliveries of what `ctx` wrote, about `about`, run beside the
    /// work and after what was written of the same thing before.
    fn deliver(&self, mut ctx: Ctx<'_>, about: About) {
        self.fabric.lanes.give(
            self.fabric.executor,
            self.fabric.host,
            about,
            ctx.take_deferred(),
        );
    }

    fn log(&self, event: &str, fields: Json) {
        if let Json::Object(fields) = fields {
            self.host().log(event, fields);
        }
    }

    /// What the controller has next.
    pub(crate) fn next(&self) -> crate::LocalFuture<'p, Next> {
        self.fabric.controller.next()
    }

    /// The controller stopped by itself: started again at the next check,
    /// which comes at once.
    pub(crate) fn stopped(&self) {
        self.log("matter.controller_stopped", json!({}));
    }

    /// Has device `node` watched afresh at the next check.
    pub(crate) fn missed(&self, node: i64) {
        self.missed.borrow_mut().insert(node);
    }

    /// Does `duty`: what it leads to.
    pub(crate) async fn handle(&self, duty: Duty) -> Vec<Duty> {
        match duty {
            Duty::Happened(happening) => return self.happened(happening).await,
            Duty::Asked(request) => self.asked(request).await,
            Duty::Describe(node) => self.described(node).await,
            Duty::Check => return self.check().await,
            Duty::Removals => self.removals().await,
        }
        Vec::new()
    }

    /// Asks this release's revocation lists about each device on the fabric
    /// by what was kept as it paired (area 11, "Attestation"), as this
    /// server takes the fabric and before it serves a call or listens to a
    /// device: one they name is marked revoked in the store, for every
    /// server and for good, and logged that once. It is done each time the
    /// fabric is taken, since the lists are read for the controller anyway
    /// and a device is a few lookups in them.
    pub(crate) async fn recheck(&self) -> Result<(), Unchecked> {
        let database = self
            .host()
            .database(self.fabric.store)
            .ok_or(Unchecked::Store)?;
        let fabric = SqlValue::Text(self.fabric.fabric_id.to_string());
        let rows = database
            .query_once(JOINED, std::slice::from_ref(&fabric))
            .await
            .map_err(|_| Unchecked::Store)?;
        let attested_by: Vec<Option<String>> =
            rows.iter().map(|row| json_text(row.get(2))).collect();
        let found = self
            .fabric
            .controller
            .revocations(&attested_by)
            .map_err(Unchecked::Lists)?;
        if found.len() != rows.len() {
            return Err(Unchecked::Lists(
                "The revocation lists didn't answer for every device".into(),
            ));
        }
        let (mut revoked, mut unknown) = (Vec::new(), BTreeSet::new());
        for (row, found) in rows.iter().zip(found) {
            let Some(node) = int(row.first()) else {
                return Err(Unchecked::Store);
            };
            // Marked by an earlier release, whatever this one's lists say.
            if !matches!(row.get(3), Some(SqlValue::Bool(false))) {
                revoked.push(node);
                continue;
            }
            match found {
                Revocation::Clear => {}
                Revocation::Unknown => {
                    unknown.insert(node);
                }
                Revocation::Revoked => {
                    let now = crate::outbox::micros(self.host().now_ms().unwrap_or_default());
                    let marked = database
                        .query_once(MARK_REVOKED, &[fabric.clone(), SqlValue::Int8(node), now])
                        .await
                        .map_err(|_| Unchecked::Store)?;
                    revoked.push(node);
                    if !marked.is_empty() {
                        let record = json_text(row.get(4))
                            .and_then(|record| serde_json::from_str::<Json>(&record).ok())
                            .unwrap_or_default();
                        self.log(
                            "matter.device_revoked",
                            json!({
                                "device_id": record.get("id"),
                                "node_id": node,
                                "vendor_id": record.get("vendor_id"),
                                "message": "One of the device's certificates was revoked since it paired, so the app sends it nothing and takes none of its reports until it is removed",
                            }),
                        );
                    }
                }
            }
        }
        self.fabric.controller.revoked(revoked);
        *self.unknown.borrow_mut() = unknown;
        Ok(())
    }

    /// Starts the controller, as this server takes the fabric or once it
    /// has stopped, the pairings under way before it started read first,
    /// so none started since is among them.
    ///
    /// Those pairings end as `interrupted`, as an action's subscriber hears
    /// (area 11, "Pairing, step by step"): one whose device's fail-safe has
    /// passed, or was never armed, is deleted, the device having undone it;
    /// one whose fail-safe is still running waits until it passes; and one
    /// sent `CommissioningComplete` may hold the fabric's certificate, so it
    /// is kept as `removing` and the device told to forget it.
    pub(crate) async fn begin(&self) {
        let Some(database) = self.host().database(self.fabric.store) else {
            return;
        };
        let rows = match database
            .query_once(
                STOPPED_PAIRINGS,
                &[SqlValue::Text(self.fabric.fabric_id.to_string())],
            )
            .await
        {
            Ok(rows) => rows,
            Err(error) => return self.not_started(crate::deployable::store_error(&error)),
        };
        let now = self.host().now_ms().unwrap_or_default();
        *self.ending.borrow_mut() = rows
            .iter()
            .filter_map(|row| {
                let (Some(SqlValue::Uuid(pairing)), Some(node)) = (row.first(), int(row.get(1)))
                else {
                    return None;
                };
                let holds = text(row.get(2)).as_deref() == Some("completing");
                let until = match row.get(3) {
                    Some(SqlValue::Timestamp(micros)) if !holds => micros.div_euclid(1000),
                    _ => now,
                };
                Some(Ending {
                    pairing: *pairing,
                    node,
                    refusal: "interrupted",
                    holds,
                    from: until,
                })
            })
            .collect();
        self.begun.set(true);
        self.watched.set(false);
        match self.fabric.controller.start() {
            Ok(()) => *self.failed.borrow_mut() = None,
            Err(why) => self.not_started(why),
        }
    }

    /// Logs `why` the controller didn't start, once for each reason.
    fn not_started(&self, why: String) {
        if self.failed.borrow().as_ref() != Some(&why) {
            self.log("matter.controller_failed", json!({ "message": why }));
            *self.failed.borrow_mut() = Some(why);
        }
    }

    /// What each check of the lock does: starts a controller that isn't
    /// running, ends each pairing whose time has come, has the controller
    /// watch what it doesn't yet, and settles what was cut off before it
    /// ended, a command in the log or a removal.
    async fn check(&self) -> Vec<Duty> {
        if !self.begun.get() || !self.fabric.controller.running() {
            self.begin().await;
        }
        let Some(held) = self.held() else {
            return Vec::new();
        };
        let mut told_again = false;
        let now = self.host().now_ms().unwrap_or_default();
        let (due, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut *self.ending.borrow_mut())
            .into_iter()
            .partition(|ending| ending.from <= now);
        self.ending.borrow_mut().extend(waiting);
        for ending in due {
            told_again |= ending.holds;
            self.end(&held, ending).await;
        }
        if !self.watched.get() {
            self.watched.set(self.watch(&held, None).await);
        }
        let missed = std::mem::take(&mut *self.missed.borrow_mut());
        if !missed.is_empty() && !self.watch(&held, Some(&missed)).await {
            self.missed.borrow_mut().extend(missed);
        }
        let leaving = std::mem::take(&mut *self.leaving.borrow_mut());
        for node in leaving {
            self.left(&held, node).await;
        }
        let mut ctx = self.ctx();
        let from = super::commands::settle(&mut ctx, self.executor(), &held, self.settled.get());
        self.settled.set(from.await);
        self.deliver(ctx, About::Check);
        if !told_again {
            told_again = !self.interrupted(&held).await.is_empty();
        }
        if told_again {
            vec![Duty::Removals]
        } else {
            Vec::new()
        }
    }

    /// Ends `ending`, or tries again at the next check when the store can't
    /// keep it.
    async fn end(&self, held: &Held<'_>, ending: Ending) {
        let Ending {
            pairing,
            node,
            refusal,
            holds,
            ..
        } = ending;
        let mut ctx = self.ctx();
        let ended = ended(
            &mut ctx,
            self.executor(),
            held,
            pairing,
            node,
            refusal,
            holds,
        )
        .await;
        self.deliver(ctx, About::Pairing(pairing));
        if ended.is_err() {
            self.ending.borrow_mut().push(Ending { from: 0, ..ending });
        }
        self.say(
            &pairing,
            &json!({ "failed": { "reason": refusal, "route": false } }),
            true,
        );
    }

    /// The devices whose removal never ended.
    async fn interrupted(&self, held: &Held<'_>) -> Vec<[u8; 16]> {
        let Some(database) = self.host().database(&held.store) else {
            return Vec::new();
        };
        let now = self.host().now_ms().unwrap_or_default();
        let asked = now - i64::try_from(matter::REMOVING_MAX_MS).unwrap_or(i64::MAX);
        database
            .query_once(
                INTERRUPTED_REMOVALS,
                &[
                    SqlValue::Text(held.fabric_id.clone()),
                    crate::outbox::micros(asked),
                ],
            )
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(|row| match row.first() {
                Some(SqlValue::Uuid(device)) => Some(*device),
                _ => None,
            })
            .collect()
    }

    /// Tells each device a pairing left `removing` to forget the fabric,
    /// and ends each removal that was cut off: the device deleted when it
    /// answers, and put back when it doesn't.
    async fn removals(&self) {
        let Some(held) = self.held() else {
            return;
        };
        let Some(database) = self.host().database(&held.store) else {
            return;
        };
        let left = database
            .query_once(UNFINISHED, &[SqlValue::Text(held.fabric_id.clone())])
            .await
            .unwrap_or_default();
        for node in left.iter().filter_map(|row| int(row.first())) {
            if matches!(
                self.fabric.controller.remove(node).await,
                Removed::Removed | Removed::Left
            ) {
                let mut ctx = self.ctx();
                let _ = forgotten(&mut ctx, &held, node, None).await;
            }
        }
        for device in self.interrupted(&held).await {
            let mut ctx = self.ctx();
            let _ = remove(&mut ctx, self.executor(), &held, &device, false).await;
            self.deliver(ctx, About::Removals);
        }
    }

    /// Has the controller watch every paired device, or only those `only`
    /// names; a simulated one, which starts afresh with its server, says
    /// what it now is. `false` when the store couldn't say which there are.
    async fn watch(&self, held: &Held<'_>, only: Option<&BTreeSet<i64>>) -> bool {
        let Some(database) = self.host().database(&held.store) else {
            return false;
        };
        let rows = match database
            .query_once(
                super::reports::WATCHED,
                &[SqlValue::Text(held.fabric_id.clone())],
            )
            .await
        {
            Ok(rows) => rows,
            Err(error) => {
                self.log(
                    "matter.watch_delayed",
                    json!({ "message": crate::deployable::store_error(&error) }),
                );
                return false;
            }
        };
        for row in rows {
            let (Some(node), Some(record)) = (
                int(row.first()),
                json_text(row.get(1)).and_then(|record| serde_json::from_str(&record).ok()),
            ) else {
                continue;
            };
            if only.is_some_and(|only| !only.contains(&node)) {
                continue;
            }
            if matches!(row.get(2), Some(SqlValue::Bool(true))) {
                self.simulated(held, node, &record).await;
            } else {
                super::reports::watch(held, node, &record);
            }
        }
        true
    }

    /// Reports what simulated device `node` is.
    async fn simulated(&self, held: &Held<'_>, node: i64, record: &Json) {
        let mut ctx = self.ctx();
        let _ =
            super::reports::simulated(&mut ctx, self.executor(), held, (node, record), None).await;
        self.deliver(ctx, About::Node(node));
    }

    fn say(&self, pairing: &[u8; 16], line: &Json, last: bool) {
        let mut watching = self.watching.borrow_mut();
        let Some(at) = watching.iter().position(|(id, _)| id == pairing) else {
            return;
        };
        let listening = watching
            .get(at)
            .is_some_and(|(_, watcher)| (watcher.say)(line.to_string()));
        if last || !listening {
            watching.remove(at);
        }
    }

    async fn happened(&self, happening: Happening) -> Vec<Duty> {
        let Some(held) = self.held() else {
            return Vec::new();
        };
        match happening {
            Happening::Step {
                pairing,
                step,
                fail_safe_until,
                bluetooth,
                network,
            } => {
                let kept = match self.host().database(&held.store) {
                    Some(database) => database
                        .query_once(
                            STEP,
                            &[
                                SqlValue::Uuid(pairing),
                                SqlValue::Text(step.to_string()),
                                fail_safe_until.map_or(
                                    SqlValue::Null(SqlType::Timestamp),
                                    crate::outbox::micros,
                                ),
                            ],
                        )
                        .await
                        .is_ok_and(|rows| !rows.is_empty()),
                    None => false,
                };
                // The device is told that the pairing is complete once the
                // store says it may be, and only then.
                if step == "completing" {
                    self.fabric.controller.keeps(pairing, kept);
                }
                let mut line = serde_json::Map::from_iter([("step".to_string(), json!(step))]);
                if bluetooth {
                    line.insert("bluetooth".to_string(), json!(true));
                }
                if let Some(network) = network {
                    line.insert("network".to_string(), json!(network));
                }
                self.say(&pairing, &Json::Object(line), false);
            }
            Happening::Paired {
                pairing,
                node_id,
                report,
                certificate,
            } => {
                let mut ctx = self.ctx();
                let paired = paired(
                    &mut ctx,
                    self.executor(),
                    &held,
                    pairing,
                    node_id,
                    &report,
                    certificate,
                )
                .await;
                // Before what it reports from now on.
                self.deliver(ctx, About::Node(node_id));
                match paired {
                    Ok(record) => {
                        if let Some(warning) = revocation_unknown(&record, &report) {
                            self.log("matter.revocation_unknown", warning);
                            self.unknown.borrow_mut().insert(node_id);
                        }
                        super::reports::watch(&held, node_id, &record);
                        self.say(&pairing, &json!({ "paired": record }), true);
                    }
                    Err(stop) => {
                        // A record that couldn't be kept: the device holds
                        // the fabric, so it is told to forget it.
                        let message = match &stop {
                            Stop::Store(error) => crate::deployable::store_error(error),
                            Stop::Defect(what) => what.clone(),
                        };
                        self.log(
                            "matter.record_refused",
                            json!({ "node_id": node_id, "message": message }),
                        );
                        self.end(
                            &held,
                            Ending {
                                pairing,
                                node: node_id,
                                refusal: "refused",
                                holds: true,
                                from: 0,
                            },
                        )
                        .await;
                        return vec![Duty::Removals];
                    }
                }
            }
            Happening::Failed {
                pairing,
                node_id,
                refusal,
                holds,
                route,
                detail,
            } => {
                self.log(
                    "matter.pairing_failed",
                    json!({
                        "pairing": crate::uuid_text(&pairing),
                        "reason": refusal,
                        "detail": detail,
                    }),
                );
                self.say(
                    &pairing,
                    &json!({ "failed": { "reason": refusal, "route": route, "detail": detail } }),
                    true,
                );
                self.end(
                    &held,
                    Ending {
                        pairing,
                        node: node_id,
                        refusal,
                        holds,
                        from: 0,
                    },
                )
                .await;
                if holds {
                    return vec![Duty::Removals];
                }
            }
            Happening::Reported {
                node_id,
                received_at,
                clusters,
                description,
            } => {
                let mut ctx = self.ctx();
                let heard = super::reports::reported(
                    &mut ctx,
                    self.executor(),
                    &held,
                    node_id,
                    received_at,
                    &clusters,
                )
                .await;
                self.deliver(ctx, About::Node(node_id));
                match heard {
                    Ok(Some(heard)) => {
                        if heard.returned {
                            count(self.host(), &held).await;
                        }
                        if description
                            .is_some_and(|said| super::reports::differs(&heard.record, &said))
                        {
                            return vec![Duty::Describe(node_id)];
                        }
                    }
                    // Removed since it reported.
                    Ok(None) => {}
                    Err(error) => self.unkept(node_id, &error),
                }
            }
            Happening::Unreachable { node_id } => {
                let mut ctx = self.ctx();
                let marked =
                    super::reports::unreachable(&mut ctx, self.executor(), &held, node_id).await;
                self.deliver(ctx, About::Node(node_id));
                match marked {
                    Ok(true) => count(self.host(), &held).await,
                    Ok(false) => {}
                    Err(error) => self.unkept(node_id, &error),
                }
            }
            Happening::Left { node_id } => self.left(&held, node_id).await,
            Happening::Radio(radio) => {
                let (event, fields) = match radio {
                    Radio::Refused { message } => {
                        ("matter.radio_refused", json!({ "message": message }))
                    }
                    Radio::Joined { firmware, role } => (
                        "matter.radio_joined",
                        json!({ "firmware": firmware, "role": role }),
                    ),
                    Radio::Lost { message } => ("matter.radio_lost", json!({ "message": message })),
                    Radio::Stopped { message } => {
                        ("matter.radio_stopped", json!({ "message": message }))
                    }
                    Radio::Announced {
                        interface,
                        route,
                        range,
                    } => (
                        "matter.border_router_announced",
                        json!({ "interface": interface, "route": route, "range": range }),
                    ),
                    Radio::Unannounced { message } => (
                        "matter.border_router_unannounced",
                        json!({ "message": message }),
                    ),
                    Radio::Unpublished { message } => (
                        "matter.border_router_unpublished",
                        json!({ "message": message }),
                    ),
                    Radio::Unreached { message } => (
                        "matter.border_router_unreached",
                        json!({ "message": message }),
                    ),
                };
                self.log(event, fields);
                crate::fabric::heard_now(self.host());
            }
            Happening::Trouble { what, message } => {
                self.log(
                    "matter.controller_trouble",
                    json!({ "what": what, "message": message }),
                );
            }
        }
        Vec::new()
    }

    /// What device `node` said couldn't be kept, for `error`: the device is
    /// watched afresh, and says it all again.
    fn unkept(&self, node: i64, error: &StoreError) {
        self.log(
            "matter.report_delayed",
            json!({ "node_id": node, "message": crate::deployable::store_error(error) }),
        );
        self.missed(node);
    }

    /// Device `node` left the fabric by itself, which it says once: tried
    /// again at the next check when the store can't keep it.
    async fn left(&self, held: &Held<'_>, node: i64) {
        let mut ctx = self.ctx();
        let left = super::reports::left(&mut ctx, self.executor(), held, node).await;
        self.deliver(ctx, About::Node(node));
        match left {
            Ok(true) => count(self.host(), held).await,
            Ok(false) => {}
            Err(_) => {
                self.leaving.borrow_mut().insert(node);
            }
        }
    }

    /// Reads device `node` afresh, since it says it isn't what its record
    /// says, and keeps what it is, watched from then on for the clusters
    /// it now has. One that doesn't answer is compared again when it next
    /// subscribes.
    async fn described(&self, node: i64) {
        let Some(held) = self.held() else {
            return;
        };
        let Some(said) = self.fabric.controller.describe(node).await else {
            return;
        };
        let mut ctx = self.ctx();
        let kept = super::reports::described(&mut ctx, self.executor(), &held, node, &said).await;
        self.deliver(ctx, About::Node(node));
        match kept {
            Ok(Some(record)) => super::reports::watch(&held, node, &record),
            Ok(None) => {}
            Err(error) => self.unkept(node, &error),
        }
    }

    /// Opens the pairing window of the device `found` lists for `minutes`,
    /// and the line that answers its operator: its code, given nowhere
    /// else, or why there is none.
    async fn shared(&self, held: &Held<'_>, found: &Json, minutes: u16) -> String {
        let refused = |code: &str| json!({ "refused": code, "device": found }).to_string();
        let paired = match self.paired(held, found).await {
            Ok(paired) => paired,
            Err(refusal) => return refusal.to_string(),
        };
        let id = |name: &str| {
            paired
                .record
                .get(name)
                .and_then(Json::as_u64)
                .and_then(|id| u16::try_from(id).ok())
                .unwrap_or_default()
        };
        let ids = (id("vendor_id"), id("product_id"));
        let seconds = minutes.saturating_mul(60);
        match held.controller.share(paired.node, ids, seconds).await {
            Shared::Opened(code) => share_line(found, minutes, &code),
            Shared::WindowOpen => refused("window_open"),
            Shared::Busy => refused("device_busy"),
            Shared::Refused(status) => {
                json!({ "refused": "device_refused", "device": found, "status": status })
                    .to_string()
            }
            Shared::Unreachable => refused("share_unreachable"),
        }
    }

    /// What the device `found` lists holds of cluster `cluster` on endpoint
    /// `endpoint` now, asked of the device itself: each attribute it gives,
    /// as it sends it, or why there are none. Any cluster, one Jadpo has no
    /// type for among them, so a maker's own can be looked at.
    async fn read(&self, held: &Held<'_>, found: &Json, endpoint: u16, cluster: u32) -> Json {
        let refused = |code: &str| json!({ "refused": code, "device": found });
        let paired = match self.paired(held, found).await {
            Ok(paired) => paired,
            Err(refusal) => return refusal,
        };
        let ask = matter::Ask::Read { endpoint, cluster };
        match held.controller.ask(paired.node, ask, READ_WITHIN_MS).await {
            matter::Answered::Attributes(attributes) => {
                let attributes: Vec<Json> = attributes
                    .iter()
                    .map(|(id, value)| json!({ "id": id, "value": sent(value) }))
                    .collect();
                json!({ "read": {
                    "device": found,
                    "endpoint": endpoint,
                    "cluster": cluster,
                    "attributes": attributes,
                }})
            }
            matter::Answered::Status(status) => {
                json!({ "refused": "read_refused", "device": found, "status": status })
            }
            matter::Answered::Done | matter::Answered::Unreachable | matter::Answered::Lost => {
                refused("read_unanswered")
            }
        }
    }

    /// The paired device `found` lists, one that may be asked something, or
    /// the refusal that answers its operator.
    async fn paired(&self, held: &Held<'_>, found: &Json) -> Result<super::commands::Found, Json> {
        let refused = |code: &str| json!({ "refused": code, "device": found });
        let Some(device) = found["device_id"]
            .as_str()
            .and_then(crate::http::magic_links::parse_uuid)
        else {
            return Err(refused("device_unknown"));
        };
        let ctx = self.ctx();
        let paired = match super::commands::find(&ctx, held, &device).await {
            Ok(Some(paired)) => paired,
            // One still pairing, or being removed.
            Ok(None) => return Err(refused("not_paired")),
            Err(error) => {
                return Err(json!({
                    "refused": "store",
                    "message": crate::deployable::store_error(&error),
                }));
            }
        };
        if paired.simulated {
            return Err(refused("simulated"));
        }
        if paired.revoked || held.controller.is_revoked(paired.node) {
            return Err(refused("revoked"));
        }
        Ok(paired)
    }

    /// Every device on the fabric, as an operator is told of it.
    async fn every(&self, held: &Held<'_>) -> Vec<Json> {
        let unknown = self.unknown.borrow().clone();
        every(self.host(), held, &unknown).await
    }

    async fn asked(&self, request: Request) {
        let Some(held) = self.held() else {
            let _ = (request.say)(
                json!({ "refused": "no_fabric", "message": "This server doesn't hold the fabric" })
                    .to_string(),
            );
            return;
        };
        match request.asked {
            Asked::Pair {
                ref code,
                ref label,
            } => {
                let mut ctx = self.ctx();
                let Some(pairing) = ctx.new_id() else {
                    return;
                };
                let code = code.clone();
                let label = label.clone();
                let started = start(
                    &mut ctx,
                    self.executor(),
                    Some(&held),
                    pairing,
                    code,
                    label,
                    false,
                )
                .await;
                // Nothing is waited for from here on, so the operator is
                // among those watching before the pairing's first step is
                // handled.
                self.deliver(ctx, About::Pairing(pairing));
                match started {
                    Ok(Some(node)) => {
                        let line = json!({ "started": {
                            "pairing": crate::uuid_text(&pairing),
                            "node_id": node,
                        }});
                        if (request.say)(line.to_string()) {
                            self.watching.borrow_mut().push((pairing, request));
                        }
                    }
                    Ok(None) => {
                        let _ = (request.say)(
                            json!({ "failed": { "reason": "interrupted", "route": false } })
                                .to_string(),
                        );
                    }
                    Err(error) => {
                        let _ = (request.say)(
                            json!({ "refused": "store", "message": crate::deployable::store_error(&error) })
                                .to_string(),
                        );
                    }
                }
            }
            Asked::Devices => {
                let devices = self.every(&held).await;
                let _ = (request.say)(json!({ "devices": devices }).to_string());
            }
            Asked::Device { ref device } => {
                let devices = self.every(&held).await;
                let found = named(&devices, device);
                let answer = match found {
                    Named::One(device) => {
                        let node = device["node_id"].as_i64().unwrap_or_default();
                        let route = held.controller.route(node).await;
                        json!({ "device": device, "route": route })
                    }
                    Named::None => json!({ "refused": "device_unknown" }),
                    Named::Several => json!({ "refused": "device_ambiguous" }),
                };
                let _ = (request.say)(answer.to_string());
            }
            Asked::Remove { ref device, forget } => {
                let devices = self.every(&held).await;
                let answer = match named(&devices, device) {
                    Named::One(found) => {
                        match found["device_id"]
                            .as_str()
                            .and_then(crate::http::magic_links::parse_uuid)
                        {
                            Some(id) => {
                                let node = found["node_id"].as_i64().unwrap_or_default();
                                let mut ctx = self.ctx();
                                let gone =
                                    remove(&mut ctx, self.executor(), &held, &id, forget).await;
                                self.deliver(ctx, About::Node(node));
                                match gone {
                                    Ok(Gone::Removed(reason)) => {
                                        json!({ "removed": { "device": found, "reason": reason } })
                                    }
                                    Ok(Gone::NotThere) => json!({ "refused": "device_unknown" }),
                                    Ok(Gone::Unreachable) => {
                                        json!({ "refused": "unreachable", "device": found })
                                    }
                                    Err(_) => json!({ "refused": "store" }),
                                }
                            }
                            None => json!({ "refused": "device_unknown" }),
                        }
                    }
                    Named::None => json!({ "refused": "device_unknown" }),
                    Named::Several => json!({ "refused": "device_ambiguous" }),
                };
                let _ = (request.say)(answer.to_string());
            }
            Asked::Share {
                ref device,
                minutes,
            } => {
                let devices = self.every(&held).await;
                let answer = match named(&devices, device) {
                    Named::One(found) => self.shared(&held, found, minutes).await,
                    Named::None => json!({ "refused": "device_unknown" }).to_string(),
                    Named::Several => json!({ "refused": "device_ambiguous" }).to_string(),
                };
                // `say` wipes the line once it is sent.
                let _ = (request.say)(answer);
            }
            Asked::Read {
                ref device,
                endpoint,
                cluster,
            } => {
                let devices = self.every(&held).await;
                let answer = match named(&devices, device) {
                    Named::One(found) => self.read(&held, found, endpoint, cluster).await,
                    Named::None => json!({ "refused": "device_unknown" }),
                    Named::Several => json!({ "refused": "device_ambiguous" }),
                };
                let _ = (request.say)(answer.to_string());
            }
            Asked::Log {
                since,
                ref device,
                ref by,
            } => {
                let devices = self.every(&held).await;
                let answer = match device.as_deref().map(|device| named(&devices, device)) {
                    Some(Named::None) => json!({ "refused": "device_unknown" }),
                    Some(Named::Several) => json!({ "refused": "device_ambiguous" }),
                    named => {
                        let one = match named {
                            Some(Named::One(found)) => found["device_id"]
                                .as_str()
                                .and_then(crate::http::magic_links::parse_uuid),
                            _ => None,
                        };
                        match logged(self.host(), &held, since, one, by.as_deref(), &devices).await
                        {
                            Ok(mut entries) => {
                                let more = entries.len() > LOG_LISTED;
                                entries.truncate(LOG_LISTED);
                                json!({ "entries": entries, "more": more })
                            }
                            Err(_) => json!({ "refused": "store" }),
                        }
                    }
                };
                let _ = (request.say)(answer.to_string());
            }
            Asked::Simulate {
                ref device_type,
                ref label,
            } => {
                let answer = match report_of(std::slice::from_ref(device_type), &[], &[]) {
                    None => json!({ "refused": "device_type_unknown" }),
                    Some(report) => {
                        let mut ctx = self.ctx();
                        let kept = kept_simulated(
                            &mut ctx,
                            self.executor(),
                            &held,
                            label.as_deref(),
                            &report,
                            true,
                        )
                        .await;
                        let node = kept
                            .as_ref()
                            .ok()
                            .and_then(|record| record["node_id"].as_i64())
                            .unwrap_or_default();
                        self.deliver(ctx, About::Node(node));
                        count(self.host(), &held).await;
                        match kept {
                            Ok(record) => {
                                self.simulated(&held, node, &record).await;
                                json!({ "simulated": record })
                            }
                            Err(_) => json!({ "refused": "store" }),
                        }
                    }
                };
                let _ = (request.say)(answer.to_string());
            }
        }
    }
}

/// How long `jadpo matter read` waits for a device: one asleep on a battery
/// answers only as it next wakes.
const READ_WITHIN_MS: u64 = 30_000;

/// `value` as a device sent it, in JSON: a structure's fields by their tags,
/// and bytes in hexadecimal after `0x`.
fn sent(value: &matter::Element) -> Json {
    use matter::Element;
    match value {
        Element::Null => Json::Null,
        Element::Bool(flag) => json!(flag),
        Element::Signed(number) => json!(number),
        Element::Unsigned(number) => json!(number),
        Element::Float(number) => json!(number),
        Element::Text(text) => json!(text),
        Element::Bytes(bytes) => {
            let mut text = String::from("0x");
            for byte in bytes {
                text.push_str(&format!("{byte:02X}"));
            }
            json!(text)
        }
        Element::Struct(fields) => fields
            .iter()
            .map(|(tag, value)| (tag.to_string(), sent(value)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        Element::List(items) => items.iter().map(sent).collect(),
    }
}

/// What `jadpo matter share` is answered of device `device` once its window
/// is open for `minutes`, the one line that holds its `code`. The codes are
/// written into it in one go, digits and Base-38, which JSON takes as they
/// are, so no copy of them is left behind.
fn share_line(device: &Json, minutes: u16, code: &crate::fabric::SharingCode) -> String {
    let device = device.to_string();
    let parts = [
        "{\"shared\":{\"device\":",
        &device,
        ",\"code\":\"",
        &code.manual,
        "\",\"qr_code\":\"",
        &code.qr,
        "\",\"window_minutes\":",
        &minutes.to_string(),
        ",\"replaced\":",
        if code.replaced { "true" } else { "false" },
        "}}",
    ];
    // Room for the whole of it at once, as it isn't copied as it grows.
    let mut line = String::with_capacity(parts.iter().map(|part| part.len()).sum());
    for part in parts {
        line.push_str(part);
    }
    line
}

/// The most entries `jadpo matter log` lists: one more is read, to say
/// there are more.
const LOG_LISTED: usize = 1000;

/// The command log's entries on the fabric, newest first, as `jadpo matter
/// log` lists them (area 14, chunk MT5).
pub(crate) const LOGGED: &str = "SELECT \"device_id\", \"endpoint\", \"cluster\", \"command\", \"fields\", \"principal\", \"action\", \"request_id\", \"outcome\", \"sent_at\", \"id\" FROM \"jadpo_matter_log\" WHERE \"fabric_id\" = $1 AND \"sent_at\" >= $2 AND ($3::uuid IS NULL OR \"device_id\" = $3) AND ($4::text IS NULL OR \"principal\" = $4) ORDER BY \"sent_at\" DESC, \"id\" DESC LIMIT 1001";

/// Each entry sent from `since`, as `--json` gives it, with its device's
/// label from `devices` where it is still on the fabric.
async fn logged(
    host: &dyn Host,
    held: &Held<'_>,
    since: i64,
    device: Option<[u8; 16]>,
    by: Option<&str>,
    devices: &[Json],
) -> Result<Vec<Json>, StoreError> {
    let Some(database) = host.database(&held.store) else {
        return Err(StoreError::Unavailable);
    };
    let rows = database
        .query_once(
            LOGGED,
            &[
                SqlValue::Text(held.fabric_id.clone()),
                crate::outbox::micros(since),
                device.map_or(SqlValue::Null(SqlType::Uuid), SqlValue::Uuid),
                by.map_or(SqlValue::Null(SqlType::Text), |by| {
                    SqlValue::Text(by.to_string())
                }),
            ],
        )
        .await?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            let Some(SqlValue::Uuid(device)) = row.first() else {
                return None;
            };
            let device = crate::uuid_text(device);
            let label = devices
                .iter()
                .find(|known| known["device_id"] == device.as_str())
                .and_then(|known| known["label"].as_str().map(str::to_string));
            let sent_at = match row.get(9) {
                Some(SqlValue::Timestamp(micros)) => micros.div_euclid(1000),
                _ => return None,
            };
            let Some(SqlValue::Uuid(id)) = row.get(10) else {
                return None;
            };
            Some(json!({
                "id": crate::uuid_text(id),
                "sent_at": jadpo_std::format_instant(sent_at),
                "principal": text(row.get(5)),
                "action": text(row.get(6)),
                "request_id": text(row.get(7)),
                "device_id": device,
                "label": label,
                "endpoint": int(row.get(1)),
                "cluster": text(row.get(2)),
                "command": text(row.get(3)),
                "fields": text(row.get(4)),
                "outcome": text(row.get(8)),
            }))
        })
        .collect())
}

/// The device's record kept as `paired`, its pairing deleted and
/// `Matter.DeviceAdded` written, in one transaction; its record's JSON.
async fn paired(
    ctx: &mut Ctx<'_>,
    executor: &dyn Executor,
    held: &Held<'_>,
    pairing: [u8; 16],
    node: i64,
    report: &Report,
    certificate: Vec<u8>,
) -> Result<Json, Stop> {
    let Some(database) = ctx.beside(&held.store) else {
        return Err(Stop::Store(StoreError::Unavailable));
    };
    let rows = database
        .query_once(PAIRING, &[SqlValue::Uuid(pairing)])
        .await?;
    let Some(row) = rows.first() else {
        return Err(Stop::Defect("a pairing with no row".into()));
    };
    let Some(SqlValue::Uuid(device)) = row.first() else {
        return Err(Stop::Defect("a pairing with no device id".into()));
    };
    let by_action = text(row.get(1)).as_deref() == Some(matter::STARTED_BY_ACTION);
    let label = text(row.get(2));
    let record = record_json(device, node, label.as_deref(), report, ctx.now());
    // The record reads with its type before it is kept.
    let _ = read_record(executor, held, &record.to_string())?;
    let event = emitted(
        executor,
        held.plan.events.added.as_ref(),
        &json!({
            "device": record,
            "pairing": if by_action { Json::String(crate::uuid_text(&pairing)) } else { Json::Null },
        }),
    );
    let fabric = SqlValue::Text(held.fabric_id.clone());
    let now = crate::outbox::micros(ctx.now());
    let mut transaction = database.begin().await?;
    let before = ctx.take_deferred();
    let written = async {
        let changed = transaction
            .execute(
                PAIRED,
                &[
                    fabric.clone(),
                    SqlValue::Int8(node),
                    SqlValue::Bytes(certificate),
                    SqlValue::Json(record.to_string()),
                    now,
                    report
                        .attested_by
                        .clone()
                        .map_or(SqlValue::Null(SqlType::Json), SqlValue::Json),
                ],
            )
            .await?;
        if changed != 1 {
            return Err(StoreError::Fault("a paired device with no row".into()));
        }
        transaction
            .execute(ENDED, &[SqlValue::Uuid(pairing)])
            .await?;
        seal(
            ctx,
            &held.store,
            transaction.as_mut(),
            event.into_iter().collect(),
        )
        .await
    }
    .await;
    let kept = match written {
        Ok(()) => transaction.commit().await,
        Err(error) => {
            let _ = transaction.rollback().await;
            Err(error)
        }
    };
    let mine = ctx.take_deferred();
    for work in before {
        ctx.defer(work);
    }
    kept?;
    for work in mine {
        ctx.defer(work);
    }
    count(ctx.host(), held).await;
    Ok(record)
}

/// A pairing that ended without a device: its rows deleted, or the
/// device's kept as `removing` when it may hold the fabric's certificate,
/// and `Matter.PairingFailed` written when an action started it.
async fn ended(
    ctx: &mut Ctx<'_>,
    executor: &dyn Executor,
    held: &Held<'_>,
    pairing: [u8; 16],
    node: i64,
    refusal: &str,
    holds: bool,
) -> Result<(), Stop> {
    let Some(database) = ctx.beside(&held.store) else {
        return Err(Stop::Store(StoreError::Unavailable));
    };
    let rows = database
        .query_once(PAIRING, &[SqlValue::Uuid(pairing)])
        .await?;
    let Some(row) = rows.first() else {
        // Ended already.
        return Ok(());
    };
    let by_action = text(row.get(1)).as_deref() == Some(matter::STARTED_BY_ACTION);
    let event = if by_action {
        failed_event(executor, &pairing, refusal)
    } else {
        None
    };
    let fabric = SqlValue::Text(held.fabric_id.clone());
    let now = crate::outbox::micros(ctx.now());
    let mut transaction = database.begin().await?;
    let before = ctx.take_deferred();
    let written = async {
        if holds {
            transaction
                .execute(HELD_ANYWAY, &[fabric.clone(), SqlValue::Int8(node), now])
                .await?;
        } else {
            transaction
                .execute(DROP_NODE, &[fabric.clone(), SqlValue::Int8(node)])
                .await?;
        }
        transaction
            .execute(ENDED, &[SqlValue::Uuid(pairing)])
            .await?;
        seal(
            ctx,
            &held.store,
            transaction.as_mut(),
            event.into_iter().collect(),
        )
        .await
    }
    .await;
    let kept = match written {
        Ok(()) => transaction.commit().await,
        Err(error) => {
            let _ = transaction.rollback().await;
            Err(error)
        }
    };
    let mine = ctx.take_deferred();
    for work in before {
        ctx.defer(work);
    }
    kept?;
    for work in mine {
        ctx.defer(work);
    }
    count(ctx.host(), held).await;
    Ok(())
}

/// Every device on the fabric, as `jadpo matter devices` lists them: each
/// paired device's record with its state, whether it answers, whether it
/// says it holds no fabric of this app's, when it last reported and whether
/// it is revoked, which isn't known of `unknown`'s, and the
/// node id, id, state and label of one pairing or being removed.
async fn every(host: &dyn Host, held: &Held<'_>, unknown: &BTreeSet<i64>) -> Vec<Json> {
    let Some(database) = host.database(&held.store) else {
        return Vec::new();
    };
    let Ok(rows) = database
        .query_once(
            EVERY_DEVICE,
            &[SqlValue::Text(held.fabric_id.clone()), SqlValue::Int8(1000)],
        )
        .await
    else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let node = int(row.first())?;
            let Some(SqlValue::Uuid(device)) = row.get(1) else {
                return None;
            };
            let state = text(row.get(2))?;
            let mut shown = json_text(row.get(3))
                .and_then(|record| serde_json::from_str::<Json>(&record).ok())
                .unwrap_or_else(|| {
                    json!({
                        "id": crate::uuid_text(device),
                        "node_id": node,
                        "label": text(row.get(4)),
                    })
                });
            if let Some(object) = shown.as_object_mut() {
                object.insert("node_id".into(), json!(node));
                object.insert("device_id".into(), json!(crate::uuid_text(device)));
                object.insert("state".into(), json!(state));
                // `null` for one no report has come from since Jadpo
                // began to keep it.
                let reachable = match row.get(5) {
                    Some(SqlValue::Bool(reachable)) => json!(reachable),
                    _ => Json::Null,
                };
                object.insert("reachable".into(), reachable);
                object.insert("disowned".into(), json!(held.controller.disowned(node)));
                let kept = match row.get(6) {
                    Some(SqlValue::Timestamp(at)) => Some(at.div_euclid(1000)),
                    _ => None,
                };
                let heard = held.controller.heard(node).max(kept);
                object.insert(
                    "last_report_at".into(),
                    json!(heard.map(jadpo_std::format_instant)),
                );
                let revoked_at = match row.get(8) {
                    Some(SqlValue::Timestamp(at)) => Some(at.div_euclid(1000)),
                    _ => None,
                };
                // `null` for one that has no certificate to revoke.
                let revocation = match row.get(7) {
                    _ if revoked_at.is_some() => json!("revoked"),
                    Some(SqlValue::Bool(true)) if unknown.contains(&node) => json!("unknown"),
                    Some(SqlValue::Bool(true)) => json!("clear"),
                    _ => Json::Null,
                };
                object.insert("revocation".into(), revocation);
                object.insert(
                    "revoked_at".into(),
                    json!(revoked_at.map(jadpo_std::format_instant)),
                );
            }
            Some(shown)
        })
        .collect()
}

/// Which of `devices` an operator's `written` names.
enum Named<'a> {
    One(&'a Json),
    None,
    Several,
}

/// The device `written` names: its id, the first eight characters of it,
/// or its label when one device has it (area 14, "`jadpo matter`").
fn named<'a>(devices: &'a [Json], written: &str) -> Named<'a> {
    let written = written.trim();
    let lower = written.to_ascii_lowercase();
    let by_id: Vec<&Json> = devices
        .iter()
        .filter(|device| {
            device["device_id"]
                .as_str()
                .is_some_and(|id| id == lower || (lower.len() == 8 && id.starts_with(&lower)))
        })
        .collect();
    let found = if by_id.is_empty() {
        devices
            .iter()
            .filter(|device| device["label"].as_str() == Some(written))
            .collect()
    } else {
        by_id
    };
    match found.as_slice() {
        [one] => Named::One(one),
        [] => Named::None,
        _ => Named::Several,
    }
}

// --- a device's record ----------------------------------------------------------

/// A device's record, `Matter.Device` in its JSON (area 11, "Devices and
/// endpoints"), from what it reported as it paired: each device type,
/// cluster and feature Jadpo knows by name, and any other by its number.
pub fn record_json(
    device: &[u8; 16],
    node: i64,
    label: Option<&str>,
    report: &Report,
    paired_at: i64,
) -> Json {
    let id = crate::uuid_text(device);
    let mut record = json!({
        "id": id,
        "node_id": node,
        "label": label,
        "vendor_id": report.vendor_id,
        "product_id": report.product_id,
        "network": report.network,
        "attestation": report.attestation,
        "paired_at": jadpo_std::format_instant(paired_at),
    });
    if let Some(fields) = record.as_object_mut() {
        fields.extend(described(&id, &report.description));
    }
    record
}

/// What `matter.revocation_unknown` logs of the device `record` describes,
/// as it pairs: the revocation lists this release couldn't read that may
/// name one of its certificates; `None` when there is none.
fn revocation_unknown(record: &Json, report: &Report) -> Option<Json> {
    if report.unread.is_empty() {
        return None;
    }
    let lists: Vec<Json> = report
        .unread
        .iter()
        .map(|(label, why)| json!({ "label": label, "why": why }))
        .collect();
    Some(json!({
        "device_id": record["id"],
        "node_id": record["node_id"],
        "vendor_id": record["vendor_id"],
        "lists": lists,
        "message": "The device paired, and whether its certificates are revoked isn't known: a revocation list that may name them couldn't be read when this release of Jadpo was made",
    }))
}

/// The fields of the record of the device whose id is `id` that it gives
/// itself, `said`.
pub(crate) fn described(id: &str, said: &Description) -> serde_json::Map<String, Json> {
    let endpoints: Vec<Json> = said
        .endpoints
        .iter()
        .map(|endpoint| {
            json!({
                "endpoint": { "device_id": id, "number": endpoint.number },
                "device_types": endpoint.device_types.iter().map(|ty| device_type(*ty)).collect::<Vec<_>>(),
                "clusters": endpoint.clusters.iter().map(|cluster| cluster_name(*cluster)).collect::<Vec<_>>(),
                "features": features(&endpoint.features),
            })
        })
        .collect();
    [
        ("vendor_name", json!(said.vendor_name)),
        ("product_name", json!(said.product_name)),
        ("serial_number", json!(said.serial_number)),
        ("unique_id", json!(said.unique_id)),
        ("software_version", json!(said.software_version)),
        ("endpoints", Json::Array(endpoints)),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_string(), value))
    .collect()
}

fn other(value: u32) -> Json {
    json!({ "tag": "other", "value": value })
}

fn device_type(id: u32) -> Json {
    model::DEVICE_TYPES
        .iter()
        .find(|ty| ty.id == id)
        .map_or_else(|| other(id), |ty| Json::String(ty.name.to_string()))
}

fn cluster_name(id: u32) -> Json {
    model::CLUSTERS
        .iter()
        .find(|cluster| cluster.id == id)
        .map_or_else(
            || other(id),
            |cluster| Json::String(cluster.snake.to_string()),
        )
}

/// `Matter.Features`: for each cluster Jadpo knows, the set of optional
/// features the endpoint's feature map says, a bit Jadpo doesn't know by
/// its number; empty for a cluster the endpoint hasn't.
fn features(maps: &[(u32, u32)]) -> Json {
    let mut out = serde_json::Map::new();
    for cluster in model::CLUSTERS {
        let map = maps
            .iter()
            .find(|(id, _)| *id == cluster.id)
            .map_or(0, |(_, map)| *map);
        let set: Vec<Json> = (0..32u32)
            .filter(|bit| map & (1 << bit) != 0)
            .map(|bit| {
                cluster
                    .features
                    .iter()
                    .find(|feature| feature.bit == bit)
                    .map_or_else(
                        || other(bit),
                        |feature| Json::String(feature.name.to_string()),
                    )
            })
            .collect();
        out.insert(cluster.snake.to_string(), Json::Array(set));
    }
    Json::Object(out)
}

pub(crate) fn int(value: Option<&SqlValue>) -> Option<i64> {
    match value? {
        SqlValue::Int8(value) => Some(*value),
        SqlValue::Int4(value) => Some(i64::from(*value)),
        SqlValue::Int2(value) => Some(i64::from(*value)),
        _ => None,
    }
}

pub(crate) fn text(value: Option<&SqlValue>) -> Option<String> {
    match value? {
        SqlValue::Text(text) => Some(text.clone()),
        _ => None,
    }
}

pub(crate) fn json_text(value: Option<&SqlValue>) -> Option<String> {
    match value? {
        SqlValue::Json(text) | SqlValue::Text(text) => Some(text.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> Report {
        Report {
            vendor_id: 0xFFF1,
            product_id: 0x8000,
            network: "wifi",
            attestation: "test",
            attested_by: None,
            unread: Vec::new(),
            description: Description {
                vendor_name: Some("Example".into()),
                product_name: Some("Lamp".into()),
                serial_number: None,
                unique_id: None,
                software_version: Some("1.0".into()),
                endpoints: vec![ReportEndpoint {
                    number: 1,
                    device_types: vec![257, 0xFFF1_0001],
                    clusters: vec![6, 8, 0x0405_0000],
                    features: vec![(6, 0b1 | 1 << 20)],
                }],
            },
        }
    }

    #[test]
    fn a_record_names_what_jadpo_knows_and_numbers_the_rest() {
        let record = record_json(&[7; 16], 3, Some("Desk lamp"), &report(), 0);
        let endpoint = &record["endpoints"][0];
        assert_eq!(endpoint["endpoint"]["number"], 1);
        assert_eq!(endpoint["device_types"][0], "dimmable_light");
        assert_eq!(endpoint["device_types"][1]["tag"], "other");
        assert_eq!(endpoint["clusters"][1], "level_control");
        assert_eq!(endpoint["clusters"][2]["value"], 0x0405_0000);
        assert_eq!(endpoint["features"]["on_off"][0], "lighting");
        assert_eq!(endpoint["features"]["on_off"][1]["value"], 20);
        assert_eq!(endpoint["features"]["thermostat"], json!([]));
        assert_eq!(record["label"], "Desk lamp");
        assert_eq!(record["paired_at"], "1970-01-01T00:00:00Z");
    }

    /// A device whose maker's revocation list couldn't be read is named in
    /// a warning, and one whose lists were all read in none.
    #[test]
    fn a_device_that_may_be_revoked_is_warned_of() {
        let mut report = report();
        let record = record_json(&[7; 16], 3, None, &report, 0);
        assert_eq!(revocation_unknown(&record, &report), None);
        report.unread = vec![("Example PAA".into(), "its list couldn't be read".into())];
        let warning = revocation_unknown(&record, &report).expect("a warning");
        assert_eq!(warning["device_id"], record["id"]);
        assert_eq!(warning["node_id"], 3);
        assert_eq!(warning["vendor_id"], 0xFFF1);
        assert_eq!(
            warning["lists"],
            json!([{ "label": "Example PAA", "why": "its list couldn't be read" }])
        );
    }

    #[test]
    fn a_device_is_named_by_its_id_its_short_id_or_its_label() {
        let devices = vec![
            json!({"device_id": "4c1e77a0-0000-4000-8000-000000000001", "label": "Desk lamp"}),
            json!({"device_id": "9b20d3f1-0000-4000-8000-000000000002", "label": "Hall"}),
            json!({"device_id": "9b20d3f2-0000-4000-8000-000000000003", "label": "Hall"}),
        ];
        assert!(matches!(named(&devices, "4c1e77a0"), Named::One(_)));
        assert!(matches!(
            named(&devices, "4C1E77A0-0000-4000-8000-000000000001"),
            Named::One(_)
        ));
        assert!(matches!(named(&devices, "Desk lamp"), Named::One(_)));
        assert!(matches!(named(&devices, "Hall"), Named::Several));
        assert!(matches!(named(&devices, "4c1e"), Named::None));
    }
}
