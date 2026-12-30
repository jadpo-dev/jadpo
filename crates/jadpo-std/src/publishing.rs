//! Events published outward, as plain data (area 12, "Where events
//! travel"; area 16, "Outgoing webhooks"): what `application {
//! publishing: }` chooses, each chosen event's delivery to its connection,
//! and the form it leaves the app in, which both executors and every host
//! share.
//!
//! A published event leaves through a connection with `driver:
//! Driver.webhook`, one address the operator gives: an HTTPS `POST` of
//! [`body`], signed as Standard Webhooks signs (`webhook-id`,
//! `webhook-timestamp`, `webhook-signature: v1,<Base64>`), the HMAC-SHA-256
//! of `<id>.<timestamp>.<body>` under the connection's secret, with the
//! trace context of the work that delivers it in `traceparent`. Its id is
//! the event's own, the same on every attempt, so a receiver keeps it once.

use serde::Serialize;

/// The capability's one operation: hand one event outward.
pub const PUBLISH: &str = "publish";

/// What a delivery hands the connection's driver, a record of
/// [`PublishedEvent`]'s fields.
pub const PUBLISHED_EVENT: &str = "PublishedEvent";

/// The longest a receiver is waited for, each attempt: an answer that
/// hasn't come by then is tried again under the same id.
pub const TIMEOUT_MS: u64 = 15_000;

/// The identity key of the subscriber that publishes the event whose key
/// is `event` through `connection`: `publish partner_hooks type
/// planning.TodoCompleted`.
pub fn subscriber(connection: &str, event: &str) -> String {
    format!("publish {connection} {event}")
}

/// The type a published event is named by when its declaration gives no
/// `wire_name:`: its identity key without the kind, `planning.TodoCompleted`.
pub fn default_type(event_key: &str) -> String {
    event_key
        .split_once(' ')
        .map_or(event_key, |(_, name)| name)
        .to_string()
}

/// The body a published event is sent as: its id, its type and its
/// payload, the event's contract JSON, in that order.
pub fn body(id: &str, type_name: &str, data: &str) -> String {
    let id = serde_json::Value::String(id.to_string()).to_string();
    let type_name = serde_json::Value::String(type_name.to_string()).to_string();
    format!("{{\"id\":{id},\"type\":{type_name},\"data\":{data}}}")
}

/// The address a connection with `driver: Driver.webhook` posts to, and
/// the secret its deliveries are signed with (area 16, "Outgoing
/// webhooks"): `url:`, written or a setting's number, and `secret:`, a
/// secret setting's number, never read by code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct WebhookTarget {
    pub url: crate::connections::Said,
    pub secret: u32,
}

/// A queue on Cloudflare Queues the app publishes to (area 11, "The
/// Cloudflare Queues driver"; chunk J5): the connection gives `queue:`
/// alone, and the Worker sends to it through a producer binding of its
/// own, which `jadpo build` writes into the Wrangler file under `queues: {
/// producers }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct QueueProducer {
    /// Its name in Cloudflare, `parcel-events`.
    pub queue: String,
    /// The producer binding's name in the Worker's `env`:
    /// [`producer_binding`]'s.
    pub binding: String,
}

/// The producer binding a connection sends to its queue through: the
/// connection's name in capitals, `PARTNER_QUEUE`, as a rate-limiting
/// binding's is named for its connection.
pub fn producer_binding(connection: &str) -> String {
    connection.to_ascii_uppercase()
}

/// What a queue the app publishes to is sent for one event (chunk J5): its
/// [`body`], with the delivering work's `traceparent` as a member of its
/// own after the payload when there is one, as CloudEvents' distributed
/// tracing extension carries it, since a queue's message has no headers.
/// Sent as JSON, so a Worker consuming the queue is handed the object.
pub fn queue_message(body: &str, traceparent: Option<&str>) -> String {
    match (traceparent, body.strip_suffix('}')) {
        (Some(traceparent), Some(open)) => {
            let traceparent = serde_json::Value::String(traceparent.to_string()).to_string();
            format!("{open},\"traceparent\":{traceparent}}}")
        }
        _ => body.to_string(),
    }
}

