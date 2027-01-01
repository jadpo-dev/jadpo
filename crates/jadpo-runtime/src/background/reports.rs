//! What devices report, as events (area 11, "What devices report" and
//! "Subscriptions"; chunk MT6).
//!
//! The server holding the fabric has its controller keep a subscription on
//! each paired device ([`watch`]), for the clusters `receiving:` lists that
//! the device has, and handles each report in one transaction
//! ([`reported`]): the device's row is locked, each cluster's attributes
//! are compared with what `jadpo_matter_state` keeps of it, and where any
//! changed the state is kept and the cluster's `Changed` event written to
//! the outbox. A report that changes nothing writes nothing, so a
//! subscription opened again, whose first report is the whole state, emits
//! only what changed meanwhile, and one delivered twice emits once. With
//! nothing kept, as after a device is paired, all it reports is a change.
//!
//! An event's outbox id is made from the device, the endpoint, the cluster
//! and the device's data version ([`event_id`]). A device may count its
//! versions afresh, so an id the outbox already holds isn't used again:
//! the change is written under a new one, never lost.
//!
//! A device that stops answering is marked so with
//! `Matter.ReachabilityChanged`, once, and again when it next reports
//! ([`unreachable`], [`reported`]); one whose descriptor or basic
//! information no longer matches its record is read afresh and its record
//! changed with `Matter.DeviceChanged` ([`differs`], [`described`]); one
//! that no longer holds the fabric is deleted with `Matter.DeviceRemoved`
//! ([`left`]).
//!
//! The state is kept as an object of the attributes the device has, by
//! name, each as Matter carries it ([`as_json`]): a number, `true`, text, a
//! list, bytes as `{"hex": "…"}`, a struct as an object of its fields by
//! number. An attribute Jadpo doesn't know is left out, and so is one the
//! specification doesn't allow, of another kind or outside its bounds,
//! which is logged ([`crate::commands::decode`]): what is kept always makes
//! an event. A cluster on an endpoint the device's record doesn't have it
//! on is left out too, until the record is read afresh.

use std::collections::BTreeSet;
use std::rc::Rc;

use jadpo_std::matter::{Element, data as model, positions};
use jadpo_value::Value;
use serde_json::{Map, Value as Json, json};

use crate::Database as _;
use crate::commands;
use crate::devices::{Emitted, Held, emitted, int, json_text, removed_event, seal};
use crate::fabric::{Description, Reported, Watch};
use crate::{Ctx, Executor, SqlType, SqlValue, StoreError, Transaction};

/// Each paired device that isn't revoked, with its record and whether it is
/// a simulated one, which holds no certificate.
pub(crate) const WATCHED: &str = "SELECT \"node_id\", \"record\", \"certificate\" IS NULL FROM \"jadpo_matter_devices\" WHERE \"fabric_id\" = $1 AND \"state\" = 'paired' AND \"revoked_at\" IS NULL ORDER BY \"node_id\"";

/// A device that has a record, its row locked: one being removed may still
/// be kept, and nothing a revoked one says is.
pub(crate) const LOCK: &str = "SELECT \"device_id\", \"record\", \"reachable\" FROM \"jadpo_matter_devices\" WHERE \"fabric_id\" = $1 AND \"node_id\" = $2 AND \"record\" IS NOT NULL AND \"revoked_at\" IS NULL FOR UPDATE";

/// What is kept of the device's endpoints, by cluster.
pub(crate) const STATE: &str = "SELECT \"endpoint\", \"cluster\", \"state\" FROM \"jadpo_matter_state\" WHERE \"fabric_id\" = $1 AND \"node_id\" = $2";

/// A cluster's state, changed.
pub(crate) const KEEP_STATE: &str = "INSERT INTO \"jadpo_matter_state\" (\"fabric_id\", \"node_id\", \"endpoint\", \"cluster\", \"state\", \"data_version\", \"reported_at\") VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (\"fabric_id\", \"node_id\", \"endpoint\", \"cluster\") DO UPDATE SET \"state\" = EXCLUDED.\"state\", \"data_version\" = EXCLUDED.\"data_version\", \"reported_at\" = EXCLUDED.\"reported_at\"";

/// Whether the outbox holds an event with this id.
pub(crate) const WRITTEN: &str = "SELECT 1 FROM \"jadpo_outbox\" WHERE \"id\" = $1";

/// Whether the device answers, changed.
pub(crate) const REACHABLE: &str = "UPDATE \"jadpo_matter_devices\" SET \"reachable\" = $3, \"changed_at\" = $4 WHERE \"fabric_id\" = $1 AND \"node_id\" = $2";

/// The device's record, changed.
pub(crate) const RECORD: &str = "UPDATE \"jadpo_matter_devices\" SET \"record\" = $3, \"changed_at\" = $4 WHERE \"fabric_id\" = $1 AND \"node_id\" = $2";

/// A device that left by itself: one being removed is the removal's, and a
/// revoked one is removed only by being asked to be.
pub(crate) const LEFT: &str = "DELETE FROM \"jadpo_matter_devices\" WHERE \"fabric_id\" = $1 AND \"node_id\" = $2 AND \"state\" = 'paired' AND \"revoked_at\" IS NULL RETURNING \"device_id\"";

