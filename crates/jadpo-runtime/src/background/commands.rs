//! A Matter cluster's commands, writes and reads (area 11, "Commands,
//! reads and writes"; area 9, "Commands to a Matter device"; chunk MT5).
//!
//! A call checks the caller may update the record the endpoint was read
//! from, before anything about the device, so a caller who may not learns
//! nothing of it; finds its device by the endpoint's `device_id` among the
//! fabric's paired devices (`device_gone` when it isn't there), checks the
//! device's record has the cluster on that endpoint (`unsupported`,
//! nothing sent), takes its place under the device's `rate_limit:`
//! (`rate_limited`, nothing sent), writes its entry in the command log as
//! `sending`, sends it over the device's session through the controller
//! (or, on a test's simulated fabric, through the connection's fake) and
//! writes how it ended, with `Matter.CommandRecorded` in the same
//! transaction. A command whose answer is lost is `unreachable` when
//! Jadpo's definitions mark it safe to repeat, so whatever retries an
//! unavailable call sends it again, and `outcome_unknown` otherwise.
//! Reads are never logged.
//!
//! One that isn't safe to repeat, a toggle or a step, is an unkeyed change
//! to whatever runs it (area 16, "Parked, never sent again blindly"): it is
//! logged on the invocation as one ([`Sending`]), and a delivery running it
//! is marked `sending` first, so a run cut off, a store lost before the
//! outcome is written, a worker that dies and an action run again after a
//! concurrent change each stop for an operator rather than act twice. An
//! entry nothing wrote an outcome of is given one by the server holding the
//! fabric ([`settle`]).
//!
//! The values sent and read are Jadpo's own, turned into Matter's by the
//! cluster's definitions ([`encode`], [`decode`]): a setpoint is a
//! `Temperature`, a level a whole number, a mode an enum.

use std::collections::HashMap;

use jadpo_std::RuleKey;
use jadpo_std::matter::{self, Answered, Ask, CallKind, Element, MatterCall, data as model};
use jadpo_std::subscriber::Repeat;
use jadpo_value::{Decimal, Quantity, Value};
use serde_json::Value as Json;

use super::reports::in_transaction;
use crate::devices::{Emitted, Held, held, int, json_text, uuid};
use crate::{Ctx, Executor, Failure, SqlType, SqlValue, StoreError};

/// The command log's entry, written before the command goes out.
pub(crate) const LOG_SENDING: &str = "INSERT INTO \"jadpo_matter_log\" (\"id\", \"fabric_id\", \"device_id\", \"node_id\", \"endpoint\", \"cluster\", \"command\", \"fields\", \"principal\", \"trace\", \"action\", \"request_id\", \"outcome\", \"sent_at\", \"answered_at\") VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)";

/// How it ended, once it did, written once.
pub(crate) const LOG_OUTCOME: &str = "UPDATE \"jadpo_matter_log\" SET \"outcome\" = $2, \"answered_at\" = $3 WHERE \"id\" = $1 AND \"outcome\" = 'sending'";

/// Entries sent from `$2` to before `$3` that nothing wrote an outcome of,
/// oldest first, locked: one whose outcome is being written now is that
/// writer's.
pub(crate) const OVERDUE: &str = "SELECT \"id\", \"device_id\", \"node_id\", \"endpoint\", \"cluster\", \"command\", \"fields\", \"principal\", \"action\", \"request_id\", \"sent_at\" FROM \"jadpo_matter_log\" WHERE \"fabric_id\" = $1 AND \"sent_at\" >= $2 AND \"sent_at\" < $3 AND \"outcome\" = 'sending' ORDER BY \"sent_at\", \"id\" LIMIT 100 FOR UPDATE SKIP LOCKED";

