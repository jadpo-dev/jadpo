//! A connection with `driver: Driver.mqtt`, as plain data (area 11, "The
//! MQTT driver" and "How the MQTT driver holds its session"; chunk WS5):
//! the broker's address, whether it is on a private network, how it is
//! secured, the name the broker knows this deployment by, the credential
//! it signs in with, the version it speaks, and the topics events are
//! published to. The checker reads these from `app.jadpo`; the driver
//! (`jadpo_drivers::mqtt`) is built from them, and one server of a
//! deployable holds its session.
//!
//! Topic filters and topics are read here, once, for the checker and the
//! runtime alike: [`levels`] reads a filter `receiving:` maps, [`topic`]
//! a topic `publishing:` builds, [`matches`] says what a topic's levels
//! give a filter's fields, and [`overlap`] whether one topic could match
//! two filters.

use serde::Serialize;

use crate::MqttVersion;
use crate::connections::{DatabaseTls, Said};

/// One connection with `driver: Driver.mqtt`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct MqttPlan {
    /// `address:`, the broker's `mqtts://` address, or `mqtt://` to this
    /// machine or with `tls: false`.
    pub address: Said,
    /// `private_network: true`: only private addresses are connected to,
    /// never public or link-local ones; otherwise only public ones. This
    /// machine either way.
    pub private_network: bool,
    /// How it is secured, as a database connection is: TLS against the
    /// roots, against `authority:`'s certificate, or `tls: false`.
    pub tls: DatabaseTls,
    /// `client_id:`, the name the broker knows this deployment by.
    pub client_id: Said,
    /// `credential: { username: password: }`, sent once as it connects.
    pub credential: Option<MqttCredential>,
    /// `version:`, when it pins one.
    pub version: Option<MqttVersion>,
    /// The topics `publishing:` sends its events to.
    pub publishing: Vec<TopicPlan>,
}

/// What an MQTT connection signs in with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct MqttCredential {
    pub username: Said,
    /// The secret setting's number, never read by code.
    pub password: u32,
}

/// One topic `publishing:` sends events to, `cmnd/{device}/POWER`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct TopicPlan {
    /// The topic as written, each `{name}` level filled from the event's
    /// field of that name.
    pub topic: String,
    /// `payload_field:`, the one field the payload is, by name.
    pub payload_field: Option<String>,
    /// `qos:`, 1 when left out.
    pub qos: u8,
    /// `retain: true`.
    pub retain: bool,
    /// The events sent there.
    pub events: Vec<TopicEvent>,
}

/// An event a publishing topic sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct TopicEvent {
    /// The type it is named by outside, as a delivery's [`crate::publishing`]
    /// body names it: how a delivery finds its topic.
    pub type_name: String,
    /// Each field the topic's levels and `payload_field:` name, with the
    /// member its data is written as: its `wire_name:` in a package's
    /// event, its own name otherwise.
    pub members: Vec<(String, String)>,
}

/// A topic filter `receiving:` maps, as the runtime reads its messages
/// (`QueueSource::Mqtt`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct FilterPlan {
    /// The filter as written, `zigbee2mqtt/{device}`: each `{name}` level
    /// is subscribed to as `+`.
    pub filter: String,
    /// `qos:`, the most the broker is asked for: 1 when left out.
    pub qos: u8,
    /// Whether the broker sends a new subscription the message it keeps
    /// on each topic: `retained: false` asks for none.
    pub retained: bool,
    /// `payload_field:`, the one field a bare payload is, by name.
    pub payload_field: Option<String>,
    /// For each event the filter lists, in its queue's order, the fields
    /// the topic's levels and `payload_field:` give.
    pub given: Vec<Vec<GivenField>>,
}

/// A field a topic's level or a bare payload gives an event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct GivenField {
    /// Its name in Jadpo.
    pub field: String,
    /// The member its event is read from: its `wire_name:` in a package's
    /// event, its own name otherwise.
    pub member: String,
    /// Whether the contract sends it as text, so a level or bare payload
    /// is given as it is; otherwise it is read as JSON.
    pub text: bool,
}