/// Has the controller watch device `node`, whose record is `record`, for
/// the clusters `receiving:` lists that it has. A device with none is
/// watched all the same: whether it answers, and what it is, are its
/// record's. A revoked one never is.
pub(crate) fn watch(held: &Held<'_>, node: i64, record: &Json) {
    if held.controller.is_revoked(node) {
        return;
    }
    held.controller.watch(Watch {
        node_id: node,
        clusters: held
            .plan
            .events
            .reports
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| !endpoints_with(record, *id).is_empty())
            .collect(),
        positions: if held.plan.events.positions.is_some() {
            unknown_clusters(record)
        } else {
            Vec::new()
        },
        min_interval_ms: held.plan.min_interval_ms,
        max_interval_ms: held.plan.max_interval_ms,
    });
}

/// The endpoints of the device `record` describes that have the cluster
/// `id`.
fn endpoints_with(record: &Json, id: u32) -> Vec<u16> {
    let Some(cluster) = model::model::CLUSTERS.iter().find(|known| known.id == id) else {
        return Vec::new();
    };
    record["endpoints"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|endpoint| {
            endpoint["clusters"]
                .as_array()
                .is_some_and(|clusters| clusters.iter().any(|known| known == cluster.snake))
        })
        .filter_map(number)
        .collect()
}

/// Each endpoint of the device `record` describes with each of its clusters
/// Jadpo has no types for, as a maker's own is.
fn unknown_clusters(record: &Json) -> Vec<(u16, u32)> {
    let endpoints = record["endpoints"].as_array().into_iter().flatten();
    endpoints
        .filter_map(|endpoint| Some((number(endpoint)?, endpoint["clusters"].as_array()?)))
        .flat_map(|(number, clusters)| {
            clusters.iter().filter_map(move |cluster| {
                let id = u32::try_from(cluster["value"].as_u64()?).ok()?;
                (cluster["tag"] == "other").then_some((number, id))
            })
        })
        .collect()
}

/// The number of an endpoint in a device's record.
fn number(endpoint: &Json) -> Option<u16> {
    endpoint
        .pointer("/endpoint/number")
        .and_then(Json::as_u64)
        .and_then(|number| u16::try_from(number).ok())
}

/// Runs `work` in a transaction of its own in the events store: the
/// deliveries of the events it writes are left for once it has committed,
/// and none when it hasn't.
pub(crate) async fn in_transaction<'c, T>(
    ctx: &mut Ctx<'c>,
    store: &str,
    work: impl AsyncFnOnce(&mut Ctx<'c>, &mut dyn Transaction) -> Result<T, StoreError>,
) -> Result<T, StoreError> {
    let Some(database) = ctx.beside(store) else {
        return Err(StoreError::Unavailable);
    };
    let mut transaction = database.begin().await?;
    let before = ctx.take_deferred();
    let written = work(ctx, transaction.as_mut()).await;
    let kept = match written {
        Ok(value) => transaction.commit().await.map(|()| value),
        Err(error) => {
            let _ = transaction.rollback().await;
            Err(error)
        }
    };
    let mine = ctx.take_deferred();
    for work in before {
        ctx.defer(work);
    }
    let value = kept?;
    for work in mine {
        ctx.defer(work);
    }
    Ok(value)
}

/// A device's row, locked by the transaction that read it.
struct Locked {
    device: [u8; 16],
    record: Json,
    /// Whether it answered when last heard from: `None` for one paired by
    /// a Jadpo that didn't keep it.
    reachable: Option<bool>,
}

async fn lock(
    transaction: &mut dyn Transaction,
    fabric: &SqlValue,
    node: i64,
) -> Result<Option<Locked>, StoreError> {
    let rows = transaction
        .query(LOCK, &[fabric.clone(), SqlValue::Int8(node)])
        .await?;
    let Some(row) = rows.first() else {
        return Ok(None);
    };
    let (Some(SqlValue::Uuid(device)), Some(record)) = (row.first(), json_text(row.get(1))) else {
        return Ok(None);
    };
    Ok(Some(Locked {
        device: *device,
        record: serde_json::from_str(&record)
            .map_err(|_| StoreError::Fault("a device's record that isn't JSON".into()))?,
        reachable: match row.get(2) {
            Some(SqlValue::Bool(reachable)) => Some(*reachable),
            _ => None,
        },
    }))
}

/// What a report left of the device it came from.
pub(crate) struct Heard {
    pub(crate) record: Json,
    /// It wasn't known to answer, and now is.
    pub(crate) returned: bool,
}

