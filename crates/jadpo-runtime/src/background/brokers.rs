//! Holding each MQTT connection's session (area 11, "The MQTT driver" and
//! "How the MQTT driver holds its session"; chunk WS5): what a native
//! server runs beside its tick, on its first worker, for each
//! `Driver.mqtt` connection its plan keeps.
//!
//! Of a deployable's servers one holds each session, by a lock in the
//! events store ([`crate::Database::hold`]), as a device's socket is held
//! ([`crate::sockets`]). Once the broker accepts the connection, the
//! holder subscribes to the connection's filters only when the broker kept
//! no session, or a new build changed them: what the session was last
//! subscribed to is kept in `jadpo_mqtt_sessions`. Each message is matched
//! to its filter, its topic's levels and payload made into its event's
//! body, and kept as that filter's queue's message
//! ([`crate::receiving::take`]) in the order it came, acknowledged only
//! once its event commits; a message the broker sends again is told apart
//! by its packet id and digest, in the same transaction. One the events
//! store can't take closes the connection unacknowledged, so the broker
//! sends it again. While the session is open it sends every second the
//! deliveries due through it.
//!
//! The driver behind [`Broker`] connects, falls back to MQTT 3.1.1,
//! reconnects with its waits, keeps the connection alive and speaks the
//! protocol; this only says what to do with what it hears.

use std::rc::Rc;

use jadpo_std::mqtt::{FilterPlan, GivenField, Level};
use jadpo_std::receiving::{QueuePlan, QueueSource};

use crate::program::race::{First, join_all, race};
use crate::receiving::{Taken, system_ctx, take_claimed};
use crate::{Executor, Host, LocalFuture, SqlValue};

/// One message the broker sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub topic: String,
    pub payload: Vec<u8>,
    /// The quality of service it came at: 0, 1 or 2.
    pub qos: u8,
    /// Its packet identifier on the session: none at QoS 0.
    pub packet_id: u16,
    /// MQTT's mark for a message sent again.
    pub dup: bool,
    /// Whether the broker kept it as its topic's last.
    pub retained: bool,
}

/// What the driver heard next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    Message(Message),
    /// The broker accepted the connection: whether it kept the session,
    /// and the version spoken.
    Opened {
        session_present: bool,
        version: jadpo_std::MqttVersion,
    },
    /// The connection closed, or a try at opening it failed: why, never a
    /// secret, and whether the broker refused the credential, the client
    /// id, the certificate or a subscription, or took the session over,
    /// which is logged as `misconfigured`.
    Closed {
        why: String,
        misconfigured: bool,
    },
    /// A message larger than the most a packet may be, 1 MiB, read past
    /// and never kept: its topic and size, for the log.
    Skipped {
        topic: String,
        size: usize,
    },
}

/// One filter a session is subscribed to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subscription {
    /// As the broker is sent it: each `{name}` level as `+`.
    pub filter: String,
    pub qos: u8,
    /// Whether a new subscription is sent the topic's retained message.
    pub retained: bool,
}

/// An MQTT connection's session, as the driver holds it: one per worker,
/// whose holder's is the one that connects.
pub trait Broker {
    /// What the broker sends next, or what became of the connection:
    /// connecting first, after the wait the last closing left.
    fn heard(&self) -> LocalFuture<'_, Heard>;

    /// Subscribes the open session to `add` and unsubscribes it from
    /// `remove`, once the broker has answered both; why not, never a
    /// secret, when it refused one or the connection was lost, after which
    /// the connection is closed.
    fn subscribe<'a>(
        &'a self,
        add: &'a [Subscription],
        remove: &'a [String],
    ) -> LocalFuture<'a, Result<(), String>>;

    /// Acknowledges `message`, once its event is kept or it is dropped:
    /// nothing at QoS 0.
    fn acknowledge<'a>(&'a self, message: &'a Message) -> LocalFuture<'a, ()>;

    /// Closes the connection, if it is open, without acknowledging what
    /// it holds, and opens none until [`Broker::heard`] is next asked.
    fn release(&self);

    /// Whether this worker's connection is open now.
    fn connected(&self) -> bool;

    /// The connection's state as every worker's `/health/ready` lists it:
    /// `connected` while the server holds it open, otherwise
    /// `reconnecting`.
    fn state(&self) -> &'static str;
}

/// Records a message kept without an id of its own by its packet id and
/// digest, in the transaction that keeps its event: always kept.
pub const PACKET: &str = "INSERT INTO \"jadpo_mqtt_packets\" (\"connection\", \"packet_id\", \"digest\", \"kept_at\") VALUES ($1, $2, $3, $4) ON CONFLICT (\"connection\", \"packet_id\") DO UPDATE SET \"digest\" = EXCLUDED.\"digest\", \"kept_at\" = EXCLUDED.\"kept_at\" RETURNING 1";