impl MqttPlan {
    /// The settings it is built from, by number.
    pub fn settings(&self) -> Vec<u32> {
        let authority = match self.tls {
            DatabaseTls::Authority(at) => Some(at),
            DatabaseTls::Roots | DatabaseTls::Off => None,
        };
        let credential = match &self.credential {
            None => Vec::new(),
            Some(credential) => credential
                .username
                .setting()
                .into_iter()
                .chain([credential.password])
                .collect(),
        };
        self.address
            .setting()
            .into_iter()
            .chain(authority)
            .chain(self.client_id.setting())
            .chain(credential)
            .collect()
    }
}

impl FilterPlan {
    /// What the broker is asked to subscribe to: each `{name}` level as
    /// `+`.
    pub fn subscribed(&self) -> String {
        subscribed(&self.filter)
    }
}

/// The keep-alive Jadpo asks for, in seconds, unless an MQTT 5 broker
/// gives its own.
pub const KEEP_ALIVE_SECONDS: u16 = 30;

/// How long the broker may say nothing, not even a ping's answer, before
/// Jadpo connects again.
pub const SILENCE_MS: u64 = 90_000;

/// The first wait before a connection that closed is opened again,
/// doubled after each failed try up to [`LONGEST_WAIT_MS`], at a random
/// point within each wait.
pub const FIRST_WAIT_MS: u64 = 1_000;
pub const LONGEST_WAIT_MS: u64 = 60_000;

/// How long an MQTT 5 broker is asked to keep the session after the
/// connection drops: an hour, long enough for a deploy or a restart.
pub const SESSION_EXPIRY_SECONDS: u32 = 3_600;

/// How many messages an MQTT 5 broker may send that Jadpo hasn't
/// acknowledged: Jadpo keeps one at a time.
pub const RECEIVE_MAXIMUM: u16 = 10;

/// The largest packet an MQTT 5 broker is told Jadpo takes: 1 MiB. On
/// 3.1.1 a larger one is read past. Either is logged, never kept.
pub const MAXIMUM_PACKET: u32 = 1024 * 1024;

/// The largest payload kept as an event: one larger is parked
/// `too_large`, as a queue's message is.
pub const PAYLOAD_LIMIT: usize = 64 * 1024;

/// How often the server holding a session checks it still holds its
/// lock, and the others try to take it: within ten seconds of the holder
/// stopping, another holds it.
pub const LOCK_CHECK_MS: u64 = 5_000;

/// How often the server holding a session sends what waits for it.
pub const SEND_EVERY_MS: u64 = 1_000;

/// The longest `expires_after:` a publishing entry may give: a delivery
/// is retried for 24 hours.
pub const EXPIRES_MAX_MS: u64 = 24 * 60 * 60 * 1000;

/// The longest a `client_id:` may be.
pub const CLIENT_ID_MAX: usize = 64;

/// The identity of the lock in the events store whose holder holds the
/// session of connection `connection`, as the WebSocket driver's is named.
pub fn lock_key(connection: &str) -> i64 {
    // FNV-1a, fixed here, so every server and release names the same lock.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in b"jadpo mqtt ".iter().chain(connection.as_bytes()) {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    i64::from_ne_bytes(hash.to_ne_bytes())
}

/// Whether `text` is a `client_id:`: 1 to 64 letters, digits, `-` and `_`.
pub fn client_id_ok(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= CLIENT_ID_MAX
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A broker's address, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokerAddress {
    /// `mqtts://`, rather than `mqtt://`.
    pub secure: bool,
    /// Its host, an IPv6 address without its brackets.
    pub host: String,
    pub port: u16,
}