/// Keeps what device `node` reported at `received_at`, with the events for
/// what changed: `None` when the device is no longer on the fabric.
pub(crate) async fn reported(
    ctx: &mut Ctx<'_>,
    executor: &dyn Executor,
    held: &Held<'_>,
    node: i64,
    received_at: i64,
    clusters: &[Reported],
) -> Result<Option<Heard>, StoreError> {
    let fabric = SqlValue::Text(held.fabric_id.clone());
    in_transaction(ctx, &held.store, async |ctx, transaction| {
        let Some(device) = lock(transaction, &fabric, node).await? else {
            return Ok(None);
        };
        let at = crate::outbox::micros(received_at);
        let mut events = Vec::new();
        let returned = device.reachable != Some(true);
        if returned {
            transaction
                .execute(
                    REACHABLE,
                    &[
                        fabric.clone(),
                        SqlValue::Int8(node),
                        SqlValue::Bool(true),
                        at.clone(),
                    ],
                )
                .await?;
        }
        if device.reachable == Some(false) {
            events.extend(reachability_event(executor, held, &device.device, true));
        }
        let kept = if clusters.is_empty() {
            Vec::new()
        } else {
            transaction
                .query(STATE, &[fabric.clone(), SqlValue::Int8(node)])
                .await?
        };
        for report in clusters {
            if report.cluster == positions::POSITIONS {
                let before = kept_state(&kept, report);
                let Some(people) = people(report) else {
                    continue;
                };
                if before.get("people") == Some(&people) {
                    continue;
                }
                let state = json!({ "people": people });
                transaction
                    .execute(KEEP_STATE, &state_row(&fabric, node, report, &state, &at))
                    .await?;
                events.extend(positions_event(
                    executor,
                    held,
                    (&device.device, report.endpoint),
                    &people,
                    received_at,
                ));
                continue;
            }
            let (Some(key), Some(cluster)) = (
                held.plan.events.report(report.cluster),
                model::model::CLUSTERS
                    .iter()
                    .find(|known| known.id == report.cluster),
            ) else {
                continue;
            };
            // A device reports what it was asked for, on endpoints its
            // record has. Another endpoint is kept once the record has it.
            if !endpoints_with(&device.record, report.cluster).contains(&report.endpoint) {
                continue;
            }
            let before = kept_state(&kept, report);
            let Merged {
                state,
                changed,
                refused,
            } = merged(cluster, before, &report.attributes);
            if !refused.is_empty() {
                let mut fields = Map::new();
                fields.insert("node_id".into(), json!(node));
                fields.insert("endpoint".into(), json!(report.endpoint));
                fields.insert("cluster".into(), json!(cluster.snake));
                fields.insert("attributes".into(), json!(refused));
                ctx.host().log("matter.attributes_refused", fields);
            }
            if changed.is_empty() {
                continue;
            }
            transaction
                .execute(
                    KEEP_STATE,
                    &state_row(&fabric, node, report, &Json::Object(state.clone()), &at),
                )
                .await?;
            let event = changed_event(
                executor,
                key,
                cluster,
                &Changed {
                    device: &device.device,
                    endpoint: report.endpoint,
                    state: &state,
                    changed: &changed,
                    received_at,
                },
            );
            let mut event = match event {
                Ok(Some(event)) => event,
                Ok(None) => continue,
                Err(why) => {
                    let mut fields = Map::new();
                    fields.insert("node_id".into(), json!(node));
                    fields.insert("cluster".into(), json!(cluster.snake));
                    fields.insert("message".into(), json!(why));
                    ctx.host().log("matter.report_dropped", fields);
                    continue;
                }
            };
            if let Some(version) = report.version {
                let id = event_id(&device.device, report.endpoint, report.cluster, version);
                let written = transaction.query(WRITTEN, &[SqlValue::Uuid(id)]).await?;
                event.id = written.is_empty().then_some(id);
            }
            events.push(event);
        }
        seal(ctx, &held.store, transaction, events).await?;
        Ok(Some(Heard {
            record: device.record,
            returned,
        }))
    })
    .await
}

/// Marks device `node` as not answering, with its event: `false` when it
/// was so already.
pub(crate) async fn unreachable(
    ctx: &mut Ctx<'_>,
    executor: &dyn Executor,
    held: &Held<'_>,
    node: i64,
) -> Result<bool, StoreError> {
    let fabric = SqlValue::Text(held.fabric_id.clone());
    in_transaction(ctx, &held.store, async |ctx, transaction| {
        let Some(device) = lock(transaction, &fabric, node)
            .await?
            .filter(|device| device.reachable != Some(false))
        else {
            return Ok(false);
        };
        transaction
            .execute(
                REACHABLE,
                &[
                    fabric.clone(),
                    SqlValue::Int8(node),
                    SqlValue::Bool(false),
                    crate::outbox::micros(ctx.now()),
                ],
            )
            .await?;
        let event = reachability_event(executor, held, &device.device, false);
        seal(ctx, &held.store, transaction, event.into_iter().collect()).await?;
        Ok(true)
    })
    .await
}

/// Deletes device `node`, which no longer holds the fabric, with its
/// event: `false` when it wasn't there, or is being removed.
pub(crate) async fn left(
    ctx: &mut Ctx<'_>,
    executor: &dyn Executor,
    held: &Held<'_>,
    node: i64,
) -> Result<bool, StoreError> {
    let device = [SqlValue::Text(held.fabric_id.clone()), SqlValue::Int8(node)];
    in_transaction(ctx, &held.store, async |ctx, transaction| {
        let rows = transaction.query(LEFT, &device).await?;
        let Some(SqlValue::Uuid(id)) = rows.first().and_then(|row| row.first()) else {
            return Ok(false);
        };
        transaction
            .execute(crate::devices::DROP_STATE, &device)
            .await?;
        let event = removed_event(executor, id, "left");
        seal(ctx, &held.store, transaction, event.into_iter().collect()).await?;
        Ok(true)
    })
    .await
}

