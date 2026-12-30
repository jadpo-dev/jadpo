//! Channels (area 12, "Channels"; chunk WS2): what the runtime sends an
//! action's messages with once it commits, and who may hear each one on a
//! `WEBSOCKET` route that subscribes to it.

use crate::http::Arg;
use crate::policy::Gate;
use crate::read::ReadPlan;

/// Every channel, and the socket routes that hear one.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ChannelsPlan {
    /// In name order.
    pub channels: Vec<ChannelPlan>,
    /// Each `WEBSOCKET` route's `subscribe:`, by its route's key.
    pub subscribed: Vec<Subscription>,
    /// The stores an action sends from, its events' store, which each
    /// server listens on for what is sent (chunk WS2).
    #[serde(default)]
    pub stores: Vec<String>,
}

impl ChannelsPlan {
    /// The channel named `name`, its domain and name:
    /// `devices.LampCommands`.
    pub fn channel(&self, name: &str) -> Option<&ChannelPlan> {
        self.channels.iter().find(|channel| channel.name == name)
    }

    /// The channel whose type's identity key is `key`.
    pub fn keyed(&self, key: &str) -> Option<&ChannelPlan> {
        self.channels.iter().find(|channel| channel.key == key)
    }

    /// What the socket route whose identity key is `route` hears, with
    /// its channel.
    pub fn subscription(&self, route: &str) -> Option<(&Subscription, &ChannelPlan)> {
        let subscription = self
            .subscribed
            .iter()
            .find(|subscription| subscription.route == route)?;
        let channel = self.channel(&subscription.channel)?;
        Some((subscription, channel))
    }
}

/// One channel.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ChannelPlan {
    /// Its type's identity key, which a send's site names it by.
    pub key: String,
    /// Its domain and name, `devices.LampCommands`: what its messages
    /// between servers carry, and what a socket's subscription names.
    pub name: String,
    /// The `type` its messages carry to the client: its `wire_name:`, or
    /// its domain and name.
    pub wire_name: String,
    /// Its message type's number in the plan's JSON table, which a message
    /// is written to the client as.
    pub message: u32,
    /// Whether it is split by a record's `id`, `key:`.
    pub keyed: bool,
    /// Who may hear it.
    pub hears: Hears,
}

/// Who may hear a channel (area 9, "Who may subscribe to a channel"),
/// asked at the upgrade, at each message and once a minute.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Hears {
    /// A channel keyed by a record's `id`: a caller hears a key when this
    /// read, the record by `id` held to its `read:` grants or to the
    /// channel's line under `channels:`, finds it.
    Record(Box<ReadPlan>),
    /// A channel without a key: who its line under `channels:` lets in.
    Gate(Gate),
    /// Nobody, where the plan couldn't say who may.
    Nobody,
}

/// A socket route's `subscribe:`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct Subscription {
    /// The route's identity key: `route WEBSOCKET /lamps/{lamp}/live`.
    pub route: String,
    /// Its channel's domain and name.
    pub channel: String,
    /// Where its key comes from, a placeholder or the caller; `None` for a
    /// channel without one.
    pub key: Option<Arg>,
}

/// The PostgreSQL channel a message goes between a deployable's servers
/// on, with `NOTIFY` in the sending action's transaction.
pub const NOTIFY_CHANNEL: &str = "jadpo_channels";

/// The longest payload `NOTIFY` takes: PostgreSQL's is shorter than 8,000
/// bytes. A message past it is kept as a row of
/// [`crate::system::CHANNEL_MESSAGES`], which its notification names.
pub const MAX_NOTIFY_BYTES: usize = 7_999;

/// How long a message kept as a row is kept before the tick deletes it,
/// in milliseconds: long past every server reading it.
pub const KEPT_MS: i64 = 5 * 60 * 1_000;

/// The most messages one action sends.
pub const MAX_SENDS: usize = 1_000;

/// A message between servers: its channel, its key (empty without one)
/// and what the client is sent, the frame itself or the id of the row
/// holding it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub channel: String,
    pub key: String,
    pub body: NoticeBody,
}

/// What a [`Notice`] carries of its frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoticeBody {
    /// The frame, as the client is sent it.
    Frame(String),
    /// The id of the [`crate::system::CHANNEL_MESSAGES`] row holding it,
    /// as text.
    Row(String),
}

impl Notice {
    /// The `NOTIFY` payload: a line saying which body it carries, then
    /// the channel, the key and the body, one to a line. A channel's name
    /// and a key hold no line break, and a frame is JSON written compactly,
    /// which holds none either.
    pub fn payload(&self) -> String {
        let (kind, body) = match &self.body {
            NoticeBody::Frame(frame) => ("f", frame.as_str()),
            NoticeBody::Row(id) => ("r", id.as_str()),
        };
        format!("{kind}\n{}\n{}\n{body}", self.channel, self.key)
    }

    /// A payload read back; `None` for one no server of this build wrote.
    pub fn read(payload: &str) -> Option<Notice> {
        let mut lines = payload.splitn(4, '\n');
        let kind = lines.next()?;
        let channel = lines.next()?.to_string();
        let key = lines.next()?.to_string();
        let body = lines.next()?.to_string();
        let body = match kind {
            "f" => NoticeBody::Frame(body),
            "r" => NoticeBody::Row(body),
            _ => return None,
        };
        Some(Notice { channel, key, body })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_reads_back_as_it_was_written() {
        for body in [
            NoticeBody::Frame(
                r#"{"type":"devices.LampCommands","id":"x","data":{"on":true}}"#.into(),
            ),
            NoticeBody::Row("0190a4a8-0000-7000-8000-000000000000".into()),
        ] {
            let notice = Notice {
                channel: "devices.LampCommands".into(),
                key: "0190a4a8-0000-7000-8000-000000000001".into(),
                body,
            };
            assert_eq!(Notice::read(&notice.payload()), Some(notice));
        }
        assert_eq!(Notice::read("x\na\nb\nc"), None);
        assert_eq!(Notice::read("f\na"), None);
    }
}