/// `text` read as a broker's address: `mqtts://` or `mqtt://`, a host and
/// a port when it isn't the scheme's (8883 and 1883); no user, password,
/// path, query or fragment. Why not, never the text itself, when it
/// doesn't read.
pub fn address(text: &str) -> Result<BrokerAddress, String> {
    let text = text.trim();
    let (secure, rest) = if let Some(rest) = text.strip_prefix("mqtts://") {
        (true, rest)
    } else if let Some(rest) = text.strip_prefix("mqtt://") {
        (false, rest)
    } else {
        return Err("it isn't an `mqtts://` or `mqtt://` address".to_string());
    };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.contains(['/', '?', '#']) {
        return Err("it has a path, which a broker's address never has".to_string());
    }
    if rest.contains('@') {
        return Err(
            "it names a user, which is sent as `credential:`, never in the address".to_string(),
        );
    }
    let (host, port) = if let Some(after) = rest.strip_prefix('[') {
        let Some((host, after)) = after.split_once(']') else {
            return Err("its IPv6 address has no closing `]`".to_string());
        };
        let port = match after.strip_prefix(':') {
            Some(port) => Some(port),
            None if after.is_empty() => None,
            None => return Err("its port doesn't read".to_string()),
        };
        (host.to_string(), port)
    } else {
        match rest.rsplit_once(':') {
            Some((host, port)) => (host.to_string(), Some(port)),
            None => (rest.to_string(), None),
        }
    };
    if host.is_empty() || host.chars().any(char::is_whitespace) {
        return Err("it names no host".to_string());
    }
    let port = match port {
        None => {
            if secure {
                8883
            } else {
                1883
            }
        }
        Some(port) => match port.parse::<u16>() {
            Ok(port) if port > 0 => port,
            _ => return Err("its port isn't a port".to_string()),
        },
    };
    Ok(BrokerAddress { secure, host, port })
}

/// One level of a topic filter or of a topic `publishing:` builds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Level {
    /// Written out: matched as it is.
    Text(String),
    /// `+`: any one level.
    One,
    /// `#`, the last level: any number of levels, none included.
    Rest,
    /// `{name}`: one level, as `+`, put in the event's field `name`.
    Field(String),
}

/// Why a filter or topic doesn't read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LevelProblem {
    /// It is empty.
    Empty,
    /// `#` somewhere other than alone in the last level.
    Rest,
    /// A wildcard or `{name}` sharing a level with other characters.
    Shared(String),
    /// `{}` with no field's name in it, or one that isn't a name.
    Name(String),
    /// The same `{name}` in two levels.
    Twice(String),
    /// A wildcard in a topic `publishing:` builds.
    Wildcard,
    /// `$share/`, a shared subscription.
    ShareGroup,
    /// A character MQTT never takes in a topic, the null character.
    Null,
}

fn field_name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// `filter`'s levels, as `receiving:` writes a topic filter.
pub fn levels(filter: &str) -> Result<Vec<Level>, LevelProblem> {
    if filter.is_empty() {
        return Err(LevelProblem::Empty);
    }
    if filter.contains('\0') {
        return Err(LevelProblem::Null);
    }
    if filter.starts_with("$share/") {
        return Err(LevelProblem::ShareGroup);
    }
    let parts: Vec<&str> = filter.split('/').collect();
    let mut out = Vec::with_capacity(parts.len());
    let mut named: Vec<String> = Vec::new();
    for (at, part) in parts.iter().enumerate() {
        let level = match *part {
            "#" if at + 1 == parts.len() => Level::Rest,
            "#" => return Err(LevelProblem::Rest),
            "+" => Level::One,
            part if part.starts_with('{') && part.ends_with('}') && part.len() >= 2 => {
                let name = &part[1..part.len() - 1];
                if !field_name_ok(name) {
                    return Err(LevelProblem::Name(part.to_string()));
                }
                if named.iter().any(|known| known == name) {
                    return Err(LevelProblem::Twice(name.to_string()));
                }
                named.push(name.to_string());
                Level::Field(name.to_string())
            }
            part if part.contains('#') => return Err(LevelProblem::Rest),
            part if part.contains(['+', '{', '}']) => {
                return Err(LevelProblem::Shared(part.to_string()));
            }
            part => Level::Text(part.to_string()),
        };
        out.push(level);
    }
    Ok(out)
}