/// Whether the device says it is something other than `record` keeps: its
/// names, its software, or an endpoint's device types or clusters, in any
/// order.
pub(crate) fn differs(record: &Json, said: &Description) -> bool {
    let set = |value: &Json| -> BTreeSet<String> {
        value
            .as_array()
            .into_iter()
            .flatten()
            .map(Json::to_string)
            .collect()
    };
    let endpoints = |record: &Json| -> BTreeSet<(Option<u16>, BTreeSet<String>, BTreeSet<String>)> {
        record["endpoints"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|endpoint| {
                (
                    number(endpoint),
                    set(&endpoint["device_types"]),
                    set(&endpoint["clusters"]),
                )
            })
            .collect()
    };
    let now = redescribed(record, said);
    SAYS.iter().any(|name| now.get(*name) != record.get(*name))
        || endpoints(&now) != endpoints(record)
}

/// What a record keeps that the device says of itself, but its endpoints.
const SAYS: [&str; 5] = [
    "vendor_name",
    "product_name",
    "serial_number",
    "unique_id",
    "software_version",
];

/// `record` as what the device says of itself now makes it: its id, its
/// label, what its certificates proved, its network and when it paired
/// stay as they were.
pub(crate) fn redescribed(record: &Json, said: &Description) -> Json {
    let mut now = record.clone();
    let id = record["id"].as_str().unwrap_or_default();
    if let Some(fields) = now.as_object_mut() {
        fields.extend(crate::devices::described(id, said));
    }
    now
}

/// Keeps what device `node` says it is, read afresh, as its record, with
/// `Matter.DeviceChanged`: the record as it now is, or `None` when nothing
/// in it changed.
pub(crate) async fn described(
    ctx: &mut Ctx<'_>,
    executor: &dyn Executor,
    held: &Held<'_>,
    node: i64,
    said: &Description,
) -> Result<Option<Json>, StoreError> {
    let fabric = SqlValue::Text(held.fabric_id.clone());
    in_transaction(ctx, &held.store, async |ctx, transaction| {
        let Some(device) = lock(transaction, &fabric, node).await? else {
            return Ok(None);
        };
        let record = redescribed(&device.record, said);
        if record == device.record {
            return Ok(None);
        }
        transaction
            .execute(
                RECORD,
                &[
                    fabric.clone(),
                    SqlValue::Int8(node),
                    SqlValue::Json(record.to_string()),
                    crate::outbox::micros(ctx.now()),
                ],
            )
            .await?;
        let event = emitted(
            executor,
            held.plan.events.changed.as_ref(),
            &json!({ "device": record }),
        );
        seal(ctx, &held.store, transaction, event.into_iter().collect()).await?;
        Ok(Some(record))
    })
    .await
}

/// Reports what simulated device `node` now is, as a device on the network
/// would: every cluster `receiving:` lists that its record has, or only
/// `only`'s endpoint and cluster. `jadpo dev`'s alone.
pub(crate) async fn simulated(
    ctx: &mut Ctx<'_>,
    executor: &dyn Executor,
    held: &Held<'_>,
    (node, record): (i64, &Json),
    only: Option<(u16, u32)>,
) -> Result<(), StoreError> {
    let clusters: Vec<Reported> = held
        .plan
        .events
        .reports
        .iter()
        .flat_map(|(cluster, _)| {
            endpoints_with(record, *cluster)
                .into_iter()
                .map(|endpoint| (endpoint, *cluster))
        })
        .filter(|at| only.is_none_or(|only| only == *at))
        .map(|(endpoint, cluster)| Reported {
            endpoint,
            cluster,
            version: None,
            attributes: super::simulated::attributes(&held.fabric_id, node, endpoint, cluster),
        })
        .collect();
    if clusters.is_empty() {
        return Ok(());
    }
    let now = ctx.now();
    reported(ctx, executor, held, node, now, &clusters)
        .await
        .map(|_| ())
}

/// What is kept of the cluster `report` is of, on its endpoint.
fn kept_state(kept: &[Vec<SqlValue>], report: &Reported) -> Map<String, Json> {
    kept.iter()
        .find(|row| {
            int(row.first()) == Some(i64::from(report.endpoint))
                && int(row.get(1)) == Some(i64::from(report.cluster))
        })
        .and_then(|row| json_text(row.get(2)))
        .and_then(|state| serde_json::from_str(&state).ok())
        .unwrap_or_default()
}

/// [`KEEP_STATE`]'s values: `state`, as `report` left it.
fn state_row(
    fabric: &SqlValue,
    node: i64,
    report: &Reported,
    state: &Json,
    at: &SqlValue,
) -> [SqlValue; 7] {
    [
        fabric.clone(),
        SqlValue::Int8(node),
        SqlValue::Int4(i32::from(report.endpoint)),
        SqlValue::Int8(i64::from(report.cluster)),
        SqlValue::Json(state.to_string()),
        report
            .version
            .map_or(SqlValue::Null(SqlType::Int8), |version| {
                SqlValue::Int8(i64::from(version))
            }),
        at.clone(),
    ]
}