/// The Wrangler file's producers for `producers` (chunk J5): each its
/// `binding` and its `queue`, as Wrangler names them.
pub fn wrangler_producers<'a>(
    producers: impl IntoIterator<Item = &'a QueueProducer>,
) -> Vec<serde_json::Value> {
    producers
        .into_iter()
        .map(|producer| {
            serde_json::json!({
                "binding": producer.binding,
                "queue": producer.queue,
            })
        })
        .collect()
}

/// How a connection to a package publishes each event (area 11, "How a
/// package provides a capability"; chunk J5b): the operation its
/// `provide publishing` maps `publish:` onto, by name and by its number in
/// the plan's provider operations, and that operation's input, made from
/// the event as data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PackagePublish {
    /// `messages.send_message`.
    pub operation: String,
    pub called: u32,
    /// Each field of its input, by its spelling on the wire.
    pub input: Vec<(String, PublishInput)>,
}

/// What a package's mapping gives one field of its publishing operation's
/// input.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum PublishInput {
    /// A part of the event, as text or as its UTF-8 bytes.
    Event(EventPart, PartForm),
    /// The value of the setting numbered here, from the connection's
    /// setting of the package.
    Setting(u32),
    Text(String),
    Int(i64),
    Bool(bool),
    /// An object's fields, by their wire names.
    Object(Vec<(String, PublishInput)>),
    /// The one item of a list of objects, its fields by their wire names.
    One(Vec<(String, PublishInput)>),
}

/// A part of a published event a package's mapping sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum EventPart {
    /// `event.id`: its id, the same on every attempt.
    Id,
    /// `event.type`: the type it is named by outside.
    Type,
    /// `event.message`: [`queue_message`], what a queue is sent for it.
    Message,
}

/// How a part is sent: as text, or as its UTF-8 bytes, which the wire
/// carries in Base64.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum PartForm {
    Text,
    Bytes,
}

/// One event `publishing:` chooses for one connection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct PublishedPlan {
    /// The connection it leaves through.
    pub connection: String,
    /// The event type's identity key.
    pub event: String,
    /// The type it is named by outside: its `wire_name:`, or
    /// [`default_type`].
    pub type_name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_published_event_is_named_by_its_key_without_the_kind() {
        assert_eq!(
            default_type("type planning.TodoCompleted"),
            "planning.TodoCompleted"
        );
        assert_eq!(
            default_type("jadpo.AuditEntryRecorded"),
            "jadpo.AuditEntryRecorded"
        );
    }

    #[test]
    fn a_queue_message_carries_the_trace_after_the_payload() {
        let body = body("4f0c", "parcel.packed", "{\"label\":\"a\"}");
        assert_eq!(
            queue_message(
                &body,
                Some("00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01")
            ),
            "{\"id\":\"4f0c\",\"type\":\"parcel.packed\",\"data\":{\"label\":\"a\"},\"traceparent\":\"00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01\"}"
        );
        // Without a trace, the body as a webhook sends it.
        assert_eq!(queue_message(&body, None), body);
        let parsed: serde_json::Value =
            serde_json::from_str(&queue_message(&body, Some("t"))).expect("JSON");
        assert_eq!(parsed["data"]["label"], "a");
    }

    #[test]
    fn a_producer_is_bound_by_its_connections_name_in_capitals() {
        assert_eq!(producer_binding("partner_queue"), "PARTNER_QUEUE");
        let producer = QueueProducer {
            queue: "parcel-events".into(),
            binding: producer_binding("partner_queue"),
        };
        assert_eq!(
            wrangler_producers([&producer]),
            [serde_json::json!({"binding": "PARTNER_QUEUE", "queue": "parcel-events"})]
        );
    }

    #[test]
    fn its_body_holds_its_id_type_and_payload_in_order() {
        assert_eq!(
            body("4f0c", "planning.TodoCompleted", "{\"todo_id\":\"a\"}"),
            "{\"id\":\"4f0c\",\"type\":\"planning.TodoCompleted\",\"data\":{\"todo_id\":\"a\"}}"
        );
        // Text that needs escaping is escaped.
        assert_eq!(
            body("a\"b", "t", "null"),
            "{\"id\":\"a\\\"b\",\"type\":\"t\",\"data\":null}"
        );
    }
}
