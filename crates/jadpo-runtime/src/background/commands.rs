//! A Matter cluster's commands, writes and reads (area 11, "Commands,
//! reads and writes"; area 9, "Commands to a Matter device"; chunk MT5).
//!
//! A call finds its device by the endpoint's `device_id` among the
//! fabric's paired devices (`device_gone` when it isn't there), checks the
//! device's record has the cluster on that endpoint (`unsupported`,
//! nothing sent), checks the caller may update the record the endpoint
//! was read from, takes its place under the device's `rate_limit:`
//! (`rate_limited`, nothing sent), writes its entry in the command log as
//! `sending`, sends it over the device's session through the controller
//! (or, on a test's simulated fabric, through the connection's fake) and
//! writes how it ended. A command whose answer is lost is `unreachable`
//! when Jadpo's definitions mark it safe to repeat, so whatever retries an
//! unavailable call sends it again, and `outcome_unknown` otherwise.
//! Reads are never logged.
//!
//! The values sent and read are Jadpo's own, turned into Matter's by the
//! cluster's definitions ([`encode`], [`decode`]): a setpoint is a
//! `Temperature`, a level a whole number, a mode an enum.

use std::collections::HashMap;

use jadpo_std::RuleKey;
use jadpo_std::matter::{self, Answered, Ask, CallKind, Element, MatterCall, data as model};
use jadpo_value::{Decimal, Quantity, Value};
use serde_json::Value as Json;

use crate::devices::{Held, held, int, json_text, uuid};
use crate::{Ctx, Executor, Failure, SqlType, SqlValue, StoreError};

/// The command log's entry, written before the command goes out.
pub(crate) const LOG_SENDING: &str = "INSERT INTO \"jadpo_matter_log\" (\"id\", \"fabric_id\", \"device_id\", \"node_id\", \"endpoint\", \"cluster\", \"command\", \"fields\", \"principal\", \"trace\", \"action\", \"request_id\", \"outcome\", \"sent_at\", \"answered_at\") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)";

/// How it ended, once it did.
pub(crate) const LOG_OUTCOME: &str =
    "UPDATE \"jadpo_matter_log\" SET \"outcome\" = $2, \"answered_at\" = $3 WHERE \"id\" = $1";

/// The device a call names, by its id: its node id and record.
pub(crate) const DEVICE: &str = "SELECT \"node_id\", \"record\", \"certificate\" IS NULL FROM \"jadpo_matter_devices\" WHERE \"fabric_id\" = $1 AND \"device_id\" = $2 AND \"state\" = 'paired'";

/// How a cluster call ended, for [`crate::calls::matter_call`].
#[derive(Debug)]
pub(crate) enum Ended {
    Value(Value),
    /// A condition its `attempt` maps, or a fault when it maps none.
    Broke(RuleKey),
    /// What the runtime raises in its place: `not_permitted`,
    /// `rate_limited`, `outcome_unknown`.
    Failed(Box<Failure>),
    Store(StoreError),
    Defect(String),
    /// Called while the action's transaction was open.
    InTransaction,
}

