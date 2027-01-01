//! A connection with `driver: Driver.matter`, as plain data (area 11,
//! "Matter devices"; chunk MT1): the setting holding the fabric's keys,
//! the name other apps show for the app among a device's controllers, the
//! network interface devices are found on, and whether devices with the
//! CSA's test certificates may join (chunk MT2). The checker reads these
//! from `app.jadpo`; the native host's controller (`jadpo-matter`) is
//! built from them.
//!
//! Of a deployable's servers one holds the fabric, by a lock in the events
//! store ([`lock_key`]); the others wait as standbys, not ready and
//! serving nothing, and take it within ten seconds of its holder stopping.

pub mod dataset;
pub mod setup_code;

/// The Matter data model Jadpo follows: each cluster's attributes,
/// commands and types, and how a unit's values are typed.
pub use jadpo_std_data::matter as data;
/// The clusters, features and device types Jadpo knows, from Matter 1.6.
pub use jadpo_std_data::matter::model;

use serde::Serialize;

use crate::connections::Said;

/// One connection with `driver: Driver.matter`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct MatterPlan {
    /// `fabric:`, the `Matter.Fabric` setting's number: secret, read only
    /// by the controller.
    pub fabric: u32,
    /// `label:`, or the application's name: what other apps show for this
    /// one among a device's controllers, at most [`LABEL_MAX`] characters.
    pub label: String,
    /// `interface:`, the network interface devices are found on; `None`
    /// for every interface but loopback and those a container engine or
    /// VPN made.
    pub interface: Option<Said>,
    /// `test_devices: true`: a device whose certificates are the CSA's
    /// test authorities' may join, checked in full against them (area
    /// 11, "Test devices"). A plan written before it reads as `false`.
    #[serde(default)]
    pub test_devices: bool,
    /// `wifi:`, the network a device paired over Bluetooth is given
    /// (chunk MT8); a plan written before it reads as `None`.
    #[serde(default)]
    pub wifi: Option<MatterWifi>,
    /// `thread:`, the Thread network such a device is given (chunk MT9);
    /// a plan written before it reads as `None`.
    #[serde(default)]
    pub thread: Option<MatterThread>,
    /// The JSON codec a device's record, a `Matter.Device`, is read with
    /// (chunk MT3); `None` where the app names no Matter type.
    #[serde(default)]
    pub device_json: Option<u32>,
    /// The identity keys of the controller's own events, as the plan's
    /// events name them (chunk MT3).
    #[serde(default)]
    pub events: MatterEvents,
    /// `timeout:`, how long a call waits for its device, in milliseconds
    /// (chunk MT5).
    pub timeout_ms: u64,
    /// `rate_limit: { commands: within: }`: how many commands and writes
    /// each device takes in how many milliseconds.
    pub rate_limit: (u32, u64),
    /// `audit: { retention: { after: } }`: the `Duration` setting the
    /// command log's entries are kept for, by number; `None` for a year.
    #[serde(default)]
    pub retention: Option<u32>,
    /// `receiving: { <connection>: { min_interval: max_interval: } }`: the
    /// least time between two of a device's reports and the longest it may
    /// go without one, in milliseconds (area 11, "What devices report";
    /// chunk MT6).
    pub min_interval_ms: u64,
    pub max_interval_ms: u64,
}

/// `wifi: { ssid: password: }`: the numbers of the settings holding the
/// network's name and its password, which is secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct MatterWifi {
    pub ssid: u32,
    pub password: u32,
}

/// `thread: { dataset: radio: border_router: }`: the number of the
/// `Matter.ThreadDataset` setting holding the network's credentials, which
/// is secret, and of the `FilePath` setting naming the serial device of
/// Jadpo's own radio on it (chunk MT12); and whether Jadpo is that
/// network's border router (chunk MT16). A plan written before either has
/// neither.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct MatterThread {
    pub dataset: u32,
    #[serde(default)]
    pub radio: Option<u32>,
    #[serde(default)]
    pub border_router: bool,
}

/// What a border router of Jadpo's own needs of Linux, as `jadpo build`
/// lists it and the deployable checks it as it starts (area 11, "Jadpo as
/// a border router"; chunk MT16): two of its permissions, and the device a
/// TUN interface is made with.
pub const BORDER_ROUTER_CAPABILITIES: [&str; 2] = ["CAP_NET_ADMIN", "CAP_NET_RAW"];
pub const BORDER_ROUTER_DEVICE: &str = "/dev/net/tun";