/// [`PACKET`] for a message marked as sent again: no row, and so a
/// repeat, when the one its packet id last kept has its digest.
pub const MARKED_REPEAT: &str = "INSERT INTO \"jadpo_mqtt_packets\" (\"connection\", \"packet_id\", \"digest\", \"kept_at\") VALUES ($1, $2, $3, $4) ON CONFLICT (\"connection\", \"packet_id\") DO UPDATE SET \"digest\" = EXCLUDED.\"digest\", \"kept_at\" = EXCLUDED.\"kept_at\" WHERE \"jadpo_mqtt_packets\".\"digest\" <> EXCLUDED.\"digest\" RETURNING 1";

/// The filters connection `$1`'s session was last subscribed to.
pub const SUBSCRIBED: &str =
    "SELECT \"filters\" FROM \"jadpo_mqtt_sessions\" WHERE \"connection\" = $1";

/// Connection `$1`'s session subscribed to `$2` at `$3`.
pub const SUBSCRIBE: &str = "INSERT INTO \"jadpo_mqtt_sessions\" (\"connection\", \"filters\", \"subscribed_at\") VALUES ($1, $2, $3) ON CONFLICT (\"connection\") DO UPDATE SET \"filters\" = EXCLUDED.\"filters\", \"subscribed_at\" = EXCLUDED.\"subscribed_at\"";

