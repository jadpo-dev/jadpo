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

pub mod setup_code;

/// The clusters, features and device types Jadpo knows, from Matter 1.6.
pub use jadpo_std_data::matter::model;

use serde::{Deserialize, Serialize};

use crate::connections::Said;

/// One connection with `driver: Driver.matter`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    /// The JSON codec a device's record, a `Matter.Device`, is read with
    /// (chunk MT3); `None` where the app names no Matter type.
    #[serde(default)]
    pub device_json: Option<u32>,
    /// The identity keys of the controller's own events, as the plan's
    /// events name them (chunk MT3).
    #[serde(default)]
    pub events: MatterEvents,
}

/// The identity keys of `Matter.DeviceAdded`, `Matter.PairingFailed`,
/// `Matter.DeviceChanged` and `Matter.DeviceRemoved`, each `None` where the
/// app's code names none (chunk MT3).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatterEvents {
    pub added: Option<String>,
    pub failed: Option<String>,
    pub changed: Option<String>,
    pub removed: Option<String>,
}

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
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

/// How many devices one page of `home.devices.list()` holds.
pub const PAGE_SIZE: usize = 100;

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