/// How OpenThread's C++ is compiled for a radio of Jadpo's own
/// (`jadpo-thread`), beyond what the `openthread-sys` crate says: the flags
/// `jadpo build` adds to `CXXFLAGS`, and this repository's
/// `.cargo/config.toml` sets.
///
/// - Its log is off as it starts, and nothing turns it on: its lines name
///   the network's devices, and the `openthread` crate takes each through a
///   function of fixed arguments that OpenThread calls as one of variable
///   arguments, which reads a stray pointer on an Apple Silicon Mac.
/// - A router has 64 children, as OpenThread gives a host's radio, where
///   the crate gives a microcontroller's 10.
/// - `PLATFORM_INFO`, which its version text shows, is how a server knows
///   that the flags reached the compiler, and refuses to start a radio
///   otherwise: cargo doesn't compile it again when they alone change.
pub const OPENTHREAD_FLAGS: &str = "-DOPENTHREAD_CONFIG_LOG_LEVEL_DYNAMIC_ENABLE=1 -DOPENTHREAD_CONFIG_LOG_LEVEL_INIT=OT_LOG_LEVEL_NONE -DOPENTHREAD_CONFIG_MLE_MAX_CHILDREN=64 -DOPENTHREAD_CONFIG_PLATFORM_INFO=PACKAGE_NAME";

/// The identity keys of `Matter.DeviceAdded`, `Matter.PairingFailed`,
/// `Matter.DeviceChanged`, `Matter.DeviceRemoved`,
/// `Matter.ReachabilityChanged` and `Matter.PositionsChanged`, each `None` where the connection's entry
/// in `receiving:` doesn't list it (chunks MT3 and MT6), of
/// `Matter.CommandRecorded` (chunk MT5), `None` where the app's code names
/// it nowhere, and of the cluster reports the entry lists.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct MatterEvents {
    pub added: Option<String>,
    pub failed: Option<String>,
    pub changed: Option<String>,
    pub removed: Option<String>,
    #[serde(default)]
    pub recorded: Option<String>,
    #[serde(default)]
    pub reachability: Option<String>,
    /// `Matter.PositionsChanged`, which has Jadpo ask for positions.
    #[serde(default)]
    pub positions: Option<String>,
    /// Each `Matter.<Cluster>.Changed` listed: its cluster's id, and its
    /// identity key, in the clusters' order.
    #[serde(default)]
    pub reports: Vec<(u32, String)>,
}

impl MatterEvents {
    /// The identity key of the report of the cluster `id`, where it is
    /// listed.
    pub fn report(&self, id: u32) -> Option<&String> {
        self.reports
            .iter()
            .find(|(cluster, _)| *cluster == id)
            .map(|(_, key)| key)
    }
}

/// `min_interval:` and `max_interval:` without them, and the longest
/// either may be (area 11, "What devices report").
pub const MIN_INTERVAL_MS: u64 = 1_000;
pub const MAX_INTERVAL_MS: u64 = 60_000;
pub const INTERVAL_MAX_MS: u64 = 60 * 60 * 1_000;

/// Who started a pairing, as `jadpo_matter_pairings` keeps it: an
/// action's `home.devices.pair`, whose `Matter.PairingFailed` it hears, or
/// an operator's `jadpo matter pair`, who is told directly.
pub const STARTED_BY_ACTION: &str = "action";
pub const STARTED_BY_OPERATOR: &str = "operator";

/// A device's states in `jadpo_matter_devices` (area 11, "What is kept").
pub const STATE_PAIRING: &str = "pairing";
pub const STATE_PAIRED: &str = "paired";
pub const STATE_REMOVING: &str = "removing";

/// The step a pairing waits at before the controller takes it up.
pub const STEP_QUEUED: &str = "queued";