/// `home.<cluster>.<call>(endpoint, ...)` from an action.
pub(crate) async fn call(ctx: &mut Ctx<'_>, site: &MatterCall, args: &[Value]) -> Ended {
    let call = &site.call;
    let Some(executor) = ctx.executor() else {
        return Ended::Defect("a Matter call with no program".into());
    };
    let Some(cluster) = call.model() else {
        return Ended::Defect(format!(
            "a call to `{}`, a cluster Jadpo doesn't know",
            call.cluster
        ));
    };
    if call.changes() && ctx.running_read_only() {
        return Ended::Defect(crate::boundary::READ_ONLY_CHANGE.into());
    }
    // An outside call holds no transaction (area 6, chunk 7.4).
    if ctx.close_snapshot().await.is_err() {
        return Ended::Store(StoreError::Unavailable);
    }
    if ctx.transaction_open() {
        return Ended::InTransaction;
    }
    let Some((device, number)) = args.first().and_then(endpoint) else {
        return Ended::Defect("a Matter call whose endpoint doesn't read".into());
    };
    let host = ctx.host();
    let Some(held) = held(executor, host, &site.connection) else {
        // No fabric held here, as `jadpo dev`'s stand-in: no device on it.
        return Ended::Broke(RuleKey::DeviceGone);
    };
    let Found {
        node,
        record,
        simulated,
    } = match find(ctx, &held, &device).await {
        Ok(Some(found)) => found,
        Ok(None) => return Ended::Broke(RuleKey::DeviceGone),
        Err(error) => return Ended::Store(error),
    };
    // Jadpo's record of the device first: a cluster the endpoint hasn't
    // is never sent.
    if !has_cluster(&record, number, cluster.snake) {
        return Ended::Broke(RuleKey::Unsupported);
    }
    // A command to a record's endpoint updates the record, for policy
    // (area 9): checked before it is sent.
    if call.changes()
        && let Some((store, gated)) = &site.gate
        && let Some(Value::Record(subject)) = args.last()
    {
        let Some(id) = subject.get("id").and_then(uuid) else {
            return Ended::Defect("a command's record with no id".into());
        };
        match permitted(ctx, store, gated, id).await {
            Ok(true) => {}
            Ok(false) => return Ended::Failed(Box::new(crate::not_permitted())),
            Err(error) => return Ended::Store(error),
        }
    }
    let given = given(call, args);
    let ask = match asked(call, cluster, number, &given) {
        Ok(ask) => ask,
        // A value between two of the device's steps is never sent, so the
        // device never rounds it: refused as the device would refuse it.
        Err(Unsendable::Value) => return Ended::Broke(RuleKey::Refused),
        Err(Unsendable::Defect(what)) => return Ended::Defect(what),
    };
    let now = ctx.now();
    let entry = if call.changes() {
        let entry = Entry::of(ctx, executor, &held, &device, node, number, call, &given);
        // Past the device's rate limit: kept, and never sent.
        if !admitted(&held, &device, now) {
            let kept = entry
                .keep(ctx, &held.store, matter::OUTCOME_RATE_LIMITED, now)
                .await;
            if let Err(error) = kept {
                return Ended::Store(error);
            }
            recorded(ctx, executor, &held, &entry, matter::OUTCOME_RATE_LIMITED).await;
            return Ended::Failed(Box::new(rate_limited()));
        }
        if let Err(error) = entry
            .keep(ctx, &held.store, matter::OUTCOME_SENDING, now)
            .await
        {
            return Ended::Store(error);
        }
        Some(entry)
    } else {
        None
    };
    let Some(endpoint) = args.first() else {
        return Ended::Defect("a cluster call with no endpoint".into());
    };
    let answered = send(ctx, site, &held, (node, simulated), ask, &given, endpoint).await;
    // What a simulated device changed it reports, as one on the network
    // would (chunk MT6). A report that couldn't be kept is made again with
    // its next change.
    if simulated && call.changes() && matches!(answered, Sent::Answered(Answered::Done)) {
        let only = Some((number, cluster.id));
        let _ = super::reports::simulated(ctx, executor, &held, (node, &record), only).await;
    }
    // A lost answer: a command safe to repeat surely changed nothing it
    // wouldn't change again, so it is `unreachable` and sent again as any
    // call that is (a delivery's retry); another may have acted, and is
    // `outcome_unknown` (area 11, "Commands that are safe to send again").
    let answered = match answered {
        Sent::Answered(Answered::Lost) if call.repeatable() => {
            Sent::Answered(Answered::Unreachable)
        }
        other => other,
    };
    let outcome = match &answered {
        Sent::Answered(Answered::Done | Answered::Attributes(_)) | Sent::Read(_) => {
            matter::OUTCOME_DONE.to_string()
        }
        Sent::Answered(Answered::Status(code)) => matter::status_variant(*code).1.to_string(),
        Sent::Answered(Answered::Unreachable) => matter::OUTCOME_UNREACHABLE.to_string(),
        Sent::Answered(Answered::Lost) => matter::OUTCOME_UNKNOWN.to_string(),
        Sent::Broke(RuleKey::DeviceGone) => "device_gone".to_string(),
        Sent::Broke(RuleKey::Unsupported) => "unsupported".to_string(),
        Sent::Broke(RuleKey::Refused) => "refused".to_string(),
        Sent::Broke(_) => matter::OUTCOME_UNREACHABLE.to_string(),
    };
    if let Some(entry) = &entry {
        let at = ctx.now();
        if let Err(error) = entry.ended(ctx, &held.store, &outcome, at).await {
            return Ended::Store(error);
        }
        recorded(ctx, executor, &held, entry, &outcome).await;
    }
    match answered {
        Sent::Read(value) => Ended::Value(value),
        Sent::Answered(Answered::Done) => Ended::Value(Value::Unit),
        Sent::Answered(Answered::Attributes(attributes)) => match state(cluster, &attributes) {
            Some(state) => Ended::Value(state),
            None => Ended::Defect(format!(
                "`{}`'s attributes as the device sent them don't read",
                call.operation()
            )),
        },
        Sent::Answered(Answered::Status(code)) if matter::UNSUPPORTED_STATUSES.contains(&code) => {
            Ended::Broke(RuleKey::Unsupported)
        }
        Sent::Answered(Answered::Status(_)) => Ended::Broke(RuleKey::Refused),
        Sent::Answered(Answered::Unreachable) => Ended::Broke(RuleKey::Unreachable),
        Sent::Answered(Answered::Lost) => Ended::Failed(Box::new(crate::outcome_unknown())),
        Sent::Broke(rule) => Ended::Broke(rule),
    }
}

/// The device id and endpoint number a `Matter.Endpoint` holds.
fn endpoint(value: &Value) -> Option<([u8; 16], u16)> {
    let Value::Record(record) = value else {
        return None;
    };
    let device = record.get("device_id").and_then(uuid)?;
    let number = match record.get("number")? {
        Value::Int(number) => u16::try_from(*number).ok()?,
        _ => return None,
    };
    Some((device, number))
}

/// A paired device, as a call finds it.
struct Found {
    node: i64,
    record: Json,
    /// Whether it is a simulated device, which holds no certificate.
    simulated: bool,
}

/// The device's node id and record, as JSON.
async fn find(
    ctx: &Ctx<'_>,
    held: &Held<'_>,
    device: &[u8; 16],
) -> Result<Option<Found>, StoreError> {
    let Some(database) = ctx.host().database(&held.store) else {
        return Err(StoreError::Unavailable);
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
        return Ok(None);
    };
    let simulated = matches!(row.get(2), Some(SqlValue::Bool(true)));
    Ok(serde_json::from_str(&record).ok().map(|record| Found {
        node,
        record,
        simulated,
    }))
}

/// Whether endpoint `number` of the device `record` describes has the
/// cluster called `snake`.
fn has_cluster(record: &Json, number: u16, snake: &str) -> bool {
    record["endpoints"].as_array().is_some_and(|endpoints| {
        endpoints.iter().any(|endpoint| {
            endpoint
                .get("endpoint")
                .and_then(|endpoint| endpoint.get("number"))
                .and_then(Json::as_u64)
                == Some(u64::from(number))
                && endpoint["clusters"]
                    .as_array()
                    .is_some_and(|clusters| clusters.iter().any(|cluster| cluster == snake))
        })
    })
}