/// Holds each MQTT connection's session that `executor`'s plan receives
/// or publishes through, on `host`, until it begins to shut down.
pub async fn hold(executor: &dyn Executor, host: &dyn Host) {
    let plan = executor.plan();
    let Some(store) = plan
        .events()
        .and_then(|events| events.plan.store.clone())
        .or_else(|| {
            plan.receiving()
                .and_then(|receiving| receiving.queues.first().map(|queue| queue.store.clone()))
        })
        .or_else(|| {
            plan.schedules()
                .and_then(|schedules| schedules.stores.first().cloned())
        })
    else {
        return;
    };
    let connections: Vec<String> = jadpo_std::connections::brokers(plan.connections)
        .map(str::to_string)
        .collect();
    let holding = connections.iter().filter_map(|connection| {
        let broker = host.broker(connection)?;
        let queues: Vec<QueuePlan> = plan
            .receiving()
            .map(|receiving| {
                receiving
                    .queues
                    .iter()
                    .filter(|queue| {
                        queue.connection == *connection
                            && matches!(queue.source, QueueSource::Mqtt(_))
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        Some(one(executor, host, &store, connection, broker, queues))
    });
    join_all(holding.collect()).await;
}

/// Holds `connection`'s session whenever this server has its lock.
async fn one(
    executor: &dyn Executor,
    host: &dyn Host,
    store: &str,
    connection: &str,
    broker: Rc<dyn Broker>,
    queues: Vec<QueuePlan>,
) {
    let key = jadpo_std::mqtt::lock_key(connection);
    loop {
        let Some(database) = host.database(store) else {
            return;
        };
        let held = match race(host.stopping(), database.hold(key)).await {
            First::Left(()) => return,
            First::Right(Ok(Some(held))) => Some(held),
            First::Right(Ok(None) | Err(_)) => None,
        };
        if let Some(held) = held {
            let session = Session {
                executor,
                host,
                store,
                connection,
                broker: &*broker,
                queues: &queues,
            };
            let stopped = race(host.stopping(), session.holding(&*held)).await;
            broker.release();
            if matches!(stopped, First::Left(())) {
                return;
            }
        }
        if let First::Left(()) =
            race(host.stopping(), host.sleep(jadpo_std::mqtt::LOCK_CHECK_MS)).await
        {
            return;
        }
    }
}

/// A session this server holds.
struct Session<'s> {
    executor: &'s dyn Executor,
    host: &'s dyn Host,
    store: &'s str,
    connection: &'s str,
    broker: &'s dyn Broker,
    queues: &'s [QueuePlan],
}

impl Session<'_> {
    /// Reads the broker and sends what is due through it while `held`
    /// lasts.
    async fn holding(&self, held: &dyn crate::HeldLock) {
        let reading = async {
            loop {
                match self.broker.heard().await {
                    Heard::Opened {
                        session_present,
                        version,
                    } => {
                        let mut fields = serde_json::Map::new();
                        fields.insert("version".into(), version.name().into());
                        fields.insert("session_present".into(), session_present.into());
                        self.logged("mqtt.connected", fields);
                        self.subscribed(session_present).await;
                    }
                    Heard::Closed { why, misconfigured } => {
                        let mut fields = serde_json::Map::new();
                        let code = if misconfigured {
                            "misconfigured"
                        } else {
                            "unavailable"
                        };
                        fields.insert("code".into(), code.into());
                        fields.insert("message".into(), why.into());
                        self.logged("mqtt.closed", fields);
                    }
                    Heard::Skipped { topic, size } => {
                        let mut fields = serde_json::Map::new();
                        fields.insert("topic".into(), topic.into());
                        fields.insert("size".into(), size.into());
                        self.logged("mqtt.skipped", fields);
                    }
                    Heard::Message(message) => self.keep(message).await,
                }
            }
        };
        let sending = async {
            let every = jadpo_std::mqtt::LOCK_CHECK_MS / jadpo_std::mqtt::SEND_EVERY_MS;
            let mut seconds: u64 = 0;
            loop {
                self.host.sleep(jadpo_std::mqtt::SEND_EVERY_MS).await;
                seconds += 1;
                if seconds.is_multiple_of(every.max(1)) && !held.still_held().await {
                    return;
                }
                if self.broker.connected()
                    && let Some(now) = self.host.now_ms()
                {
                    crate::runner::sweep_through(self.executor, self.host, self.connection, now)
                        .await;
                }
            }
        };
        race(reading, sending).await;
    }

    fn logged(&self, event: &str, mut fields: serde_json::Map<String, serde_json::Value>) {
        fields.insert("connection".into(), self.connection.into());
        self.host.log(event, fields);
    }

    /// Subscribes a session the broker didn't keep to every filter, and
    /// one it kept to what a new build changed, then records what it is
    /// subscribed to.
    async fn subscribed(&self, session_present: bool) {
        let wanted: Vec<(Subscription, String)> = self
            .queues
            .iter()
            .filter_map(|queue| match &queue.source {
                QueueSource::Mqtt(filter) => {
                    let subscription = Subscription {
                        filter: filter.subscribed(),
                        qos: filter.qos,
                        retained: filter.retained,
                    };
                    let line = line(&subscription);
                    Some((subscription, line))
                }
                _ => None,
            })
            .collect();
        let written: Vec<String> = wanted.iter().map(|(_, line)| line.clone()).collect();
        let database = self.host.database(self.store);
        let before = match (&database, session_present) {
            (Some(database), true) => {
                match database
                    .query_once(SUBSCRIBED, &[SqlValue::Text(self.connection.to_string())])
                    .await
                {
                    Ok(rows) => rows.first().and_then(|row| match row.first() {
                        Some(SqlValue::Text(filters)) => {
                            Some(filters.lines().map(str::to_string).collect::<Vec<_>>())
                        }
                        _ => None,
                    }),
                    Err(_) => None,
                }
            }
            _ => None,
        };
        let (add, remove): (Vec<Subscription>, Vec<String>) = match &before {
            Some(before) => (
                wanted
                    .iter()
                    .filter(|(_, line)| !before.contains(line))
                    .map(|(subscription, _)| subscription.clone())
                    .collect(),
                before
                    .iter()
                    .filter_map(|line| line.split('|').next())
                    .filter(|filter| !wanted.iter().any(|(wanted, _)| wanted.filter == *filter))
                    .map(str::to_string)
                    .collect(),
            ),
            None => (
                wanted
                    .iter()
                    .map(|(subscription, _)| subscription.clone())
                    .collect(),
                Vec::new(),
            ),
        };
        if add.is_empty() && remove.is_empty() && before.is_some() {
            return;
        }
        if let Err(why) = self.broker.subscribe(&add, &remove).await {
            let mut fields = serde_json::Map::new();
            fields.insert("code".into(), "misconfigured".into());
            fields.insert("message".into(), why.into());
            self.logged("mqtt.closed", fields);
            return;
        }
        if let (Some(database), Some(now)) = (database, self.host.now_ms()) {
            let _ = database
                .query_once(
                    SUBSCRIBE,
                    &[
                        SqlValue::Text(self.connection.to_string()),
                        SqlValue::Text(written.join("\n")),
                        crate::outbox::micros(now),
                    ],
                )
                .await;
        }
    }

    /// Keeps `message` as its filter's queue's message, acknowledging it
    /// once its event commits, or once it is dropped or parked; one the
    /// store can't take closes the connection unacknowledged.
    async fn keep(&self, message: Message) {
        let Some((queue, filter)) = self.queues.iter().find_map(|queue| match &queue.source {
            QueueSource::Mqtt(filter) => jadpo_std::mqtt::levels(&filter.filter)
                .ok()
                .filter(|levels| jadpo_std::mqtt::matches(levels, &message.topic).is_some())
                .map(|_| (queue, &**filter)),
            _ => None,
        }) else {
            // A filter a session kept from before a build removed it.
            self.broker.acknowledge(&message).await;
            return;
        };
        // MQTT's way of deleting a retained message, and a retained one a
        // 3.1.1 broker sent a filter that asked for none.
        if message.payload.is_empty() || (message.retained && !filter.retained) {
            self.broker.acknowledge(&message).await;
            return;
        }
        let Some(now) = self.host.now_ms() else {
            return;
        };
        let mut ctx = system_ctx(self.executor, self.host, now);
        let taken = taken(self.executor, queue, filter, &mut ctx, &message, now).await;
        drop(ctx);
        match taken {
            Taken::Kept(deliveries) => {
                self.broker.acknowledge(&message).await;
                if !deliveries.is_empty() {
                    crate::runner::run_deferred(
                        self.executor,
                        self.host,
                        vec![crate::runner::Deferred::Deliveries(deliveries)],
                    )
                    .await;
                }
            }
            Taken::Repeat | Taken::Parked(_) => self.broker.acknowledge(&message).await,
            Taken::Left(_) => {
                let mut fields = serde_json::Map::new();
                fields.insert("code".into(), "unavailable".into());
                fields.insert(
                    "message".into(),
                    "the events store couldn't take a message, so it is left for the broker to send again"
                        .into(),
                );
                self.logged("mqtt.closed", fields);
                self.broker.release();
                self.host.sleep(jadpo_std::mqtt::SEND_EVERY_MS).await;
            }
        }
    }
}

/// How a subscription is recorded: `filter|qos|retained`.
fn line(subscription: &Subscription) -> String {
    format!(
        "{}|{}|{}",
        subscription.filter, subscription.qos, subscription.retained
    )
}

/// What `message` of `filter`'s `queue` becomes, in `ctx` at `now`.
pub async fn taken(
    executor: &dyn Executor,
    queue: &QueuePlan,
    filter: &FilterPlan,
    ctx: &mut crate::Ctx<'_>,
    message: &Message,
    now: i64,
) -> Taken {
    let lossy = String::from_utf8_lossy(&message.payload).to_string();
    if message.payload.len() > jadpo_std::mqtt::PAYLOAD_LIMIT {
        return crate::receiving::park_as(queue, ctx, &lossy, crate::receiving::TOO_LARGE).await;
    }
    let Some(body) = body(filter, &message.topic, &message.payload) else {
        return crate::receiving::park_as(queue, ctx, &lossy, crate::receiving::UNREADABLE).await;
    };
    // A message without an id of its own, at QoS 1 or 2, is told apart
    // from one the broker sends again by its packet id and digest.
    let claim = (queue.id_at.is_empty() && message.qos > 0).then(|| {
        let mut digested = message.topic.as_bytes().to_vec();
        digested.push(0);
        digested.extend_from_slice(&message.payload);
        let digest: String = jadpo_value::hash::sha256(&digested)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        (
            if message.dup { MARKED_REPEAT } else { PACKET },
            vec![
                SqlValue::Text(queue.connection.clone()),
                SqlValue::Int4(i32::from(message.packet_id)),
                SqlValue::Text(digest),
                crate::outbox::micros(now),
            ],
        )
    });
    take_claimed(executor, queue, ctx, &body, claim).await
}

/// The body of the message published to `topic` with `payload` that
/// `filter` reads: the payload's JSON object, or with `payload_field:` an
/// object of that one field, with each `{name}` level put in its field;
/// the topic wins over a member the payload also gives. `None` for a
/// payload that isn't a JSON object where one is expected, or isn't UTF-8.
pub fn body(filter: &FilterPlan, topic: &str, payload: &[u8]) -> Option<String> {
    let levels: Vec<Level> = jadpo_std::mqtt::levels(&filter.filter).ok()?;
    let given = jadpo_std::mqtt::matches(&levels, topic)?;
    let fields: Vec<&GivenField> = filter.given.iter().flatten().collect();
    let mut members: Vec<(String, String)> = Vec::new();
    let mut put = |member: &str, written: String| {
        members.retain(|(known, _)| known != member);
        members.push((member.to_string(), written));
    };
    match &filter.payload_field {
        Some(field) => {
            let text = std::str::from_utf8(payload).ok()?;
            for given in fields.iter().filter(|given| given.field == *field) {
                put(&given.member, bare(text, given.text));
            }
        }
        None => {
            let (value, numbers) = jadpo_value::json::parse(payload)?;
            let serde_json::Value::Object(object) = &value else {
                return None;
            };
            for (member, inner) in object {
                put(member, written(inner, &numbers, &mut vec![member.clone()]));
            }
        }
    }
    for (field, level) in &given {
        for given in fields.iter().filter(|given| given.field == *field) {
            put(&given.member, bare(level, given.text));
        }
    }
    let mut out = String::from("{");
    for (at, (member, value)) in members.iter().enumerate() {
        if at > 0 {
            out.push(',');
        }
        out.push_str(&serde_json::Value::String(member.clone()).to_string());
        out.push(':');
        out.push_str(value);
    }
    out.push('}');
    Some(out)
}

/// A level or bare payload as its field reads it: as text for a field its
/// contract sends as text, otherwise as JSON, or as text when it isn't
/// JSON, so its field's rule says why it was refused.
fn bare(text: &str, as_text: bool) -> String {
    if !as_text && jadpo_value::json::parse(text.as_bytes()).is_some() {
        return text.trim().to_string();
    }
    serde_json::Value::String(text.to_string()).to_string()
}

/// `value`, at `at` in its document, written as JSON with each number's
/// own text: a payload's members kept exactly as they were sent, and an
/// event's data exactly as its contract wrote it.
pub fn written(
    value: &serde_json::Value,
    numbers: &jadpo_value::json::Numbers,
    at: &mut Vec<String>,
) -> String {
    match value {
        serde_json::Value::Number(number) => numbers
            .get(at)
            .map_or_else(|| number.to_string(), str::to_string),
        serde_json::Value::Array(items) => {
            let mut out = String::from("[");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                at.push(index.to_string());
                out.push_str(&written(item, numbers, at));
                at.pop();
            }
            out.push(']');
            out
        }
        serde_json::Value::Object(members) => {
            let mut out = String::from("{");
            for (index, (member, inner)) in members.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::Value::String(member.clone()).to_string());
                out.push(':');
                at.push(member.clone());
                out.push_str(&written(inner, numbers, at));
                at.pop();
            }
            out.push('}');
            out
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jadpo_std::mqtt::GivenField;

    fn filter(
        written: &str,
        payload_field: Option<&str>,
        given: &[(&str, &str, bool)],
    ) -> FilterPlan {
        FilterPlan {
            filter: written.to_string(),
            qos: 1,
            retained: true,
            payload_field: payload_field.map(str::to_string),
            given: vec![
                given
                    .iter()
                    .map(|(field, member, text)| GivenField {
                        field: field.to_string(),
                        member: member.to_string(),
                        text: *text,
                    })
                    .collect(),
            ],
        }
    }

    #[test]
    fn a_topics_levels_join_its_payload_and_win() {
        let sensor = filter("zigbee2mqtt/{device}", None, &[("device", "device", true)]);
        assert_eq!(
            body(
                &sensor,
                "zigbee2mqtt/hall",
                br#"{"temperature": 21.50, "battery": 85, "device": "other"}"#
            )
            .as_deref(),
            Some(r#"{"battery":85,"temperature":21.50,"device":"hall"}"#)
        );
        assert_eq!(body(&sensor, "zigbee2mqtt/hall", b"ON"), None);
        assert_eq!(body(&sensor, "zigbee2mqtt/hall", b"[1]"), None);
    }

    #[test]
    fn a_bare_payload_is_read_as_text_or_as_json_by_its_field() {
        let state = filter(
            "tele/{device}/STATE",
            Some("state"),
            &[("device", "device", true), ("state", "state", true)],
        );
        assert_eq!(
            body(&state, "tele/plug-1/STATE", b"ON").as_deref(),
            Some(r#"{"state":"ON","device":"plug-1"}"#)
        );
        let level = filter(
            "power/{device}/{watts}",
            Some("on"),
            &[
                ("device", "device", true),
                ("watts", "watts", false),
                ("on", "on", false),
            ],
        );
        assert_eq!(
            body(&level, "power/plug-1/12.5", b"true").as_deref(),
            Some(r#"{"on":true,"device":"plug-1","watts":12.5}"#)
        );
        // Not JSON where the field wants it: text, which its rule refuses.
        assert_eq!(
            body(&level, "power/plug-1/many", b"true").as_deref(),
            Some(r#"{"on":true,"device":"plug-1","watts":"many"}"#)
        );
    }
}