/// The people a report of positions lists, each as the event's
/// `Matter.Position` is written.
fn people(report: &Reported) -> Option<Json> {
    let (_, Element::List(listed)) = report
        .attributes
        .iter()
        .find(|(id, _)| *id == positions::PEOPLE)?
    else {
        return None;
    };
    listed
        .iter()
        .map(|person| {
            let person = as_json(person);
            let field = |id: u8| person.get(id.to_string())?.as_i64();
            Some(json!({
                "number": field(positions::NUMBER)?,
                "across": metres(field(positions::ACROSS)?),
                "away": metres(field(positions::AWAY)?),
            }))
        })
        .collect::<Option<Vec<Json>>>()
        .map(Json::Array)
}

/// A number of centimetres as a `Length` is written: exact, in metres.
fn metres(centimetres: i64) -> Json {
    let sign = if centimetres < 0 { "-" } else { "" };
    let size = centimetres.unsigned_abs();
    let text = format!("{sign}{}.{:02}", size / 100, size % 100);
    let value = text.trim_end_matches('0').trim_end_matches('.');
    json!({ "value": value, "unit": "metre" })
}

fn positions_event(
    executor: &dyn Executor,
    held: &Held<'_>,
    (device, endpoint): (&[u8; 16], u16),
    people: &Json,
    received_at: i64,
) -> Option<Emitted> {
    emitted(
        executor,
        held.plan.events.positions.as_ref(),
        &json!({
            "endpoint": { "device_id": crate::uuid_text(device), "number": endpoint },
            "people": people,
            "received_at": jadpo_std::format_instant(received_at),
        }),
    )
}

fn reachability_event(
    executor: &dyn Executor,
    held: &Held<'_>,
    device: &[u8; 16],
    reachable: bool,
) -> Option<Emitted> {
    emitted(
        executor,
        held.plan.events.reachability.as_ref(),
        &json!({ "device_id": crate::uuid_text(device), "reachable": reachable }),
    )
}

/// The state before a report with what it gave over it.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Merged {
    pub(crate) state: Map<String, Json>,
    /// Which of the cluster's attributes that changed, by their places in
    /// it.
    pub(crate) changed: Vec<usize>,
    /// The attributes whose value the specification doesn't allow, left as
    /// they were.
    pub(crate) refused: Vec<&'static str>,
}

/// The state `before` with what a report gave over it.
pub(crate) fn merged(
    cluster: &'static model::Cluster,
    before: Map<String, Json>,
    reported: &[(u32, Element)],
) -> Merged {
    let mut merged = Merged {
        state: before,
        ..Merged::default()
    };
    for (at, attribute) in cluster.attributes.iter().enumerate() {
        let Some((_, element)) = reported.iter().find(|(id, _)| *id == attribute.id) else {
            continue;
        };
        if commands::read(element, attribute, cluster).is_none() {
            merged.refused.push(attribute.name);
            continue;
        }
        let now = as_json(&commands::known(element, &attribute.value, cluster));
        if merged.state.get(attribute.name) != Some(&now) {
            merged.state.insert(attribute.name.to_string(), now);
            merged.changed.push(at);
        }
    }
    merged
}

/// What a report changed, for its event.
struct Changed<'a> {
    device: &'a [u8; 16],
    endpoint: u16,
    state: &'a Map<String, Json>,
    /// The places of the attributes that changed among the cluster's.
    changed: &'a [usize],
    received_at: i64,
}

/// `Matter.<Cluster>.Changed`, for the subscribers that hear it; `None`
/// when none does, `Err` why it can't be an event.
fn changed_event(
    executor: &dyn Executor,
    key: &str,
    cluster: &model::Cluster,
    report: &Changed<'_>,
) -> Result<Option<Emitted>, String> {
    let Some(events) = executor.plan().events() else {
        return Ok(None);
    };
    let number = events.numbers.iter().find(|known| known.key == *key);
    let (Some(_), Some(number)) = (events.plan.subscribers_of(key).next(), number) else {
        return Ok(None);
    };
    let number = number.number;
    let attributes: Vec<(u32, Element)> = cluster
        .attributes
        .iter()
        .filter_map(|attribute| {
            let kept = report.state.get(attribute.name)?;
            Some((attribute.id, from_json(kept)?))
        })
        .collect();
    let state = commands::state(cluster, &attributes)
        .ok_or_else(|| "a state that doesn't read".to_string())?;
    let changed = report
        .changed
        .iter()
        .filter_map(|at| {
            let attribute = cluster.attributes.get(*at)?;
            Some(Value::variant(
                "Attribute",
                u32::try_from(*at).ok()?,
                attribute.name,
                Vec::new(),
            ))
        })
        .collect();
    let made = Value::record(
        key,
        vec![
            (
                Rc::from("endpoint"),
                Value::record(
                    "Endpoint",
                    vec![
                        (
                            Rc::from("device_id"),
                            Value::uuid(&crate::uuid_text(report.device)),
                        ),
                        (Rc::from("number"), Value::Int(i64::from(report.endpoint))),
                    ],
                ),
            ),
            (Rc::from("state"), state),
            (Rc::from("changed"), Value::set(changed)),
            (Rc::from("received_at"), Value::Instant(report.received_at)),
        ],
    );
    let SqlValue::Json(payload) = events.json.write(number, &made)? else {
        return Err("a report that made no event".to_string());
    };
    if payload.len() > crate::outbox::MAX_EVENT_BYTES {
        return Err("a report past 64 KB".to_string());
    }
    let value = events.json.read(number, &payload)?;
    Ok(Some(Emitted {
        id: None,
        key: key.to_string(),
        payload,
        value,
    }))
}