/// Whether the caller may update the record `id`, as `gated` decides.
async fn permitted(
    ctx: &mut Ctx<'_>,
    store: &str,
    gated: &jadpo_std::policy::Gated,
    id: [u8; 16],
) -> Result<bool, StoreError> {
    let Some((sql, params)) =
        crate::http::identity::policed(ctx, "SELECT 1", Some(gated), vec![SqlValue::Uuid(id)])
    else {
        return Ok(false);
    };
    let Some(database) = ctx.host().database(store) else {
        return Err(StoreError::Unavailable);
    };
    let rows = database.query_once(&sql, &params).await?;
    Ok(!rows.is_empty())
}

/// The values a call gives after its endpoint, by name: a command's
/// fields, a write's `value`.
fn given(call: &matter::ClusterCall, args: &[Value]) -> Vec<(String, Value)> {
    match &call.kind {
        CallKind::Read => Vec::new(),
        CallKind::Write(_) => vec![(
            "value".to_string(),
            args.get(1).cloned().unwrap_or(Value::None),
        )],
        CallKind::Command(_) => call
            .given
            .iter()
            .zip(args.iter().skip(1))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
    }
}

/// Why a call can't be sent.
enum Unsendable {
    /// A value the device can't take as it is.
    Value,
    Defect(String),
}

/// What the call asks, in Matter's terms.
fn asked(
    call: &matter::ClusterCall,
    cluster: &'static model::Cluster,
    endpoint: u16,
    given: &[(String, Value)],
) -> Result<Ask, Unsendable> {
    match &call.kind {
        CallKind::Read => Ok(Ask::Read {
            endpoint,
            cluster: cluster.id,
        }),
        CallKind::Write(name) => {
            let attribute = cluster.attribute(name).ok_or_else(|| {
                Unsendable::Defect(format!("an attribute `{name}` Jadpo doesn't know"))
            })?;
            let value = given.first().map_or(&Value::None, |(_, value)| value);
            let value = encode(value, &attribute.value, attribute.nullable, cluster)
                .ok_or(Unsendable::Value)?;
            Ok(Ask::Write {
                endpoint,
                cluster: cluster.id,
                attribute: attribute.id,
                value,
            })
        }
        CallKind::Command(name) => {
            let command = cluster.command(name).ok_or_else(|| {
                Unsendable::Defect(format!("a command `{name}` Jadpo doesn't know"))
            })?;
            let mut fields = Vec::new();
            for field in command.fields {
                let tag = u8::try_from(field.id)
                    .map_err(|_| Unsendable::Defect("a field's tag past 255".into()))?;
                match given.iter().find(|(known, _)| known == field.name) {
                    Some((_, value)) => {
                        if matches!(value, Value::None) && field.optional && !field.nullable {
                            continue;
                        }
                        let element = encode(value, &field.value, field.nullable, cluster)
                            .ok_or(Unsendable::Value)?;
                        fields.push((tag, element));
                    }
                    // A field left out: null where the device takes null,
                    // absent where it may be, and a bitmap with no bits.
                    None if field.optional => {}
                    None if field.nullable => fields.push((tag, Element::Null)),
                    None if matches!(field.value, model::Value::Bits(_)) => {
                        fields.push((tag, Element::Unsigned(0)));
                    }
                    None => {
                        return Err(Unsendable::Defect(format!(
                            "`{}` sent without its `{}`",
                            call.operation(),
                            field.name
                        )));
                    }
                }
            }
            Ok(Ask::Invoke {
                endpoint,
                cluster: cluster.id,
                command: command.id,
                fields,
            })
        }
    }
}

/// How a send ended.
enum Sent {
    Answered(Answered),
    /// A test's fake answered a read with a state, as it is.
    Read(Value),
    /// A test's fake scripted a condition.
    Broke(RuleKey),
}

/// Sends `ask`: through the connection's fake on a test's simulated
/// fabric, to `jadpo dev`'s simulated device, or else the controller.
async fn send(
    ctx: &mut Ctx<'_>,
    site: &MatterCall,
    held: &Held<'_>,
    (node, simulated): (i64, bool),
    ask: Ask,
    given: &[(String, Value)],
    endpoint: &Value,
) -> Sent {
    if held.controller.simulated()
        && let Some(fake) = ctx.host().capability(&site.connection)
    {
        return faked(ctx, fake, site, &ask, given, endpoint).await;
    }
    if simulated {
        return Sent::Answered(super::simulated::answer(&held.fabric_id, node, &ask));
    }
    Sent::Answered(held.controller.ask(node, ask, held.plan.timeout_ms).await)
}

/// The call through a test's fake: what it scripts, or a command done
/// and a read the state a simulated device of the cluster starts with
/// (area 11, "Matter in development and tests").
async fn faked(
    ctx: &mut Ctx<'_>,
    fake: &dyn crate::capability::Capability,
    site: &MatterCall,
    ask: &Ask,
    given: &[(String, Value)],
    endpoint: &Value,
) -> Sent {
    use crate::capability::{Answer, Call};
    let call = &site.call;
    let Some(cluster) = call.model() else {
        return Sent::Answered(Answered::Unreachable);
    };
    let input = request_value(call, cluster, ask, given, endpoint.clone());
    let asked = Call {
        connection: site.connection.clone(),
        operation: call.operation(),
        input,
        repeat: if call.repeatable() {
            jadpo_std::subscriber::Repeat::Safe
        } else {
            jadpo_std::subscriber::Repeat::Unkeyed
        },
        request: None,
        step: None,
        key: None,
        attempt: 1,
        mail: None,
    };
    let _ = &ctx;
    let answer = fake.call(&asked).await;
    match answer {
        Answer::Value(value) if matches!(call.kind, CallKind::Read) => Sent::Read(value),
        Answer::Value(_) => Sent::Answered(Answered::Done),
        Answer::Failed(code) => match RuleKey::from_word(&code) {
            Some(
                rule @ (RuleKey::Unreachable
                | RuleKey::Unsupported
                | RuleKey::Refused
                | RuleKey::DeviceGone),
            ) => Sent::Broke(rule),
            _ => Sent::Answered(Answered::Unreachable),
        },
        Answer::Unknown | Answer::TimedOut => Sent::Answered(Answered::Lost),
        Answer::Unavailable | Answer::RetryAfter(_) | Answer::Misconfigured => {
            Sent::Answered(Answered::Unreachable)
        }
        _ if matches!(call.kind, CallKind::Read) => match default_state(cluster) {
            Some(state) => Sent::Read(state),
            None => Sent::Answered(Answered::Unreachable),
        },
        _ => Sent::Answered(Answered::Done),
    }
}