/// `topic`'s levels, as `publishing:` writes a topic: no wildcards, each
/// `{name}` filled from the event's field.
pub fn topic(topic: &str) -> Result<Vec<Level>, LevelProblem> {
    if topic.contains(['+', '#']) {
        return Err(LevelProblem::Wildcard);
    }
    levels(topic)
}

/// `filter` as the broker is asked to subscribe to it: each `{name}`
/// level as `+`.
pub fn subscribed(filter: &str) -> String {
    filter
        .split('/')
        .map(|part| {
            if part.starts_with('{') && part.ends_with('}') && part.len() >= 2 {
                "+"
            } else {
                part
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// The fields `filter`'s `{name}` levels name, in order.
pub fn fields(filter: &[Level]) -> Vec<&str> {
    filter
        .iter()
        .filter_map(|level| match level {
            Level::Field(name) => Some(name.as_str()),
            _ => None,
        })
        .collect()
}

/// Whether `topic` matches `filter`, as MQTT matches one, and if so what
/// each `{name}` level gives: a filter that starts with a wildcard never
/// matches a topic that starts with `$`.
pub fn matches(filter: &[Level], topic: &str) -> Option<Vec<(String, String)>> {
    let parts: Vec<&str> = topic.split('/').collect();
    if topic.starts_with('$')
        && matches!(
            filter.first(),
            Some(Level::One | Level::Rest | Level::Field(_))
        )
    {
        return None;
    }
    let mut given = Vec::new();
    for (at, level) in filter.iter().enumerate() {
        match level {
            Level::Rest => return Some(given),
            Level::One => {
                parts.get(at)?;
            }
            Level::Field(name) => given.push((name.clone(), (*parts.get(at)?).to_string())),
            Level::Text(text) => {
                if parts.get(at) != Some(&text.as_str()) {
                    return None;
                }
            }
        }
    }
    (parts.len() == filter.len()).then_some(given)
}

/// Whether some topic matches both `a` and `b`.
pub fn overlap(a: &[Level], b: &[Level]) -> bool {
    let wild =
        |level: Option<&Level>| matches!(level, Some(Level::One | Level::Rest | Level::Field(_)));
    let dollar =
        |level: Option<&Level>| matches!(level, Some(Level::Text(text)) if text.starts_with('$'));
    // A filter starting with a wildcard never matches a `$` topic.
    if (wild(a.first()) && dollar(b.first())) || (wild(b.first()) && dollar(a.first())) {
        return false;
    }
    fn walk(a: &[Level], b: &[Level]) -> bool {
        match (a.split_first(), b.split_first()) {
            (Some((Level::Rest, _)), _) | (_, Some((Level::Rest, _))) => true,
            (None, None) => true,
            (None, Some(_)) | (Some(_), None) => false,
            (Some((Level::Text(x), _)), Some((Level::Text(y), _))) if x != y => false,
            (Some((_, a)), Some((_, b))) => walk(a, b),
        }
    }
    walk(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(filter: &str) -> Vec<Level> {
        levels(filter).unwrap()
    }

    #[test]
    fn an_address_reads_as_its_scheme_host_and_port() {
        assert_eq!(
            address("mqtts://broker.lan"),
            Ok(BrokerAddress {
                secure: true,
                host: "broker.lan".into(),
                port: 8883
            })
        );
        assert_eq!(address("mqtt://10.0.0.2").unwrap().port, 1883);
        assert_eq!(address("mqtt://[::1]:1884/").unwrap().host, "::1");
        for refused in [
            "https://broker",
            "mqtts://",
            "mqtts://broker/topic",
            "mqtts://broker:0",
            "mqtt://broker?x=1",
        ] {
            assert!(address(refused).is_err(), "{refused}");
        }
        let why = address("mqtts://sam:hunter2@broker").unwrap_err();
        assert!(!why.contains("hunter2"), "{why}");
    }

    #[test]
    fn a_filter_reads_as_levels_and_wildcards_stand_alone() {
        assert_eq!(
            read("zigbee2mqtt/{device}"),
            [
                Level::Text("zigbee2mqtt".into()),
                Level::Field("device".into())
            ]
        );
        assert_eq!(
            read("tele/+/#"),
            [Level::Text("tele".into()), Level::One, Level::Rest]
        );
        assert_eq!(levels("a/#/b"), Err(LevelProblem::Rest));
        assert_eq!(levels("a/b#"), Err(LevelProblem::Rest));
        assert_eq!(levels("a/x+"), Err(LevelProblem::Shared("x+".into())));
        assert_eq!(levels("a/{x}y"), Err(LevelProblem::Shared("{x}y".into())));
        assert_eq!(levels("a/{}"), Err(LevelProblem::Name("{}".into())));
        assert_eq!(levels("{a}/{a}"), Err(LevelProblem::Twice("a".into())));
        assert_eq!(levels("$share/g/t"), Err(LevelProblem::ShareGroup));
        assert_eq!(levels(""), Err(LevelProblem::Empty));
        assert_eq!(topic("cmnd/+/POWER"), Err(LevelProblem::Wildcard));
        assert!(topic("cmnd/{device}/POWER").is_ok());
        assert_eq!(
            subscribed("shellies/{device}/relay/0"),
            "shellies/+/relay/0"
        );
    }

    #[test]
    fn a_topic_matches_a_filter_and_gives_its_fields() {
        let filter = read("zigbee2mqtt/{device}");
        assert_eq!(
            matches(&filter, "zigbee2mqtt/hall"),
            Some(vec![("device".into(), "hall".into())])
        );
        assert_eq!(matches(&filter, "zigbee2mqtt/hall/set"), None);
        assert_eq!(matches(&filter, "zigbee2mqtt"), None);
        assert_eq!(matches(&read("a/#"), "a"), Some(vec![]));
        assert_eq!(matches(&read("a/#"), "a/b/c"), Some(vec![]));
        assert_eq!(matches(&read("#"), "$SYS/uptime"), None);
        assert_eq!(matches(&read("$SYS/#"), "$SYS/uptime"), Some(vec![]));
        assert_eq!(matches(&read("a/+/c"), "a//c"), Some(vec![]));
    }

    #[test]
    fn two_filters_overlap_when_one_topic_matches_both() {
        let overlaps = |a: &str, b: &str| overlap(&read(a), &read(b));
        assert!(overlaps("tele/{device}/STATE", "tele/#"));
        assert!(overlaps("a/+", "a/b"));
        assert!(overlaps("a/#", "a"));
        assert!(overlaps("+/b", "a/+"));
        assert!(!overlaps("a/b", "a/c"));
        assert!(!overlaps("a/+", "a/b/c"));
        assert!(!overlaps("#", "$SYS/#"));
        assert!(!overlaps(
            "zigbee2mqtt/{device}",
            "shellies/{device}/relay/0"
        ));
    }

    #[test]
    fn a_client_id_is_letters_digits_dashes_and_underscores() {
        assert!(client_id_ok("home-app_production"));
        assert!(!client_id_ok(""));
        assert!(!client_id_ok("home app"));
        assert!(!client_id_ok(&"x".repeat(65)));
    }

    #[test]
    fn each_connection_has_a_lock_of_its_own() {
        assert_eq!(lock_key("broker"), lock_key("broker"));
        assert_ne!(lock_key("broker"), lock_key("porch"));
        assert_ne!(lock_key("broker"), crate::websocket::lock_key("broker"));
    }
}