/// The payload of the event a report changing `changed` of `cluster` makes
/// of `state`, for [`super::fuzzing`].
pub(crate) fn event(
    executor: &dyn Executor,
    cluster: &'static model::Cluster,
    state: &Map<String, Json>,
    changed: &[usize],
) -> Result<Option<String>, String> {
    let Some(key) = crate::devices::plan(executor).and_then(|plan| plan.events.report(cluster.id))
    else {
        return Ok(None);
    };
    let report = Changed {
        device: &[1; 16],
        endpoint: 1,
        state,
        changed,
        received_at: 1_798_340_400_000,
    };
    changed_event(executor, key, cluster, &report).map(|event| event.map(|event| event.payload))
}

/// The outbox id of the event for version `version` of a cluster: the
/// first 16 bytes of the SHA-256 of what names it, as a version 8 UUID.
fn event_id(device: &[u8; 16], endpoint: u16, cluster: u32, version: u32) -> [u8; 16] {
    let mut named = b"jadpo matter report".to_vec();
    named.extend_from_slice(device);
    named.extend_from_slice(&endpoint.to_be_bytes());
    named.extend_from_slice(&cluster.to_be_bytes());
    named.extend_from_slice(&version.to_be_bytes());
    let mut id = [0u8; 16];
    for (to, from) in id.iter_mut().zip(jadpo_value::hash::sha256(&named)) {
        *to = from;
    }
    id[6] = (id[6] & 0x0F) | 0x80;
    id[8] = (id[8] & 0x3F) | 0x80;
    id
}

/// An attribute's value as the state is kept: what [`from_json`] reads
/// back.
pub(crate) fn as_json(element: &Element) -> Json {
    match element {
        Element::Null => Json::Null,
        Element::Bool(flag) => json!(flag),
        Element::Signed(number) => json!(number),
        Element::Unsigned(number) => json!(number),
        Element::Float(number) => json!(number),
        Element::Text(text) => json!(text),
        Element::Bytes(bytes) => {
            let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
            json!({ "hex": hex })
        }
        Element::Struct(fields) => Json::Object(
            fields
                .iter()
                .map(|(tag, value)| (tag.to_string(), as_json(value)))
                .collect(),
        ),
        Element::List(items) => Json::Array(items.iter().map(as_json).collect()),
    }
}