/// What a test's `.requests` lists of a call: its request type's value,
/// `Matter.OnOff.Toggle { endpoint }`, each field in the order the type
/// declares it, one left out `none`; a write's and a read's the endpoint
/// and what was written.
fn request_value(
    call: &matter::ClusterCall,
    cluster: &model::Cluster,
    _ask: &Ask,
    given: &[(String, Value)],
    endpoint: Value,
) -> Value {
    use std::rc::Rc;
    let mut fields: Vec<(Rc<str>, Value)> = vec![(Rc::from("endpoint"), endpoint)];
    let ty = match &call.kind {
        CallKind::Command(name) => {
            if let Some(command) = cluster.command(name) {
                for field in command.fields {
                    let value = given
                        .iter()
                        .find(|(known, _)| known == field.name)
                        .map(|(_, value)| value.clone())
                        .unwrap_or_else(|| {
                            if matches!(field.value, model::Value::Bits(_)) && !field.optional {
                                Value::Set(Rc::from(Vec::new()))
                            } else {
                                Value::None
                            }
                        });
                    fields.push((Rc::from(field.name), value));
                }
            }
            type_name(name)
        }
        CallKind::Write(_) | CallKind::Read => {
            fields.extend(
                given
                    .iter()
                    .map(|(name, value)| (Rc::from(name.as_str()), value.clone())),
            );
            type_name(STATE)
        }
    };
    Value::record(&ty, fields)
}

// --- the rate limit -----------------------------------------------------------

/// Whether the device takes another command at `now` under the
/// connection's `rate_limit:`, counted by its controller, or for the whole
/// process by fabric.
fn admitted(held: &Held<'_>, device: &[u8; 16], now: i64) -> bool {
    use std::sync::OnceLock;
    static WINDOWS: OnceLock<
        std::sync::Mutex<HashMap<String, std::sync::Arc<crate::fabric::Window>>>,
    > = OnceLock::new();
    let limit = held.plan.rate_limit;
    if let Some(window) = held.controller.window() {
        return window.take(device, now, limit);
    }
    let window = {
        let mut windows = match WINDOWS.get_or_init(Default::default).lock() {
            Ok(windows) => windows,
            Err(poisoned) => poisoned.into_inner(),
        };
        std::sync::Arc::clone(windows.entry(held.fabric_id.clone()).or_default())
    };
    window.take(device, now, limit)
}

/// What the runtime raises for a call past the device's `rate_limit:`.
fn rate_limited() -> Failure {
    let mut failure = Failure::new("runtime rate_limited", "RateLimited", "rate_limited");
    failure.kind = Some("rate_limited".to_string());
    failure.status = Some(429);
    failure.message = Some("That device has had all the commands it takes for now.".to_string());
    failure
}

// --- the command log ------------------------------------------------------------

/// One entry of the command log.
struct Entry {
    id: [u8; 16],
    fabric_id: String,
    device: [u8; 16],
    node: i64,
    endpoint: u16,
    cluster: &'static str,
    command: String,
    fields: Option<String>,
    principal: String,
    trace: Option<String>,
    action: Option<String>,
    request_id: Option<String>,
    sent_at: i64,
}

impl Entry {
    #[allow(clippy::too_many_arguments)]
    fn of(
        ctx: &mut Ctx<'_>,
        executor: &dyn Executor,
        held: &Held<'_>,
        device: &[u8; 16],
        node: i64,
        endpoint: u16,
        call: &matter::ClusterCall,
        given: &[(String, Value)],
    ) -> Entry {
        let id = ctx.new_id().unwrap_or_default();
        let command = call
            .operation()
            .split_once('.')
            .map_or_else(|| call.operation(), |(_, command)| command.to_string());
        let fields = (!given.is_empty()).then(|| {
            given
                .iter()
                .map(|(name, value)| format!("{name}: {}", shown(value)))
                .collect::<Vec<_>>()
                .join(", ")
        });
        Entry {
            id,
            fabric_id: held.fabric_id.clone(),
            device: *device,
            node,
            endpoint,
            cluster: call.model().map_or("", |cluster| cluster.snake),
            command,
            fields,
            principal: ctx.caller().map_or_else(
                || matter::PRINCIPAL_SYSTEM.to_string(),
                |caller| caller.key.clone(),
            ),
            trace: ctx.trace().map(|trace| hex(&trace.trace_id)),
            action: action_name(ctx, executor),
            request_id: ctx.request_id().map(str::to_string),
            sent_at: ctx.now(),
        }
    }

