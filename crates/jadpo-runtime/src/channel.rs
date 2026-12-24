//! Channels (area 12, "Channels"; chunk WS2): an action's sends, kept in
//! its boundary and sent with `NOTIFY` in its transaction, so a deployable's
//! servers each hear them once it commits; who may hear one, asked at a
//! socket's upgrade, at each message and once a minute; and, in a test,
//! what was sent and what each test socket heard.

use jadpo_std::channel::{
    ChannelPlan, Hears, MAX_NOTIFY_BYTES, NOTIFY_CHANNEL, Notice, NoticeBody,
};
use jadpo_value::Value;

use crate::{Ctx, SqlValue, StoreError, Transaction};

/// One message an action sent, for after it commits.
#[derive(Clone, Debug, PartialEq)]
pub struct Sent {
    /// The channel's type's identity key, which `assert sent` names it by.
    pub key: String,
    /// Its domain and name, which a subscription names.
    pub channel: String,
    /// The key it was sent to, an `id` as text; empty without one.
    pub to: String,
    /// The frame the client is sent.
    pub frame: String,
    /// The message itself.
    pub value: Value,
}

/// The longest frame a socket is sent, as one from a client may be (area 7,
/// "The messages").
pub const MAX_FRAME_BYTES: usize = 64 * 1024;

/// The frame a message goes to the client as: `{"type": "<wire name>",
/// "id": "<uuid>", "data": {…}}`.
pub fn frame(channel: &ChannelPlan, id: &str, data: &str) -> String {
    let wire = serde_json::Value::String(channel.wire_name.clone());
    format!("{{\"type\":{wire},\"id\":\"{id}\",\"data\":{data}}}")
}

/// The key a value names, for a channel with one: an `id` as its
/// canonical text, as `text.from` gives it.
pub fn key_text(value: &Value) -> Option<String> {
    match jadpo_value::standard::from(value) {
        Ok(Value::Text(text)) => Some(text.to_string()),
        _ => None,
    }
}

/// Whether `message` is too long for `NOTIFY`, so it is kept as a row the
/// notification names.
pub(crate) fn kept_as_row(message: &Sent) -> bool {
    Notice {
        channel: message.channel.clone(),
        key: message.to.clone(),
        body: NoticeBody::Frame(message.frame.clone()),
    }
    .payload()
    .len()
        > MAX_NOTIFY_BYTES
}

const NOTIFY: &str = "SELECT pg_notify($1, $2)";
const KEEP: &str = "INSERT INTO jadpo_channel_messages (id, frame, kept_at) VALUES ($1, $2, $3)";
/// What the tick deletes: each message kept as a row past
/// [`jadpo_std::channel::KEPT_MS`].
pub const SWEEP: &str = "DELETE FROM jadpo_channel_messages WHERE kept_at < $1";
/// What a server reads a message kept as a row with.
pub const READ_KEPT: &str = "SELECT frame FROM jadpo_channel_messages WHERE id = $1";

/// Sends each of `sent` with `NOTIFY` in `transaction`, so it goes only if
/// the transaction commits: its frame in the notification, or, past what
/// `NOTIFY` takes, kept as a row the notification names. `ids` gives a
/// kept row its id, and `now` is the host's time in milliseconds.
pub(crate) async fn notify(
    transaction: &mut dyn Transaction,
    sent: &[Sent],
    ids: &mut dyn FnMut() -> Option<[u8; 16]>,
    now: i64,
) -> Result<(), StoreError> {
    for message in sent {
        let mut notice = Notice {
            channel: message.channel.clone(),
            key: message.to.clone(),
            body: NoticeBody::Frame(message.frame.clone()),
        };
        let mut payload = notice.payload();
        if payload.len() > MAX_NOTIFY_BYTES {
            let Some(id) = ids() else {
                return Err(StoreError::Fault(
                    "no random bytes for a channel message's identity".into(),
                ));
            };
            transaction
                .execute(
                    KEEP,
                    &[
                        SqlValue::Uuid(id),
                        SqlValue::Text(message.frame.clone()),
                        SqlValue::Timestamp(now.saturating_mul(1000)),
                    ],
                )
                .await?;
            notice.body = NoticeBody::Row(crate::uuid_text(&id));
            payload = notice.payload();
        }
        transaction
            .execute(
                NOTIFY,
                &[
                    SqlValue::Text(NOTIFY_CHANNEL.to_string()),
                    SqlValue::Text(payload),
                ],
            )
            .await?;
    }
    Ok(())
}

/// Whether the caller signed in on `ctx` may hear `channel` at `key`, by
/// who it lets in (area 9, "Who may subscribe to a channel"): the record
/// its key names found as the caller, or its line's gate. `Err` when it
/// can't be told, a store that can't be reached, which the next check
/// tries again.
pub(crate) async fn hears(
    ctx: &mut Ctx<'_>,
    json: crate::JsonCodecs<'_>,
    channel: &ChannelPlan,
    key: Option<&Value>,
) -> Result<bool, ()> {
    match &channel.hears {
        Hears::Nobody => Ok(false),
        Hears::Gate(gate) => match crate::admit(ctx, gate, 0).await {
            crate::Stored::Value(_) => Ok(true),
            crate::Stored::Failed(_) => Ok(false),
            _ => Err(()),
        },
        Hears::Record(read) => {
            let Some(key) = key else {
                return Ok(false);
            };
            match crate::read::read_detached(ctx, read, json, std::slice::from_ref(key), 0).await {
                Ok(crate::read::Found::Value(_)) => Ok(true),
                Ok(_) => Ok(false),
                Err(crate::read::Interrupt::Failed(_)) => Ok(false),
                Err(_) => Err(()),
            }
        }
    }
}