impl MatterPlan {
    /// The settings it is built from, by number.
    pub fn settings(&self) -> Vec<u32> {
        [
            Some(self.fabric),
            self.interface.as_ref().and_then(Said::setting),
            self.wifi.as_ref().map(|wifi| wifi.ssid),
            self.wifi.as_ref().map(|wifi| wifi.password),
            self.thread.as_ref().map(|thread| thread.dataset),
            self.thread.as_ref().and_then(|thread| thread.radio),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

/// The most characters `label:` holds: Matter's fabric label (Matter Core
/// 11.18.6.11).
pub const LABEL_MAX: usize = 32;

/// The longest a `Matter.DeviceLabel` is, in characters.
pub const DEVICE_LABEL_MAX: usize = 32;

/// What every `Matter.Fabric` setting's text starts with, and the version
/// of what follows: unpadded Base64url of the fabric's certificates and
/// keys, as `jadpo matter fabric new` writes them.
pub const FABRIC_PREFIX: &str = "jadpo-matter-fabric:1:";

/// Whether `text` reads as a `Matter.Fabric` setting's: [`FABRIC_PREFIX`]
/// and then unpadded Base64url. The controller reads the rest, and checks
/// its certificates and keys, as the server starts.
pub fn fabric_text_ok(text: &str) -> bool {
    text.strip_prefix(FABRIC_PREFIX).is_some_and(|encoded| {
        !encoded.is_empty()
            && encoded
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    })
}

/// Whether `name` is a network interface's name as Jadpo takes one: 1 to
/// 15 characters, as Linux allows (`IFNAMSIZ`), of letters, digits, `.`,
/// `_`, `-` and `:`, and never `.` or `..`.
pub fn interface_ok(name: &str) -> bool {
    (1..=15).contains(&name.len())
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b':'))
}

/// How often the server holding a fabric checks it still holds its lock,
/// and a standby tries to take it: within ten seconds of the holder
/// stopping, a standby holds it.
pub const LOCK_CHECK_MS: u64 = 5_000;

/// How long the holder waits for that check's answer: without one the
/// lock counts as lost, and the server stops running the fabric.
pub const LOCK_ANSWER_MS: u64 = 5_000;

/// The identity of the lock in the events store whose holder holds the
/// fabric of connection `connection`: the first eight bytes of a hash of
/// its name, as PostgreSQL's `pg_try_advisory_lock` takes a key.
pub fn lock_key(connection: &str) -> i64 {
    // FNV-1a, fixed here, so every server and release names the same lock.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in b"jadpo matter ".iter().chain(connection.as_bytes()) {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    i64::from_ne_bytes(hash.to_ne_bytes())
}

/// Where a server stands with its app's fabric, as `/health/ready` lists
/// the connection under `integrations`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum Standing {
    /// This server holds the fabric: it is the controller.
    Held,
    /// Another server holds it, or none has yet: this one waits, not
    /// ready and serving nothing, and takes it when that one stops.
    Standby,
    /// `jadpo dev` with no fabric set: an empty stand-in, so the app runs
    /// before one is made.
    NoFabric,
}

impl Standing {
    /// How `/health/ready` names it.
    pub fn name(self) -> &'static str {
        match self {
            Standing::Held => "held",
            Standing::Standby => "standby",
            Standing::NoFabric => "no_fabric",
        }
    }
}

/// The node id the first device paired on a fabric is given: Jadpo's own
/// is 1.
pub const FIRST_DEVICE_NODE_ID: i64 = 2;

/// A call on a Matter connection's devices, `home.devices.<op>` (area 11,
/// "Pairing Matter devices" and "Devices and endpoints"; chunk MT3).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, jadpo_std_derive::Decode,
)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum DevicesOp {
    /// `pair(code, label:)`: starts pairing a device, giving its
    /// `Matter.PairingId` straight away.
    Pair,
    /// `get(device_id)`: the device's record, failing `device_gone`.
    Get,
    /// `list()`: a page of the fabric's devices, newest first.
    List,
    /// `remove(device_id, forget:)`: takes the device off the fabric.
    Remove,
    /// A test's `make.Matter.Device { ... }`: pairs a simulated device on
    /// the test's fabric (chunk MT5). Never a call code makes, so not in
    /// [`DevicesOp::ALL`].
    Make,
}

impl DevicesOp {
    pub const ALL: [DevicesOp; 4] = [
        DevicesOp::Pair,
        DevicesOp::Get,
        DevicesOp::List,
        DevicesOp::Remove,
    ];

    pub fn name(self) -> &'static str {
        match self {
            DevicesOp::Pair => "pair",
            DevicesOp::Get => "get",
            DevicesOp::List => "list",
            DevicesOp::Remove => "remove",
            DevicesOp::Make => "make",
        }
    }

    pub fn from_name(name: &str) -> Option<DevicesOp> {
        DevicesOp::ALL.into_iter().find(|op| op.name() == name)
    }

    /// Whether it changes the fabric: an outside call that changes
    /// something, which a `GET` route never makes.
    pub fn changes(self) -> bool {
        matches!(self, DevicesOp::Pair | DevicesOp::Remove)
    }
}