/// The device a call names, by its id: its node id, its record, whether it
/// is simulated and whether it is revoked.
pub(crate) const DEVICE: &str = "SELECT \"node_id\", \"record\", \"certificate\" IS NULL, \"revoked_at\" IS NOT NULL FROM \"jadpo_matter_devices\" WHERE \"fabric_id\" = $1 AND \"device_id\" = $2 AND \"state\" = 'paired'";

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
    // A command to a record's endpoint updates the record, for policy
    // (area 9): checked before anything about the device is.
    if call.changes() && (call.subject.is_some() || site.gate.is_some()) {
        match permitted(ctx, site.gate.as_ref(), args.last()).await {
            Ok(true) => {}
            Ok(false) => return Ended::Failed(Box::new(crate::not_permitted())),
            Err(error) => return Ended::Store(error),
        }
    }
    let host = ctx.host();
    let Some(held) = held(executor, host, &site.connection) else {
        return Ended::Broke(
            match crate::devices::known(executor, host, &site.connection) {
                // Another server has just taken the fabric: its devices
                // answer it, and this one no more.
                Some(_) => RuleKey::Unreachable,
                // `jadpo dev`'s stand-in has no device on it.
                None => RuleKey::DeviceGone,
            },
        );
    };
    let Found {
        node,
        record,
        simulated,
        revoked,
    } = match find(ctx, &held, &device).await {
        Ok(Some(found)) => found,
        Ok(None) => return Ended::Broke(RuleKey::DeviceGone),
        Err(error) => return Ended::Store(error),
    };
    // Jadpo sends a revoked device nothing.
    if revoked {
        return Ended::Broke(RuleKey::Refused);
    }
    // Jadpo's record of the device first: a cluster the endpoint hasn't
    // is never sent.
    if !has_cluster(&record, number, cluster.snake) {
        return Ended::Broke(RuleKey::Unsupported);
    }
    let given = given(call, args);
    let ask = match asked(call, cluster, number, &given) {
        Ok(ask) => ask,
        // A value between two of the device's steps is never sent, so the
        // device never rounds it: refused as the device would refuse it.
        Err(Unsendable::Value) => return Ended::Broke(RuleKey::Refused),
        Err(Unsendable::Defect(what)) => return Ended::Defect(what),
    };
    let Some(endpoint) = args.first() else {
        return Ended::Defect("a cluster call with no endpoint".into());
    };
    if !call.changes() {
        return ended(
            call,
            cluster,
            send(ctx, site, &held, (node, simulated), ask, &given, endpoint).await,
        );
    }
    let sending = Sending::of(site);
    // A batch item started before may have sent it (area 12, "Items that
    // make outside calls"), and one started now says so first.
    if sending.unkeyed() && ctx.unkeyed_in_doubt() {
        return sending.refused(ctx, crate::outcome_unknown());
    }
    let entry = Entry::of(ctx, executor, &held, &device, node, number, call, &given);
    // Past the device's rate limit: kept, and never sent.
    if !admitted(ctx, &held, &device) {
        return match entry
            .keep(ctx, executor, &held, matter::OUTCOME_RATE_LIMITED)
            .await
        {
            Ok(()) => sending.refused(ctx, rate_limited()),
            Err(error) => Ended::Store(error),
        };
    }
    if ctx.item_starting().await.is_err()
        || (sending.unkeyed() && ctx.delivery_sending().await.is_err())
    {
        return sending.refused(ctx, crate::unavailable());
    }
    if let Err(error) = entry
        .keep(ctx, executor, &held, matter::OUTCOME_SENDING)
        .await
    {
        return Ended::Store(error);
    }
    let out = sending.sent(ctx, simulated || held.controller.simulated());
    let answered = send(ctx, site, &held, (node, simulated), ask, &given, endpoint).await;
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
    out.ended(ctx, &answered);
    // What a simulated device changed it reports, as one on the network
    // would (chunk MT6). A report that couldn't be kept is made again with
    // its next change.
    if simulated && matches!(answered, Sent::Answered(Answered::Done)) {
        let only = Some((number, cluster.id));
        let _ = super::reports::simulated(ctx, executor, &held, (node, &record), only).await;
    }
    if let Err(error) = entry.ended(ctx, executor, &held, &outcome(&answered)).await {
        // The command went out all the same. One that acts again when it
        // is sent again is never taken for one that didn't.
        return if ctx.capabilities().may_have_acted(out.place) {
            Ended::Failed(Box::new(crate::outcome_unknown()))
        } else {
            Ended::Store(error)
        };
    }
    ended(call, cluster, answered)
}

/// How a command's entry in the log ends.
fn outcome(answered: &Sent) -> String {
    match answered {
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
    }
}