/// The value [`as_json`] kept; a whole number that isn't negative is
/// unsigned, whichever it came as, which reads the same.
pub(crate) fn from_json(kept: &Json) -> Option<Element> {
    Some(match kept {
        Json::Null => Element::Null,
        Json::Bool(flag) => Element::Bool(*flag),
        Json::Number(number) => match (number.as_u64(), number.as_i64()) {
            (Some(number), _) => Element::Unsigned(number),
            (None, Some(number)) => Element::Signed(number),
            (None, None) => Element::Float(number.as_f64()?),
        },
        Json::String(text) => Element::Text(text.clone()),
        Json::Array(items) => {
            Element::List(items.iter().map(from_json).collect::<Option<Vec<_>>>()?)
        }
        Json::Object(fields) => match fields.get("hex") {
            Some(Json::String(hex)) => Element::Bytes(
                hex.as_bytes()
                    .chunks(2)
                    .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
                    .collect::<Option<Vec<_>>>()?,
            ),
            _ => Element::Struct(
                fields
                    .iter()
                    .map(|(tag, value)| Some((tag.parse().ok()?, from_json(value)?)))
                    .collect::<Option<Vec<_>>>()?,
            ),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fabric::ReportEndpoint;

    fn cluster(snake: &str) -> &'static model::Cluster {
        model::model::CLUSTERS
            .iter()
            .find(|cluster| cluster.snake == snake)
            .expect("a cluster Jadpo knows")
    }

    fn id(cluster: &model::Cluster, attribute: &str) -> u32 {
        cluster.attribute(attribute).expect("an attribute").id
    }

    fn names(cluster: &model::Cluster, places: &[usize]) -> Vec<&'static str> {
        places
            .iter()
            .map(|at| cluster.attributes[*at].name)
            .collect()
    }

    #[test]
    fn a_report_changes_only_what_differs_from_the_state_kept() {
        let thermostat = cluster("thermostat");
        let temperature = id(thermostat, "local_temperature");
        let setpoint = id(thermostat, "occupied_heating_setpoint");
        let first = [
            (temperature, Element::Signed(1800)),
            (setpoint, Element::Signed(2000)),
        ];
        // Nothing kept: all of it is a change.
        let Merged { state, changed, .. } = merged(thermostat, Map::new(), &first);
        assert_eq!(
            names(thermostat, &changed),
            ["local_temperature", "occupied_heating_setpoint"]
        );
        // The same again, as a renewed subscription sends it, whichever
        // signedness a number comes as: none.
        let again = [
            (temperature, Element::Unsigned(1800)),
            (setpoint, Element::Signed(2000)),
        ];
        let Merged { state, changed, .. } = merged(thermostat, state, &again);
        assert!(changed.is_empty());
        // One attribute, the rest kept.
        let Merged { state, changed, .. } =
            merged(thermostat, state, &[(temperature, Element::Signed(-50))]);
        assert_eq!(names(thermostat, &changed), ["local_temperature"]);
        assert_eq!(state["local_temperature"], -50);
        assert_eq!(state["occupied_heating_setpoint"], 2000);
        // To null is a change.
        let Merged { changed, .. } = merged(thermostat, state, &[(temperature, Element::Null)]);
        assert_eq!(names(thermostat, &changed), ["local_temperature"]);
    }

    #[test]
    fn an_attribute_jadpo_cant_read_is_left_out() {
        let on_off = cluster("on_off");
        let Merged {
            state,
            changed,
            refused,
        } = merged(
            on_off,
            Map::new(),
            &[
                (id(on_off, "on_off"), Element::Text("on".into())),
                (0xFFFD, Element::Unsigned(6)),
            ],
        );
        assert!(state.is_empty());
        assert!(changed.is_empty());
        assert_eq!(refused, ["on_off"]);
    }

    /// Whatever a device sends, what is kept reads as the app's own types
    /// take it, and a store keeps it.
    #[test]
    fn a_value_the_specification_doesnt_allow_is_never_kept() {
        let power = cluster("power_source");
        let level = cluster("level_control");
        let thermostat = cluster("thermostat");
        let on_off = cluster("on_off");
        let entry = |fields: Vec<(u8, Element)>| Element::List(vec![Element::Struct(fields)]);
        for (cluster, attribute, element) in [
            (power, "description", Element::Text("Battery\0".to_string())),
            (power, "description", Element::Text("B".repeat(61))),
            (level, "current_level", Element::Unsigned(255)),
            (level, "current_level", Element::Signed(-1)),
            (level, "options", Element::Null),
            (thermostat, "local_temperature", Element::Signed(-27_316)),
            (thermostat, "local_temperature", Element::Signed(i64::MAX)),
            (on_off, "on_off", Element::Null),
            (
                thermostat,
                "presets",
                entry(vec![(0, Element::Bytes(vec![1; 17]))]),
            ),
        ] {
            let Merged {
                state,
                changed,
                refused,
            } = merged(cluster, Map::new(), &[(id(cluster, attribute), element)]);
            assert!(state.is_empty(), "{attribute}: {state:?}");
            assert!(changed.is_empty());
            assert_eq!(refused, [attribute]);
        }
        for (cluster, attribute, element) in [
            (power, "description", Element::Text("ä".repeat(60))),
            (level, "current_level", Element::Unsigned(254)),
            (level, "current_level", Element::Null),
            (thermostat, "local_temperature", Element::Signed(-27_315)),
        ] {
            let Merged { changed, .. } =
                merged(cluster, Map::new(), &[(id(cluster, attribute), element)]);
            assert_eq!(names(cluster, &changed), [attribute]);
        }
    }

    /// A struct's field the specification doesn't name isn't kept, and one
    /// sent twice is kept as it was read: the first.
    #[test]
    fn a_struct_is_kept_as_it_was_read() {
        let thermostat = cluster("thermostat");
        let presets = id(thermostat, "presets");
        let sent = Element::List(vec![Element::Struct(vec![
            (0, Element::Bytes(vec![1])),
            (0, Element::Bytes(vec![2; 40])),
            (1, Element::Unsigned(1)),
            (2, Element::Null),
            (5, Element::Null),
            (9, Element::Text("\0".to_string())),
        ])]);
        let Merged { state, .. } = merged(thermostat, Map::new(), &[(presets, sent)]);
        assert_eq!(
            state["presets"],
            json!([{ "0": { "hex": "01" }, "1": 1, "2": null, "5": null }])
        );
    }

    #[test]
    fn a_kept_value_reads_back_as_it_came() {
        for element in [
            Element::Null,
            Element::Bool(true),
            Element::Signed(-40),
            Element::Unsigned(u64::MAX),
            Element::Text("Heizkörper".into()),
            Element::Bytes(vec![0, 255, 16]),
            Element::Bytes(Vec::new()),
            Element::List(vec![
                Element::Struct(vec![
                    (0, Element::Bytes(b"home".to_vec())),
                    (3, Element::Signed(-1)),
                    (4, Element::List(Vec::new())),
                ]),
                Element::Struct(Vec::new()),
            ]),
        ] {
            let kept: Json = serde_json::from_str(&as_json(&element).to_string()).expect("JSON");
            assert_eq!(from_json(&kept), Some(element));
        }
    }

    #[test]
    fn an_events_id_is_its_versions_alone() {
        let device = [7; 16];
        let id = event_id(&device, 1, 6, 40);
        assert_eq!(id, event_id(&device, 1, 6, 40));
        for other in [
            event_id(&device, 1, 6, 41),
            event_id(&device, 2, 6, 40),
            event_id(&device, 1, 8, 40),
            event_id(&[8; 16], 1, 6, 40),
        ] {
            assert_ne!(id, other);
        }
        assert_eq!(id[6] >> 4, 8, "a version 8 UUID");
    }

    #[test]
    fn a_device_differs_by_its_software_and_endpoints_not_their_order() {
        let said = Description {
            vendor_name: Some("Example".into()),
            product_name: Some("Plug".into()),
            serial_number: None,
            unique_id: None,
            software_version: Some("1.0".into()),
            endpoints: vec![ReportEndpoint {
                number: 1,
                device_types: vec![0x010A, 0x0510],
                clusters: vec![0x001D, 0x0006, 0x0090],
                features: Vec::new(),
            }],
        };
        let report = crate::fabric::Report {
            vendor_id: 0xFFF1,
            product_id: 0x8000,
            network: "wifi",
            attestation: "test",
            attested_by: None,
            unread: Vec::new(),
            description: Description {
                endpoints: vec![ReportEndpoint {
                    features: vec![(0x0090, 0b10)],
                    ..said.endpoints[0].clone()
                }],
                ..said.clone()
            },
        };
        let record = crate::devices::record_json(&[7; 16], 3, Some("Heater"), &report, 0);
        // Feature maps aren't subscribed to, so they never differ.
        assert!(!differs(&record, &said));
        let mut other_order = said.clone();
        other_order.endpoints[0].clusters.reverse();
        assert!(!differs(&record, &other_order));

        let mut updated = said.clone();
        updated.software_version = Some("1.1".into());
        assert!(differs(&record, &updated));
        let mut grown = said.clone();
        grown.endpoints[0].clusters.push(0x0091);
        assert!(differs(&record, &grown));
        // What the device doesn't say of itself stays.
        let now = redescribed(&record, &grown);
        for kept in [
            "id",
            "node_id",
            "label",
            "vendor_id",
            "network",
            "paired_at",
        ] {
            assert_eq!(now[kept], record[kept], "{kept}");
        }
    }

    #[test]
    fn a_device_is_watched_for_the_clusters_it_has() {
        let record = json!({ "endpoints": [
            { "endpoint": { "number": 1 }, "clusters": ["on_off", { "tag": "other", "value": 29 }] },
            { "endpoint": { "number": 2 }, "clusters": ["on_off", "level_control"] },
        ]});
        assert_eq!(endpoints_with(&record, 0x0006), [1, 2]);
        assert_eq!(endpoints_with(&record, 0x0008), [2]);
        assert!(endpoints_with(&record, 0x0201).is_empty());
    }

    #[test]
    fn a_report_of_positions_lists_people_as_the_event_writes_them() {
        let person = |number: u64, across: i64, away: i64| {
            Element::Struct(vec![
                (positions::NUMBER, Element::Unsigned(number)),
                (positions::ACROSS, Element::Signed(across)),
                (positions::AWAY, Element::Signed(away)),
            ])
        };
        let report = |value: Element| Reported {
            endpoint: 1,
            cluster: positions::POSITIONS,
            version: None,
            attributes: vec![(positions::PEOPLE, value)],
        };
        let metres = |value: &str| json!({ "value": value, "unit": "metre" });
        assert_eq!(
            people(&report(Element::List(vec![
                person(0, 141, 100),
                person(4, -231, 7),
                person(5, 0, -50),
            ]))),
            Some(json!([
                { "number": 0, "across": metres("1.41"), "away": metres("1") },
                { "number": 4, "across": metres("-2.31"), "away": metres("0.07") },
                { "number": 5, "across": metres("0"), "away": metres("-0.5") },
            ]))
        );
        assert_eq!(people(&report(Element::List(Vec::new()))), Some(json!([])));
        // One whose place is missing says nothing of anyone.
        let part = Element::Struct(vec![(positions::NUMBER, Element::Unsigned(1))]);
        assert_eq!(people(&report(Element::List(vec![part]))), None);
        assert_eq!(people(&report(Element::Null)), None);
    }

    #[test]
    fn a_device_is_asked_for_positions_by_the_clusters_jadpo_has_no_types_for() {
        let record = json!({ "endpoints": [
            { "endpoint": { "number": 0 }, "clusters": [{ "tag": "other", "value": 29 }] },
            { "endpoint": { "number": 1 }, "clusters": ["occupancy_sensing", { "tag": "other", "value": 0x115F_FC0C_u32 }] },
        ]});
        assert_eq!(unknown_clusters(&record), [(0, 29), (1, 0x115F_FC0C)]);
        assert!(unknown_clusters(&json!({})).is_empty());
    }
}