/// The group of calls on the connection a device's calls are in:
/// `home.devices`.
pub const DEVICES: &str = "devices";

/// The types and events the controller's calls give (area 11).
pub const DEVICE: &str = "Matter.Device";
pub const DEVICE_ID: &str = "Matter.DeviceId";
pub const DEVICE_LABEL: &str = "Matter.DeviceLabel";
pub const PAIRING_ID: &str = "Matter.PairingId";
pub const REMOVAL_REASON: &str = "Matter.RemovalReason";

/// `Matter.RemovalReason`'s variants, in the order the type declares them.
pub const REMOVAL_REASONS: [&str; 3] = ["removed", "forgotten", "left"];
pub const PAIRING_REFUSAL: &str = "Matter.PairingRefusal";
pub const ENDPOINT: &str = "Matter.Endpoint";
pub const DEVICE_ADDED: &str = "Matter.DeviceAdded";
pub const PAIRING_FAILED: &str = "Matter.PairingFailed";
pub const DEVICE_CHANGED: &str = "Matter.DeviceChanged";
pub const DEVICE_REMOVED: &str = "Matter.DeviceRemoved";
pub const REACHABILITY_CHANGED: &str = "Matter.ReachabilityChanged";
pub const POSITIONS_CHANGED: &str = "Matter.PositionsChanged";

/// How the controller hands over where a sensor says people are (area 11,
/// "Where people are"): as a report of a cluster no device has, whose one
/// attribute lists the people, each a struct of the sensor's number for
/// them and their centimetres across from it and away from it.
pub mod positions {
    pub const POSITIONS: u32 = 0xFFFF_FC00;
    pub const PEOPLE: u32 = 0;
    pub const NUMBER: u8 = 0;
    pub const ACROSS: u8 = 1;
    pub const AWAY: u8 = 2;
}

/// How many devices one page of `home.devices.list()` holds.
pub const PAGE_SIZE: usize = 100;

// --- commands, reads and writes (chunk MT5) ---------------------------------------

/// What one of a cluster's calls does (area 11, "Commands, reads and
/// writes"): `home.on_off.toggle(...)`, `home.thermostat.write_<attribute>(...)`
/// or `home.thermostat.read(...)`.
#[derive(
    Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, jadpo_std_derive::Decode,
)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum CallKind {
    /// One of the cluster's commands, by its name in Pascal case, as its
    /// request type is named: `MoveToLevel`.
    Command(String),
    /// `write_<attribute>`: the attribute, in snake case.
    Write(String),
    /// `read`: every attribute of the cluster, as a `State`.
    Read,
}

/// A call to one of an endpoint's clusters, as the checker types it.
#[derive(
    Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, jadpo_std_derive::Decode,
)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct ClusterCall {
    /// The cluster, in Pascal case: `OnOff`.
    pub cluster: String,
    pub kind: CallKind,
    /// A command's fields given, by name, in the order their arguments
    /// follow the endpoint; a write's one value follows it unnamed.
    pub given: Vec<String>,
    /// The entity whose record the endpoint was read from, when the checker
    /// can follow it back to one: a command to it is an update of that
    /// record (area 9, "Commands to a Matter device"), checked before
    /// anything about the device is. Its record is the call's last
    /// argument. With none, only the action's own line under `actions:`
    /// lets anyone send it, which the checker asks of every way in.
    pub subject: Option<String>,
    /// The conditions the call's `attempt` maps, by their words; one it
    /// doesn't is a fault when it comes, never passed on.
    pub mapped: Vec<String>,
}

/// The conditions a cluster's call fails on, as an `attempt` maps them,
/// each with the kind of the failure it maps to (area 11, "Commands,
/// reads and writes").
pub const CALL_CONDITIONS: [(&str, &str); 4] = [
    ("unreachable", "unavailable"),
    ("unsupported", "rejected"),
    ("refused", "rejected"),
    ("device_gone", "not_found"),
];

/// The kind of failure a cluster call's condition maps to.
pub fn call_condition_kind(condition: &str) -> Option<&'static str> {
    CALL_CONDITIONS
        .iter()
        .find(|(word, _)| *word == condition)
        .map(|(_, kind)| *kind)
}