/// What the call gives, as `answered`.
fn ended(call: &matter::ClusterCall, cluster: &model::Cluster, answered: Sent) -> Ended {
    match answered {
        Sent::Read(value) => Ended::Value(value),
        Sent::Answered(Answered::Done) => Ended::Value(Value::Unit),
        Sent::Answered(Answered::Attributes(attributes)) => match state(cluster, &attributes) {
            Some(state) => Ended::Value(state),
            // An answer the specification doesn't allow says nothing.
            None => Ended::Broke(RuleKey::Refused),
        },
        Sent::Answered(Answered::Status(code)) if matter::UNSUPPORTED_STATUSES.contains(&code) => {
            Ended::Broke(RuleKey::Unsupported)
        }
        Sent::Answered(Answered::Status(_)) => Ended::Broke(RuleKey::Refused),
        // A read whose answer is lost changed nothing.
        Sent::Answered(Answered::Lost) if !call.changes() => Ended::Broke(RuleKey::Unreachable),
        Sent::Answered(Answered::Unreachable) => Ended::Broke(RuleKey::Unreachable),
        Sent::Answered(Answered::Lost) => Ended::Failed(Box::new(crate::outcome_unknown())),
        Sent::Broke(rule) => Ended::Broke(rule),
    }
}

/// A command or write as the invocation logs what it sends outside (area
/// 16, "Logged without its values"), which is what says whether a run that
/// sent it may be run again.
struct Sending(crate::capability::Call);

/// One that went out: its place in that log, and when.
struct Out {
    place: usize,
    began: Option<u64>,
}

impl Sending {
    fn of(site: &MatterCall) -> Sending {
        Sending(crate::capability::Call::new(
            site.connection.clone(),
            site.call.operation(),
            Value::None,
            if site.call.repeatable() {
                Repeat::Safe
            } else {
                Repeat::Unkeyed
            },
        ))
    }

    /// Whether sending it again could act again.
    fn unkeyed(&self) -> bool {
        self.0.repeat == Repeat::Unkeyed
    }

    /// Never sent, for `failure`.
    fn refused(&self, ctx: &mut Ctx<'_>, failure: Failure) -> Ended {
        let now = ctx.now();
        ctx.capabilities_mut().refused(&self.0, now);
        Ended::Failed(Box::new(failure))
    }

    /// On its way out, to a simulated device or one on the network.
    fn sent(&self, ctx: &mut Ctx<'_>, simulated: bool) -> Out {
        use crate::capability::Source;
        let now = ctx.now();
        let began = ctx.host().monotonic_ms();
        let source = if simulated {
            Source::Fake
        } else {
            Source::Live
        };
        Out {
            place: ctx.capabilities_mut().sent(&self.0, source, now),
            began,
        }
    }
}