    /// Writes the entry as `outcome`, before it is sent.
    async fn keep(
        &self,
        ctx: &Ctx<'_>,
        store: &str,
        outcome: &str,
        now: i64,
    ) -> Result<(), StoreError> {
        let Some(database) = ctx.host().database(store) else {
            return Err(StoreError::Unavailable);
        };
        let text = |value: &Option<String>| {
            value
                .clone()
                .map_or(SqlValue::Null(SqlType::Text), SqlValue::Text)
        };
        let answered = if outcome == matter::OUTCOME_SENDING {
            SqlValue::Null(SqlType::Timestamp)
        } else {
            crate::outbox::micros(now)
        };
        let mut transaction = database.begin().await?;
        let written = transaction
            .execute(
                LOG_SENDING,
                &[
                    SqlValue::Uuid(self.id),
                    SqlValue::Text(self.fabric_id.clone()),
                    SqlValue::Uuid(self.device),
                    SqlValue::Int8(self.node),
                    SqlValue::Int4(i32::from(self.endpoint)),
                    SqlValue::Text(self.cluster.to_string()),
                    SqlValue::Text(self.command.clone()),
                    text(&self.fields),
                    SqlValue::Text(self.principal.clone()),
                    text(&self.trace),
                    text(&self.action),
                    text(&self.request_id),
                    SqlValue::Text(outcome.to_string()),
                    crate::outbox::micros(self.sent_at),
                    answered,
                ],
            )
            .await;
        match written {
            Ok(_) => transaction.commit().await,
            Err(error) => {
                let _ = transaction.rollback().await;
                Err(error)
            }
        }
    }

    /// Writes how it ended.
    async fn ended(
        &self,
        ctx: &Ctx<'_>,
        store: &str,
        outcome: &str,
        now: i64,
    ) -> Result<(), StoreError> {
        let Some(database) = ctx.host().database(store) else {
            return Err(StoreError::Unavailable);
        };
        let mut transaction = database.begin().await?;
        let written = transaction
            .execute(
                LOG_OUTCOME,
                &[
                    SqlValue::Uuid(self.id),
                    SqlValue::Text(outcome.to_string()),
                    crate::outbox::micros(now),
                ],
            )
            .await;
        match written {
            Ok(_) => transaction.commit().await,
            Err(error) => {
                let _ = transaction.rollback().await;
                Err(error)
            }
        }
    }

    /// The entry as `Matter.CommandRecorded`'s JSON.
    fn json(&self, outcome: &str) -> Json {
        let device = crate::uuid_text(&self.device);
        serde_json::json!({
            "sent_at": jadpo_std::format_instant(self.sent_at),
            "principal": self.principal,
            "action": self.action,
            "request_id": self.request_id,
            "device_id": device,
            "endpoint": { "device_id": device, "number": self.endpoint },
            "cluster": self.cluster,
            "command": self.command,
            "fields": self.fields,
            "outcome": outcome,
        })
    }
}

/// Emits the entry as `Matter.CommandRecorded`, when something hears it.
async fn recorded(
    ctx: &mut Ctx<'_>,
    executor: &dyn Executor,
    held: &Held<'_>,
    entry: &Entry,
    outcome: &str,
) {
    let key = held.plan.events.recorded.as_ref();
    let event = crate::devices::emitted(executor, key, &entry.json(outcome));
    crate::devices::publish(ctx, &held.store, event).await;
}