impl ClusterCall {
    /// The cluster Jadpo knows by its name.
    pub fn model(&self) -> Option<&'static jadpo_std_data::matter::Cluster> {
        jadpo_std_data::matter::cluster(&self.cluster)
    }

    /// The command it sends, for a command.
    pub fn command(&self) -> Option<&'static jadpo_std_data::matter::Command> {
        match &self.kind {
            CallKind::Command(name) => self.model()?.command(name),
            _ => None,
        }
    }

    /// The attribute it writes, for a write.
    pub fn attribute(&self) -> Option<&'static jadpo_std_data::matter::Attribute> {
        match &self.kind {
            CallKind::Write(name) => self.model()?.attribute(name),
            _ => None,
        }
    }

    /// Whether it changes something at the device: a command or a write.
    pub fn changes(&self) -> bool {
        !matches!(self.kind, CallKind::Read)
    }

    /// Whether it does the same however often it arrives (area 11,
    /// "Commands that are safe to send again"): a read, a write, and a
    /// command Jadpo's definitions mark repeatable.
    pub fn repeatable(&self) -> bool {
        match &self.kind {
            CallKind::Command(_) => self.command().is_some_and(|command| command.repeatable),
            CallKind::Write(_) | CallKind::Read => true,
        }
    }

    /// The call as code writes it after the connection: `on_off.toggle`,
    /// `thermostat.write_occupied_heating_setpoint`, `thermostat.read`;
    /// what `fakes:` scripts and `.requests` lists.
    pub fn operation(&self) -> String {
        let snake = self
            .model()
            .map_or(self.cluster.as_str(), |cluster| cluster.snake);
        match &self.kind {
            CallKind::Command(name) => {
                let command = self
                    .command()
                    .map_or(name.clone(), |command| command.snake.to_string());
                format!("{snake}.{command}")
            }
            CallKind::Write(attribute) => format!("{snake}.write_{attribute}"),
            CallKind::Read => format!("{snake}.read"),
        }
    }
}

/// A cluster call's site, as the runtime runs it (chunk MT5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct MatterCall {
    /// The connection's name: `home`.
    pub connection: String,
    pub call: ClusterCall,
    /// The statement that says whether the caller may update the record
    /// the endpoint was read from, with the store it runs in: the
    /// record's `update:` grants, or the action's line under `actions:`
    /// (area 9). `None` for an endpoint read from no record; for one read
    /// from a record, a call without it is refused.
    pub gate: Option<(String, crate::policy::Gated)>,
}

/// How long a call waits for its device when the connection's
/// `timeout:` doesn't say, and the most it may say (area 11, "How long a
/// call waits, and how often").
pub const TIMEOUT_MS: u64 = 5_000;
pub const TIMEOUT_MAX_MS: u64 = 30_000;

/// How long after a command was sent its entry in the log may still say
/// `sending`: past it, whatever sent it has gone, and the server holding
/// the fabric writes `outcome_unknown` in its place.
pub const SENDING_MAX_MS: u64 = 2 * TIMEOUT_MAX_MS;

/// How long after a device was marked `removing` whatever asked for it may
/// still be telling it: past it, the server holding the fabric finishes the
/// removal, or puts the device back when it doesn't answer.
pub const REMOVING_MAX_MS: u64 = 120_000;

/// How many commands and writes each device takes in `RATE_WITHIN_MS`
/// when `rate_limit:` doesn't say.
pub const RATE_COMMANDS: u32 = 10;
pub const RATE_WITHIN_MS: u64 = 1_000;

/// How long the command log's entries are kept when `audit: { retention:
/// }` doesn't say: a year.
pub const LOG_RETENTION_MS: i64 = 365 * 24 * 60 * 60 * 1000;

/// How a command log entry ended, as `jadpo_matter_log` keeps it, beside
/// a device's status by its `Matter.Status` name.
pub const OUTCOME_SENDING: &str = "sending";
pub const OUTCOME_DONE: &str = "done";
pub const OUTCOME_UNREACHABLE: &str = "unreachable";
pub const OUTCOME_RATE_LIMITED: &str = "rate_limited";
pub const OUTCOME_UNKNOWN: &str = "outcome_unknown";

/// Who sent a command no caller made, a subscriber's or a schedule's, as
/// an audit trail names it; a caller's is `user <id>` or `service <id>`.
pub const PRINCIPAL_SYSTEM: &str = "system";