impl Out {
    fn ended(&self, ctx: &mut Ctx<'_>, answered: &Sent) {
        use crate::capability::Ended as Logged;
        let took = self.began.and_then(|began| {
            let now = ctx.host().monotonic_ms()?;
            Some(now.saturating_sub(began))
        });
        let ended = match answered {
            Sent::Answered(Answered::Done | Answered::Attributes(_)) | Sent::Read(_) => {
                Logged::Answered
            }
            Sent::Answered(Answered::Unreachable) | Sent::Broke(RuleKey::Unreachable) => {
                Logged::Unavailable
            }
            Sent::Answered(Answered::Lost) => Logged::Unknown,
            Sent::Answered(Answered::Status(_)) | Sent::Broke(_) => {
                Logged::Failed(outcome(answered))
            }
        };
        ctx.capabilities_mut().settled(self.place, ended, took);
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
pub(super) struct Found {
    pub(super) node: i64,
    pub(super) record: Json,
    /// Whether it is a simulated device, which holds no certificate.
    pub(super) simulated: bool,
    /// Whether a revocation list names one of its certificates.
    pub(super) revoked: bool,
}

/// The device's node id and record, as JSON.
pub(super) async fn find(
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
    let revoked = !matches!(row.get(3), Some(SqlValue::Bool(false)));
    Ok(serde_json::from_str(&record).ok().map(|record| Found {
        node,
        record,
        simulated,
        revoked,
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

/// Whether the caller may update `record`, the one the endpoint was read
/// from, as `gate` decides. With no gate, or no record to ask it of, nobody
/// may: only a call a test makes without a caller goes unasked.
async fn permitted(
    ctx: &mut Ctx<'_>,
    gate: Option<&(String, jadpo_std::policy::Gated)>,
    record: Option<&Value>,
) -> Result<bool, StoreError> {
    if ctx.unpoliced() {
        return Ok(true);
    }
    let Some((store, gated)) = gate else {
        return Ok(false);
    };
    let Some(Value::Record(record)) = record else {
        return Ok(false);
    };
    let Some(id) = record.get("id").and_then(uuid) else {
        return Ok(false);
    };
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
    /// A test's fake scripted a condition, or the device is revoked.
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
    // One found before this server lost the fabric and took it again, by
    // which time the device was revoked.
    if held.controller.is_revoked(node) {
        return Sent::Broke(RuleKey::Refused);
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
            Repeat::Safe
        } else {
            Repeat::Unkeyed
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

/// Whether the device takes another command now under the connection's
/// `rate_limit:`, counted by its controller, or for the whole process by
/// fabric. Counted on the host's clock that never goes back, not the
/// invocation's, which stands still while a request runs; a test's fabric
/// counts on the test's own.
fn admitted(ctx: &Ctx<'_>, held: &Held<'_>, device: &[u8; 16]) -> bool {
    use std::sync::OnceLock;
    static WINDOWS: OnceLock<
        std::sync::Mutex<HashMap<String, std::sync::Arc<crate::fabric::Window>>>,
    > = OnceLock::new();
    let limit = held.plan.rate_limit;
    if let Some(window) = held.controller.window() {
        return window.take(device, ctx.now(), limit);
    }
    let now = ctx
        .host()
        .monotonic_ms()
        .and_then(|now| i64::try_from(now).ok())
        .unwrap_or_else(|| crate::steps::wall(ctx));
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
    cluster: String,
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
            cluster: call
                .model()
                .map_or_else(String::new, |cluster| cluster.snake.to_string()),
            command,
            fields,
            principal: ctx.caller().map_or_else(
                || matter::PRINCIPAL_SYSTEM.to_string(),
                |caller| caller.key.clone(),
            ),
            trace: ctx.trace().map(|trace| hex(&trace.trace_id)),
            action: action_name(ctx, executor),
            request_id: ctx.request_id().map(str::to_string),
            sent_at: crate::steps::wall(ctx),
        }
    }

    /// Writes the entry as `outcome`: `sending` before it is sent, or how
    /// it ended when it never is, with its event.
    async fn keep(
        &self,
        ctx: &mut Ctx<'_>,
        executor: &dyn Executor,
        held: &Held<'_>,
        outcome: &str,
    ) -> Result<(), StoreError> {
        let text = |value: &Option<String>| {
            value
                .clone()
                .map_or(SqlValue::Null(SqlType::Text), SqlValue::Text)
        };
        let (answered, event) = if outcome == matter::OUTCOME_SENDING {
            (SqlValue::Null(SqlType::Timestamp), None)
        } else {
            (
                crate::outbox::micros(self.sent_at),
                self.recorded(executor, held, outcome),
            )
        };
        let params = [
            SqlValue::Uuid(self.id),
            SqlValue::Text(self.fabric_id.clone()),
            SqlValue::Uuid(self.device),
            SqlValue::Int8(self.node),
            SqlValue::Int4(i32::from(self.endpoint)),
            SqlValue::Text(self.cluster.clone()),
            SqlValue::Text(self.command.clone()),
            text(&self.fields),
            SqlValue::Text(self.principal.clone()),
            text(&self.trace),
            text(&self.action),
            text(&self.request_id),
            SqlValue::Text(outcome.to_string()),
            crate::outbox::micros(self.sent_at),
            answered,
        ];
        in_transaction(ctx, &held.store, async |ctx, transaction| {
            transaction.execute(LOG_SENDING, &params).await?;
            crate::devices::seal(ctx, &held.store, transaction, event.into_iter().collect()).await
        })
        .await
    }

    /// Writes how it ended, with its event, unless something wrote it
    /// before.
    async fn ended(
        &self,
        ctx: &mut Ctx<'_>,
        executor: &dyn Executor,
        held: &Held<'_>,
        outcome: &str,
    ) -> Result<(), StoreError> {
        let params = [
            SqlValue::Uuid(self.id),
            SqlValue::Text(outcome.to_string()),
            crate::outbox::micros(crate::steps::wall(ctx)),
        ];
        let event = self.recorded(executor, held, outcome);
        in_transaction(ctx, &held.store, async |ctx, transaction| {
            if transaction.execute(LOG_OUTCOME, &params).await? == 0 {
                return Ok(());
            }
            crate::devices::seal(ctx, &held.store, transaction, event.into_iter().collect()).await
        })
        .await
    }

    /// The entry of a row [`OVERDUE`] reads.
    fn read(fabric_id: &str, row: &crate::Row) -> Option<Entry> {
        let text = |at: usize| crate::devices::text(row.get(at));
        let (Some(SqlValue::Uuid(id)), Some(SqlValue::Uuid(device))) = (row.first(), row.get(1))
        else {
            return None;
        };
        Some(Entry {
            id: *id,
            fabric_id: fabric_id.to_string(),
            device: *device,
            node: int(row.get(2))?,
            endpoint: u16::try_from(int(row.get(3))?).ok()?,
            cluster: text(4)?,
            command: text(5)?,
            fields: text(6),
            principal: text(7)?,
            trace: None,
            action: text(8),
            request_id: text(9),
            sent_at: match row.get(10) {
                Some(SqlValue::Timestamp(micros)) => micros.div_euclid(1000),
                _ => return None,
            },
        })
    }

    /// The entry, ended as `outcome`, as `Matter.CommandRecorded`, when
    /// something hears it.
    fn recorded(&self, executor: &dyn Executor, held: &Held<'_>, outcome: &str) -> Option<Emitted> {
        let key = held.plan.events.recorded.as_ref();
        crate::devices::emitted(executor, key, &self.json(outcome))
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

/// How many times [`settle`] reads a batch before it leaves the rest for
/// the next check.
const SETTLE_BATCHES: usize = 20;

/// Writes `outcome_unknown`, with its event, for each entry sent from
/// `from` that still says `sending` once whatever sent it is surely gone
/// ([`matter::SENDING_MAX_MS`]): its request was cut off, its server
/// stopped, or the store was gone as it ended (area 11, "Every command is
/// kept"). Gives from when to look next time.
pub(crate) async fn settle(
    ctx: &mut Ctx<'_>,
    executor: &dyn Executor,
    held: &Held<'_>,
    from: i64,
) -> i64 {
    let now = crate::steps::wall(ctx);
    let gone = i64::try_from(matter::SENDING_MAX_MS).unwrap_or(i64::MAX);
    let before = now.saturating_sub(gone);
    let params = [
        SqlValue::Text(held.fabric_id.clone()),
        crate::outbox::micros(from),
        crate::outbox::micros(before),
    ];
    for _ in 0..SETTLE_BATCHES {
        let settled = in_transaction(ctx, &held.store, async |ctx, transaction| {
            let rows = transaction.query(OVERDUE, &params).await?;
            let mut events = Vec::new();
            for row in &rows {
                let Some(id @ SqlValue::Uuid(_)) = row.first() else {
                    continue;
                };
                let params = [
                    id.clone(),
                    SqlValue::Text(matter::OUTCOME_UNKNOWN.to_string()),
                    crate::outbox::micros(now),
                ];
                transaction.execute(LOG_OUTCOME, &params).await?;
                events.extend(
                    Entry::read(&held.fabric_id, row)
                        .and_then(|entry| entry.recorded(executor, held, matter::OUTCOME_UNKNOWN)),
                );
            }
            crate::devices::seal(ctx, &held.store, transaction, events).await?;
            Ok(rows.len())
        })
        .await;
        match settled {
            Ok(0) => {
                // An entry is in the store a moment after the time it says
                // it was sent.
                return from.max(before.saturating_sub(gone));
            }
            Ok(_) => {}
            Err(_) => return from,
        }
    }
    from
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
        (model::Value::Int { min, max }, Value::Int(number)) => {
            let raw = i128::from(*number);
            (raw >= *min && raw <= *max).then(|| int_element(raw, *min))
        }
        (model::Value::EndpointNumber, Value::Int(number)) => {
            let raw = u64::try_from(*number).ok()?;
            (raw <= ENDPOINT_MAX).then_some(Element::Unsigned(raw))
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
                        // A bit is named by its value, as a report names it.
                        Some(Value::Int(bit)) => {
                            let mask = u64::try_from(*bit).ok()?;
                            if !mask.is_power_of_two() {
                                return None;
                            }
                            map |= mask;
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

/// The greatest number an endpoint has.
const ENDPOINT_MAX: u64 = 65_534;

/// `element`, of the specification's `of`, as a Jadpo value; `None` when
/// it isn't one: of another kind, outside the bounds the specification
/// gives, or text holding a NUL, which no store keeps. Whatever this reads,
/// the type the app sees takes.
pub fn decode(
    element: &Element,
    of: &model::Value,
    nullable: bool,
    cluster: &model::Cluster,
) -> Option<Value> {
    if matches!(element, Element::Null) {
        // Null has a meaning of its own for some enums, `previous`.
        if let model::Value::Data(name) = of {
            let data = cluster.data_type(name)?;
            if let (model::DataKind::Enum { values, .. }, Some(variant)) =
                (&data.kind, data.kind.decode_enum(model::Raw::Null))
            {
                return Some(enum_value(
                    &type_name(name),
                    values.iter().map(|(_, name)| *name),
                    variant,
                ));
            }
        }
        return nullable.then_some(Value::None);
    }
    let raw = || match element {
        Element::Signed(number) => Some(i128::from(*number)),
        Element::Unsigned(number) => Some(i128::from(*number)),
        _ => None,
    };
    let within = |min: i128, max: i128| raw().filter(|raw| (min..=max).contains(raw));
    match of {
        model::Value::Bool => match element {
            Element::Bool(flag) => Some(Value::Bool(*flag)),
            _ => None,
        },
        model::Value::Int { min, max } => {
            Some(Value::Int(i64::try_from(within(*min, *max)?).ok()?))
        }
        model::Value::EndpointNumber => Some(Value::Int(
            i64::try_from(within(0, i128::from(ENDPOINT_MAX))?).ok()?,
        )),
        model::Value::Unit { unit, min, max } => typed(unit.decode(within(*min, *max)?)?),
        model::Value::Text { max } => match element {
            Element::Text(text)
                if !text.contains('\0') && text.chars().take(past(*max)).count() < past(*max) =>
            {
                Some(Value::text(text))
            }
            _ => None,
        },
        model::Value::Bytes { max } => match element {
            Element::Bytes(bytes) if bytes.len() < past(*max) => {
                Some(Value::Bytes(std::rc::Rc::from(bytes.as_slice())))
            }
            _ => None,
        },
        model::Value::Named { of, .. } => decode(element, of, nullable, cluster),
        model::Value::List(of) => match element {
            Element::List(items) => Some(Value::List(std::rc::Rc::from(
                items
                    .iter()
                    .map(|item| decode(item, of, false, cluster))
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
                            Some(value) => decode(
                                value,
                                &field.value,
                                field.nullable || field.optional,
                                cluster,
                            )?,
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

/// One more than a value's greatest length.
fn past(max: u32) -> usize {
    usize::try_from(max).unwrap_or(usize::MAX).saturating_add(1)
}

/// What [`decode`] reads of `element`, a value it read: a struct's fields
/// the specification names, each once, so that what is kept reads as it
/// was.
pub(crate) fn known(element: &Element, of: &model::Value, cluster: &model::Cluster) -> Element {
    match (of, element) {
        (model::Value::Named { of, .. }, element) => known(element, of, cluster),
        (model::Value::List(of), Element::List(items)) => {
            Element::List(items.iter().map(|item| known(item, of, cluster)).collect())
        }
        (model::Value::Data(name), Element::Struct(given)) => {
            let Some(model::DataKind::Struct { fields }) =
                cluster.data_type(name).map(|data| &data.kind)
            else {
                return element.clone();
            };
            Element::Struct(
                fields
                    .iter()
                    .filter_map(|field| {
                        let (tag, value) =
                            given.iter().find(|(tag, _)| u32::from(*tag) == field.id)?;
                        Some((*tag, known(value, &field.value, cluster)))
                    })
                    .collect(),
            )
        }
        _ => element.clone(),
    }
}

/// `attribute` as a device sent it, read.
pub(crate) fn read(
    element: &Element,
    attribute: &model::Attribute,
    cluster: &model::Cluster,
) -> Option<Value> {
    decode(
        element,
        &attribute.value,
        attribute.nullable || attribute.optional,
        cluster,
    )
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
/// the type declares them: one the device didn't send, or sent as the
/// specification doesn't allow, `none` or its default. `None` when that is
/// one every endpoint has and gives a value for, whose default would say
/// what the device didn't.
pub fn state(cluster: &model::Cluster, attributes: &[(u32, Element)]) -> Option<Value> {
    let mut fields = Vec::new();
    for attribute in cluster.attributes {
        let sent = attributes
            .iter()
            .find(|(id, _)| *id == attribute.id)
            .map(|(_, element)| element);
        let value = match sent.map(|element| read(element, attribute, cluster)) {
            Some(Some(value)) => value,
            Some(None) if !attribute.optional && !attribute.nullable => return None,
            Some(None) | None => default_of(cluster, attribute)?,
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
    // An optional one with nothing said of it isn't there, whatever its
    // null means.
    let null = attribute.nullable && (!attribute.optional || attribute.default.is_some());
    if matches!(value, Value::None) && !null {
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
    decode(&element, of, false, cluster)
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
/// kept"), a thousand at a time: every instance's deletion, as the channel
/// messages' is.
pub(crate) const SWEEP: &str = "DELETE FROM \"jadpo_matter_log\" WHERE \"id\" IN (SELECT \"id\" FROM \"jadpo_matter_log\" WHERE \"sent_at\" < $1 ORDER BY \"sent_at\" LIMIT 1000) RETURNING 1";

/// How many thousands of entries a tick deletes, so a log that took more in
/// a day than one batch a tick deletes doesn't fall behind, and a tick
/// still ends.
const SWEEP_BATCHES: usize = 50;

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
    for _ in 0..SWEEP_BATCHES {
        match database
            .query_once(SWEEP, &[crate::outbox::micros(before)])
            .await
        {
            Ok(deleted) if deleted.is_empty() => break,
            Ok(_) => {}
            Err(error) => return vec![(store, error)],
        }
    }
    Vec::new()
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

    /// A record's command goes nowhere when the plan gives no statement to
    /// ask, or the call no record to ask it of (area 9, "Commands to a
    /// Matter device"): it is refused, never let through.
    #[test]
    fn a_command_with_nothing_to_ask_is_refused() {
        let gate = (
            "main".to_string(),
            jadpo_std::policy::Gated {
                sql: "SELECT 1".into(),
                extra: Vec::new(),
            },
        );
        let places = crate::Places::new();
        let host = crate::MemoryHost::new();
        let asked = |gate: Option<&(String, jadpo_std::policy::Gated)>, record: Option<&Value>| {
            let mut ctx = Ctx::new(&places, &host, crate::Env::default());
            crate::executor::block_on(permitted(&mut ctx, gate, record))
                .expect("nothing waits")
                .expect("no store is asked")
        };
        assert!(!asked(None, Some(&Value::Unit)));
        assert!(!asked(Some(&gate), None));
        assert!(!asked(Some(&gate), Some(&Value::Unit)));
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
            decode(&Element::Signed(2100), &attribute.value, false, thermostat),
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
            decode(&Element::Unsigned(160), &attribute.value, true, power),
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

    /// A bit the specification names, and one it doesn't, `other`, both go
    /// back to the device as the bit they were.
    #[test]
    fn a_set_of_bits_is_sent_as_it_was_read() {
        let mut others = 0;
        for cluster in model::model::CLUSTERS {
            for attribute in cluster.attributes {
                if !matches!(attribute.value, model::Value::Bits(_)) {
                    continue;
                }
                for bit in 0..8 {
                    let sent = Element::Unsigned(1 << bit);
                    let Some(read) = decode(&sent, &attribute.value, false, cluster) else {
                        continue;
                    };
                    others += usize::from(format!("{read:?}").contains("other"));
                    assert_eq!(
                        encode(&read, &attribute.value, false, cluster),
                        Some(sent),
                        "{}.{}",
                        cluster.name,
                        attribute.name
                    );
                }
            }
        }
        assert!(others > 0, "no bit was left unnamed");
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