/// The action running, by its domain and name: `lighting.switch_lamp`.
fn action_name(ctx: &Ctx<'_>, executor: &dyn Executor) -> Option<String> {
    let places = executor.places();
    ctx.frames().into_iter().find_map(|frame| {
        let place = places.callable(frame.callable)?;
        let name = place.label.strip_prefix("action ")?;
        let domain = place
            .file
            .strip_prefix("domains/")
            .and_then(|rest| rest.split('/').next());
        Some(match domain {
            Some(domain) => format!("{domain}.{name}"),
            None => name.to_string(),
        })
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A value as the log shows it: its canonical text.
fn shown(value: &Value) -> String {
    if let Ok(Value::Text(text)) = jadpo_value::standard::from(value) {
        return text.to_string();
    }
    match value {
        Value::None => "none".to_string(),
        Value::Variant(variant) if variant.fields.is_empty() => variant.name.to_string(),
        Value::Variant(variant) => format!(
            "{}({})",
            variant.name,
            variant
                .fields
                .iter()
                .map(|(name, value)| format!("{name}: {}", shown(value)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::List(items) | Value::Set(items) => format!(
            "[{}]",
            items.iter().map(shown).collect::<Vec<_>>().join(", ")
        ),
        Value::Record(record) => format!(
            "{{ {} }}",
            record
                .fields
                .iter()
                .map(|(name, value)| format!("{name}: {}", shown(value)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Bytes(bytes) => jadpo_value::encoding::to_base64(bytes),
        Value::Quantity(quantity) => quantity.decimal().to_string(),
        Value::Percentage(fraction) => fraction.to_string(),
        Value::Duration(millis) => format!("{millis}ms"),
        Value::Instant(millis) => jadpo_std::format_instant(*millis),
        other => format!("{other:?}"),
    }
}

// --- Jadpo's values as Matter's -------------------------------------------------

/// A cluster's state type, as each cluster names it.
const STATE: &str = "State";

/// The name a value of the built-in Matter type `name` carries, as the
/// plan names a package's types: its own name, `On`, `State`.
fn type_name(name: &str) -> String {
    name.to_string()
}

/// `value`, of the specification's `of`, as Matter carries it; `None`
/// when it can't be sent as it is.
pub fn encode(
    value: &Value,
    of: &model::Value,
    nullable: bool,
    cluster: &model::Cluster,
) -> Option<Element> {
    if matches!(value, Value::None) {
        return nullable.then_some(Element::Null);
    }
    match (of, value) {
        (model::Value::Bool, Value::Bool(flag)) => Some(Element::Bool(*flag)),
        (model::Value::Int { min, .. }, Value::Int(number)) => {
            Some(int_element(i128::from(*number), *min))
        }
        (model::Value::EndpointNumber, Value::Int(number)) => {
            Some(Element::Unsigned(u64::try_from(*number).ok()?))
        }
        (model::Value::Unit { unit, min, max }, value) => {
            let typed = match value {
                Value::Quantity(quantity) => model::Typed::Quantity {
                    kind: unit.jadpo_type(),
                    mantissa: quantity.amount,
                    scale: quantity.kind.scale(),
                },
                Value::Percentage(fraction) => model::Typed::Percentage {
                    mantissa: fraction.mantissa,
                    scale: fraction.scale,
                },
                Value::Duration(millis) => model::Typed::Duration {
                    millis: i128::from(*millis),
                },
                Value::Instant(millis) => model::Typed::Instant {
                    millis: i128::from(*millis),
                },
                _ => return None,
            };
            let raw = unit.encode(typed)?;
            (raw >= *min && raw <= *max).then(|| int_element(raw, *min))
        }
        (model::Value::Text { .. }, Value::Text(text)) => Some(Element::Text(text.to_string())),
        (model::Value::Bytes { .. }, Value::Bytes(bytes)) => Some(Element::Bytes(bytes.to_vec())),
        (model::Value::Named { of, .. }, value) => encode(value, of, nullable, cluster),
        (model::Value::List(of), Value::List(items) | Value::Set(items)) => Some(Element::List(
            items
                .iter()
                .map(|item| encode(item, of, false, cluster))
                .collect::<Option<Vec<_>>>()?,
        )),
        (model::Value::Data(name), value) => {
            let data = cluster.data_type(name)?;
            match (&data.kind, value) {
                (model::DataKind::Enum { values, .. }, Value::Variant(variant)) => {
                    let variant = if &*variant.name == "other" {
                        match variant.get("value") {
                            Some(Value::Int(raw)) => model::Variant::Other(i128::from(*raw)),
                            _ => return None,
                        }
                    } else {
                        let (_, name) =
                            values.iter().find(|(_, known)| *known == &*variant.name)?;
                        model::Variant::Named(name)
                    };
                    match data.kind.encode_enum(variant)? {
                        model::Raw::Int(raw) => Some(Element::Unsigned(u64::try_from(raw).ok()?)),
                        model::Raw::Null => Some(Element::Null),
                        model::Raw::Bool(flag) => Some(Element::Bool(flag)),
                    }
                }
                (model::DataKind::Struct { fields }, Value::Record(record)) => {
                    let mut out = Vec::new();
                    for field in fields.iter() {
                        let tag = u8::try_from(field.id).ok()?;
                        match record.get(field.name) {
                            None | Some(Value::None) if field.optional => {}
                            Some(value) => {
                                out.push((
                                    tag,
                                    encode(value, &field.value, field.nullable, cluster)?,
                                ));
                            }
                            None => return None,
                        }
                    }
                    Some(Element::Struct(out))
                }
                _ => None,
            }
        }
        (model::Value::Bits(name), Value::Set(items) | Value::List(items)) => {
            let data = cluster.data_type(name)?;
            let model::DataKind::Bitmap { bits } = &data.kind else {
                return None;
            };
            let mut map = 0u64;
            for item in items.iter() {
                let Value::Variant(variant) = item else {
                    return None;
                };
                if &*variant.name == "other" {
                    match variant.get("value") {
                        Some(Value::Int(bit)) => {
                            map |= 1u64.checked_shl(u32::try_from(*bit).ok()?)?
                        }
                        _ => return None,
                    }
                } else {
                    let (mask, _) = bits.iter().find(|(_, known)| *known == &*variant.name)?;
                    map |= *mask;
                }
            }
            Some(Element::Unsigned(map))
        }
        _ => None,
    }
}

fn int_element(raw: i128, min: i128) -> Element {
    if min < 0 {
        Element::Signed(i64::try_from(raw).unwrap_or(i64::MAX))
    } else {
        Element::Unsigned(u64::try_from(raw).unwrap_or(u64::MAX))
    }
}

/// `element`, of the specification's `of`, as a Jadpo value; `None` when
/// it isn't one.
pub fn decode(element: &Element, of: &model::Value, cluster: &model::Cluster) -> Option<Value> {
    if matches!(element, Element::Null) {
        return Some(Value::None);
    }
    let raw = || match element {
        Element::Signed(number) => Some(i128::from(*number)),
        Element::Unsigned(number) => Some(i128::from(*number)),
        _ => None,
    };
    match of {
        model::Value::Bool => match element {
            Element::Bool(flag) => Some(Value::Bool(*flag)),
            _ => None,
        },
        model::Value::Int { .. } | model::Value::EndpointNumber => {
            Some(Value::Int(i64::try_from(raw()?).ok()?))
        }
        model::Value::Unit { unit, .. } => typed(unit.decode(raw()?)?),
        model::Value::Text { .. } => match element {
            Element::Text(text) => Some(Value::text(text)),
            _ => None,
        },
        model::Value::Bytes { .. } => match element {
            Element::Bytes(bytes) => Some(Value::Bytes(std::rc::Rc::from(bytes.as_slice()))),
            _ => None,
        },
        model::Value::Named { of, .. } => decode(element, of, cluster),
        model::Value::List(of) => match element {
            Element::List(items) => Some(Value::List(std::rc::Rc::from(
                items
                    .iter()
                    .map(|item| decode(item, of, cluster))
                    .collect::<Option<Vec<_>>>()?,
            ))),
            _ => None,
        },
        model::Value::Data(name) => {
            let data = cluster.data_type(name)?;
            let ty = type_name(name);
            match &data.kind {
                model::DataKind::Enum { values, .. } => {
                    let variant = data.kind.decode_enum(model::Raw::Int(raw()?))?;
                    Some(enum_value(
                        &ty,
                        values.iter().map(|(_, name)| *name),
                        variant,
                    ))
                }
                model::DataKind::Struct { fields } => {
                    let Element::Struct(given) = element else {
                        return None;
                    };
                    let mut out = Vec::new();
                    for field in fields.iter() {
                        let found = given
                            .iter()
                            .find(|(tag, _)| u32::from(*tag) == field.id)
                            .map(|(_, value)| value);
                        let value = match found {
                            Some(value) => decode(value, &field.value, cluster)?,
                            None if field.optional || field.nullable => Value::None,
                            None => return None,
                        };
                        out.push((std::rc::Rc::from(field.name), value));
                    }
                    Some(Value::record(&ty, out))
                }
                model::DataKind::Bitmap { .. } => None,
            }
        }
        model::Value::Bits(name) => {
            let data = cluster.data_type(name)?;
            let model::DataKind::Bitmap { bits } = &data.kind else {
                return None;
            };
            let ty = type_name(name);
            let map = u64::try_from(raw()?).ok()?;
            let variants = data.kind.decode_bits(map)?;
            Some(Value::set(
                variants
                    .into_iter()
                    .map(|variant| enum_value(&ty, bits.iter().map(|(_, name)| *name), variant))
                    .collect(),
            ))
        }
    }
}

/// An enum's variant, among the variants `names` gives in order and
/// `other` after them.
fn enum_value<'a>(
    ty: &str,
    names: impl Iterator<Item = &'a str>,
    variant: model::Variant,
) -> Value {
    let names: Vec<&str> = names.collect();
    match variant {
        model::Variant::Named(name) => {
            let at = names
                .iter()
                .position(|known| *known == name)
                .unwrap_or(names.len());
            Value::variant(ty, u32::try_from(at).unwrap_or(u32::MAX), name, Vec::new())
        }
        model::Variant::Other(raw) => Value::variant(
            ty,
            u32::try_from(names.len()).unwrap_or(u32::MAX),
            "other",
            vec![(
                std::rc::Rc::from("value"),
                Value::Int(i64::try_from(raw).unwrap_or(i64::MAX)),
            )],
        ),
    }
}

/// A unit's value, as Jadpo holds it.
fn typed(typed: model::Typed) -> Option<Value> {
    Some(match typed {
        model::Typed::Quantity {
            kind,
            mantissa,
            scale,
        } => {
            let kind = jadpo_std::QuantityKind::from_name(kind)?;
            let target = kind.scale();
            let amount = if scale <= target {
                mantissa.checked_mul(10i128.checked_pow(target - scale)?)?
            } else {
                mantissa / 10i128.checked_pow(scale - target)?
            };
            Value::Quantity(Quantity { kind, amount })
        }
        model::Typed::Percentage { mantissa, scale } => {
            Value::Percentage(Decimal::new(mantissa, scale))
        }
        model::Typed::Duration { millis } => Value::Duration(i64::try_from(millis).ok()?),
        model::Typed::Instant { millis } => Value::Instant(i64::try_from(millis).ok()?),
    })
}

/// A read's attributes as the cluster's `State`, each field in the order
/// the type declares them: one the device didn't send `none`, or its
/// default for one every endpoint has.
pub fn state(cluster: &model::Cluster, attributes: &[(u32, Element)]) -> Option<Value> {
    let mut fields = Vec::new();
    for attribute in cluster.attributes {
        let sent = attributes
            .iter()
            .find(|(id, _)| *id == attribute.id)
            .map(|(_, element)| element);
        let value = match sent.and_then(|element| decode(element, &attribute.value, cluster)) {
            Some(value) => value,
            None => default_of(cluster, attribute)?,
        };
        fields.push((std::rc::Rc::from(attribute.name), value));
    }
    Some(Value::record(&type_name(STATE), fields))
}

/// What a simulated device of the cluster starts with: each attribute at
/// the specification's default.
pub fn default_state(cluster: &model::Cluster) -> Option<Value> {
    state(cluster, &[])
}

/// An attribute's value when the device sent none, as `make.` fills a
/// cluster's state (area 19, "Matter types"): the specification's
/// default, else `none` where the field may be, else the least value its
/// type holds.
fn default_of(cluster: &model::Cluster, attribute: &model::Attribute) -> Option<Value> {
    let absent = attribute.optional || attribute.nullable;
    let given = match attribute.default {
        Some(model::Raw::Null) => return absent.then_some(Value::None),
        Some(model::Raw::Bool(flag)) => Some(Value::Bool(flag)),
        Some(model::Raw::Int(raw)) => raw_value(cluster, &attribute.value, raw),
        None => None,
    };
    match given {
        Some(value) => Some(value),
        None if absent => Some(Value::None),
        None => least(cluster, &attribute.value),
    }
}

/// What a simulated device's attribute starts with, as Matter carries it:
/// `None` for an optional one with no default, which it hasn't got.
pub(crate) fn default_element(
    cluster: &model::Cluster,
    attribute: &model::Attribute,
) -> Option<Element> {
    let value = default_of(cluster, attribute)?;
    if matches!(value, Value::None) && !attribute.nullable {
        return None;
    }
    encode(&value, &attribute.value, attribute.nullable, cluster)
}

fn raw_value(cluster: &model::Cluster, of: &model::Value, raw: i128) -> Option<Value> {
    let element = if raw < 0 {
        Element::Signed(i64::try_from(raw).ok()?)
    } else {
        Element::Unsigned(u64::try_from(raw).ok()?)
    };
    decode(&element, of, cluster)
}

/// The least value of `of`: `false`, its minimum, empty text or list, an
/// enum's first variant.
fn least(cluster: &model::Cluster, of: &model::Value) -> Option<Value> {
    match of {
        model::Value::Bool => Some(Value::Bool(false)),
        model::Value::Int { min, max } | model::Value::Unit { min, max, .. } => {
            let raw = if *min <= 0 && *max >= 0 { 0 } else { *min };
            raw_value(cluster, of, raw)
        }
        model::Value::EndpointNumber => Some(Value::Int(0)),
        model::Value::Text { .. } => Some(Value::text("")),
        model::Value::Bytes { .. } => Some(Value::Bytes(std::rc::Rc::from(&[][..]))),
        model::Value::Named { of, .. } => least(cluster, of),
        model::Value::List(_) => Some(Value::List(std::rc::Rc::from(Vec::new()))),
        model::Value::Bits(_) => Some(Value::Set(std::rc::Rc::from(Vec::new()))),
        model::Value::Data(name) => {
            let data = cluster.data_type(name)?;
            match &data.kind {
                model::DataKind::Enum { values, .. } => {
                    let (raw, _) = values.first()?;
                    raw_value(cluster, of, i128::from(*raw))
                }
                model::DataKind::Struct { fields } => {
                    let mut out = Vec::new();
                    for field in fields.iter() {
                        let value = if field.optional || field.nullable {
                            Value::None
                        } else {
                            least(cluster, &field.value)?
                        };
                        out.push((std::rc::Rc::from(field.name), value));
                    }
                    Some(Value::record(&type_name(name), out))
                }
                model::DataKind::Bitmap { .. } => Some(Value::Set(std::rc::Rc::from(Vec::new()))),
            }
        }
    }
}

/// Deletes the command log's entries older than the connection's `audit:
/// { retention: }`, a year when it doesn't say (area 11, "Every command is
/// kept"), a thousand at a time on each tick: every instance's deletion,
/// as the channel messages' is.
pub(crate) const SWEEP: &str = "DELETE FROM \"jadpo_matter_log\" WHERE \"id\" IN (SELECT \"id\" FROM \"jadpo_matter_log\" WHERE \"sent_at\" < $1 ORDER BY \"sent_at\" LIMIT 1000)";

/// Sweeps the command log of the app's Matter connection, if it has one.
pub(crate) async fn sweep(
    executor: &dyn Executor,
    host: &dyn crate::Host,
    now: i64,
) -> Vec<(String, StoreError)> {
    let Some(plan) = crate::devices::plan(executor) else {
        return Vec::new();
    };
    let Some(store) = crate::fabric::store(executor) else {
        return Vec::new();
    };
    let Some(database) = host.database(&store) else {
        return Vec::new();
    };
    let kept = plan
        .retention
        .and_then(|at| {
            executor
                .started()
                .and_then(|started| started.setting(at).cloned())
        })
        .and_then(|value| match value {
            Value::Duration(millis) => Some(millis),
            _ => None,
        })
        .unwrap_or(jadpo_std::matter::LOG_RETENTION_MS);
    let before = now.saturating_sub(kept);
    match database
        .query_once(SWEEP, &[crate::outbox::micros(before)])
        .await
    {
        Ok(_) => Vec::new(),
        Err(error) => vec![(store, error)],
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn cluster(name: &str) -> &'static model::Cluster {
        jadpo_std_data_cluster(name)
    }

    fn jadpo_std_data_cluster(name: &str) -> &'static model::Cluster {
        model::model::CLUSTERS
            .iter()
            .find(|cluster| cluster.name == name)
            .expect("a cluster Jadpo knows")
    }

    #[test]
    fn a_setpoint_is_sent_as_hundredths_of_a_degree() {
        let thermostat = cluster("Thermostat");
        let attribute = thermostat
            .attributes
            .iter()
            .find(|attribute| attribute.name == "occupied_heating_setpoint")
            .expect("the setpoint");
        // 21 °C is 294.15 K, held as millikelvin.
        let value = Value::Quantity(Quantity {
            kind: jadpo_std::QuantityKind::Temperature,
            amount: 294_150,
        });
        assert_eq!(
            encode(&value, &attribute.value, false, thermostat),
            Some(Element::Signed(2100))
        );
        assert_eq!(
            decode(&Element::Signed(2100), &attribute.value, thermostat),
            Some(value)
        );
    }

    #[test]
    fn a_battery_reads_as_a_percentage() {
        let power = cluster("PowerSource");
        let attribute = power
            .attributes
            .iter()
            .find(|attribute| attribute.name == "bat_percent_remaining")
            .expect("the battery");
        assert_eq!(
            decode(&Element::Unsigned(160), &attribute.value, power),
            Some(Value::Percentage(Decimal::new(800, 3)))
        );
    }

    #[test]
    fn every_cluster_has_a_state_a_simulated_device_starts_with() {
        for cluster in model::model::CLUSTERS {
            assert!(default_state(cluster).is_some(), "{}", cluster.name);
        }
    }

    #[test]
    fn what_a_simulated_device_starts_with_is_what_it_reports() {
        for cluster in model::model::CLUSTERS {
            let reported: Vec<(u32, Element)> = cluster
                .attributes
                .iter()
                .filter_map(|attribute| Some((attribute.id, default_element(cluster, attribute)?)))
                .collect();
            assert_eq!(
                state(cluster, &reported),
                default_state(cluster),
                "{}",
                cluster.name
            );
            for attribute in cluster.attributes {
                assert!(
                    attribute.optional || reported.iter().any(|(id, _)| *id == attribute.id),
                    "{}.{} is on every endpoint, so it is reported",
                    cluster.name,
                    attribute.name
                );
            }
        }
    }

    #[test]
    fn a_device_takes_ten_commands_a_second() {
        let window = crate::fabric::Window::default();
        let device = [9; 16];
        for _ in 0..10 {
            assert!(window.take(&device, 1_000, (10, 1_000)));
        }
        assert!(!window.take(&device, 1_500, (10, 1_000)));
        assert!(window.take(&device, 2_000, (10, 1_000)));
    }
}