/// The built-in event each command log entry is emitted as, when
/// something subscribes to it or `publishing:` lists it.
pub const COMMAND_RECORDED: &str = "Matter.CommandRecorded";

#[cfg(test)]
mod tests {
    #[test]
    fn the_removal_reasons_are_in_the_order_the_type_declares() {
        let (_, types) = jadpo_std_data::matter::model::SOURCES
            .iter()
            .find(|(path, _)| *path == "types.jadpo")
            .unwrap();
        let start = types.find("public type RemovalReason = Enum {").unwrap();
        let body = &types[start..];
        let body = &body[..body.find("\n}").unwrap()];
        let declared: Vec<&str> = body
            .lines()
            .skip(1)
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("///"))
            .collect();
        assert_eq!(declared, super::REMOVAL_REASONS);
    }

    use super::*;

    #[test]
    fn a_fabrics_text_is_its_prefix_and_base64url() {
        assert!(fabric_text_ok("jadpo-matter-fabric:1:AQIDBA-_"));
        assert!(!fabric_text_ok("jadpo-matter-fabric:1:"));
        assert!(!fabric_text_ok("jadpo-matter-fabric:1:AQ=="));
        assert!(!fabric_text_ok("jadpo-matter-fabric:2:AQID"));
        assert!(!fabric_text_ok("AQIDBA"));
    }

    #[test]
    fn an_interface_is_named_as_linux_names_one() {
        for name in ["eth0", "en0", "wlp2s0", "br-lan", "eth0.100", "eth0:1"] {
            assert!(interface_ok(name), "{name}");
        }
        for name in ["", ".", "..", "eth 0", "a-name-too-long-0", "eth0/1"] {
            assert!(!interface_ok(name), "{name}");
        }
    }

    #[test]
    fn each_connection_has_a_lock_of_its_own() {
        assert_eq!(lock_key("home"), lock_key("home"));
        assert_ne!(lock_key("home"), lock_key("office"));
        // Never a WebSocket connection's of the same name.
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in b"jadpo websocket home" {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        assert_ne!(lock_key("home"), i64::from_ne_bytes(hash.to_ne_bytes()));
    }
}

/// A value as Matter's TLV carries it, between the runtime, which types it
/// by Jadpo's definitions, and the controller, which sends it (chunk MT5).
#[derive(Clone, Debug, PartialEq)]
pub enum Element {
    Null,
    Bool(bool),
    Signed(i64),
    Unsigned(u64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
    /// Each field by its context tag.
    Struct(Vec<(u8, Element)>),
    List(Vec<Element>),
}

/// What a call asks one of a device's endpoints.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Invoke {
        endpoint: u16,
        cluster: u32,
        command: u32,
        fields: Vec<(u8, Element)>,
    },
    Write {
        endpoint: u16,
        cluster: u32,
        attribute: u32,
        value: Element,
    },
    Read {
        endpoint: u16,
        cluster: u32,
    },
}

/// How a device answered.
#[derive(Clone, Debug, PartialEq)]
pub enum Answered {
    /// A command or write it took.
    Done,
    /// A read's attributes, by id.
    Attributes(Vec<(u32, Element)>),
    /// Its status for one it refused, as the specification numbers it.
    Status(u8),
    /// No session could be opened, or nothing went out in time: the
    /// device surely did nothing.
    Unreachable,
    /// It was sent and no answer came: the device may have acted.
    Lost,
}

/// The statuses that say the endpoint has no such command, attribute or
/// cluster, which a call fails `unsupported` on: `UNSUPPORTED_COMMAND`,
/// `UNSUPPORTED_ATTRIBUTE`, `UNSUPPORTED_WRITE`, `UNSUPPORTED_CLUSTER` and
/// `UNSUPPORTED_ENDPOINT`.
pub const UNSUPPORTED_STATUSES: [u8; 5] = [0x81, 0x86, 0x88, 0xC3, 0x7F];

/// `Matter.Status`'s variant for status `code`: its name, and its place
/// among the type's variants; `other` past the named ones.
pub fn status_variant(code: u8) -> (u32, &'static str) {
    let statuses = jadpo_std_data::matter::STATUSES;
    match statuses
        .iter()
        .enumerate()
        .find(|(_, (known, _))| *known == u32::from(code))
    {
        Some((at, (_, name))) => (u32::try_from(at).unwrap_or(u32::MAX), name),
        None => (u32::try_from(statuses.len()).unwrap_or(u32::MAX), "other"),
    }
}
