//! The Matter controller a native server runs (area 11, "Where it runs";
//! chunk MT1): the fabric its setting holds, read once as the server
//! starts and shared by every worker, and where this server stands with
//! it, which the runtime's [`jadpo_runtime::fabric::hold`] moves as the
//! lock in the events store is taken and lost.
//!
//! The setting holds the fabric's keys, which stay here: nothing below
//! prints, logs or returns one. The root key is never in it.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};

use jadpo_runtime::fabric::{Controller, Kept};
use jadpo_std::matter::Standing;
use serde_json::{Value, json};

/// The app's Matter connection's fabric, as one server holds it.
pub struct MatterFabric {
    connection: String,
    /// `None` for `jadpo dev`'s stand-in, before a fabric is made.
    fabric: Option<jadpo_matter::Fabric>,
    standing: AtomicU8,
    next_node_id: AtomicI64,
    devices: AtomicI64,
}

impl std::fmt::Debug for MatterFabric {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MatterFabric")
            .field("connection", &self.connection)
            .field("standing", &self.standing())
            .finish_non_exhaustive()
    }
}

/// What `jadpo matter fabric show` is told of a fabric: never a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub connection: String,
    pub summary: Option<jadpo_matter::FabricSummary>,
    pub standing: Standing,
    pub next_node_id: i64,
    pub devices: i64,
}

impl MatterFabric {
    /// The fabric of connection `connection`, read from its setting's text
    /// `text` at `now_unix`.
    pub fn read(
        connection: &str,
        text: &str,
        now_unix: u64,
    ) -> Result<Arc<MatterFabric>, jadpo_matter::FabricError> {
        let fabric = jadpo_matter::Fabric::from_setting(text, now_unix)?;
        Ok(Arc::new(MatterFabric::of(connection, Some(fabric))))
    }

    /// `jadpo dev`'s stand-in while no fabric is set: no devices, and
    /// nothing to hold.
    pub fn stand_in(connection: &str) -> Arc<MatterFabric> {
        Arc::new(MatterFabric::of(connection, None))
    }

    fn of(connection: &str, fabric: Option<jadpo_matter::Fabric>) -> MatterFabric {
        let standing = match fabric {
            Some(_) => Standing::Standby,
            None => Standing::NoFabric,
        };
        MatterFabric {
            connection: connection.to_string(),
            fabric,
            standing: AtomicU8::new(code(standing)),
            next_node_id: AtomicI64::new(jadpo_std::matter::FIRST_DEVICE_NODE_ID),
            devices: AtomicI64::new(0),
        }
    }

    /// The connection's name.
    pub fn connection(&self) -> &str {
        &self.connection
    }

    /// Where this server stands with the fabric now.
    pub fn standing(&self) -> Standing {
        match self.standing.load(Ordering::SeqCst) {
            0 => Standing::Held,
            1 => Standing::Standby,
            _ => Standing::NoFabric,
        }
    }

    /// What `jadpo matter fabric show` prints of it.
    pub fn shown(&self) -> Shown {
        Shown {
            connection: self.connection.clone(),
            summary: self.fabric.as_ref().map(jadpo_matter::Fabric::summary),
            standing: self.standing(),
            next_node_id: self.next_node_id.load(Ordering::SeqCst),
            devices: self.devices.load(Ordering::SeqCst),
        }
    }

    /// The controller one worker's host gives the runtime.
    pub fn controller(self: &Arc<MatterFabric>) -> Rc<dyn Controller> {
        Rc::new(Shared(Arc::clone(self)))
    }
}

fn code(standing: Standing) -> u8 {
    match standing {
        Standing::Held => 0,
        Standing::Standby => 1,
        Standing::NoFabric => 2,
    }
}

/// A worker's handle on the process's fabric.
struct Shared(Arc<MatterFabric>);

impl Controller for Shared {
    fn standing(&self) -> Standing {
        self.0.standing()
    }

    fn fabric_id(&self) -> Option<String> {
        self.0
            .fabric
            .as_ref()
            .map(|fabric| format!("{:016X}", fabric.fabric_id()))
    }

    fn took(&self, kept: Kept) {
        if self.0.fabric.is_none() {
            return;
        }
        self.0
            .next_node_id
            .store(kept.next_node_id, Ordering::SeqCst);
        self.0.devices.store(kept.devices, Ordering::SeqCst);
        self.0
            .standing
            .store(code(Standing::Held), Ordering::SeqCst);
    }

    fn lost(&self) {
        if self.0.fabric.is_none() {
            return;
        }
        self.0
            .standing
            .store(code(Standing::Standby), Ordering::SeqCst);
    }

    /// No device session is built yet, so none answers: what pairing and
    /// the controller's sessions (chunk MT3) change.
    fn devices(&self) -> (u64, u64) {
        let devices = u64::try_from(self.0.devices.load(Ordering::SeqCst)).unwrap_or(0);
        (0, devices)
    }
}

/// The fabric of the Matter connection `plan` keeps, read from its
/// setting in `values`; `Ok(None)` when it keeps none. `Err` a problem
/// naming the setting, never its value, for a setting that isn't a fabric
/// `jadpo matter fabric new` made.
pub fn fabric(
    plan: &jadpo_std::RuntimePlan,
    values: &jadpo_runtime::config::ConfigValues,
    now_unix: u64,
) -> Result<Option<Arc<MatterFabric>>, Value> {
    let connections = &plan.connections;
    let fields = &plan.config.fields;
    let Some((connection, plan)) = jadpo_std::connections::matter_plan(connections) else {
        return Ok(None);
    };
    let field = fields.get(plan.fabric as usize);
    let named = |problem: &str, message: String| {
        json!({
            "problem": problem,
            "setting": field.map_or("", |field| field.name.as_str()),
            "variable": field.map_or("", |field| field.variable.as_str()),
            "message": message,
        })
    };
    let variable = field.map_or("the fabric's setting", |field| field.variable.as_str());
    let Some(text) = values.text_at(plan.fabric) else {
        return Err(named(
            "setting_missing",
            format!(
                "`{variable}` isn't set: `{connection}` runs the fabric it holds, so the app can't start without it."
            ),
        ));
    };
    MatterFabric::read(connection, text, now_unix)
        .map(Some)
        .map_err(|error| {
            named(
                "setting_invalid",
                format!("`{variable}` isn't a fabric `jadpo matter fabric new` made: {error}."),
            )
        })
}

/// The variable naming the folder `jadpo matter`'s sockets are in.
pub const FOLDER_VARIABLE: &str = "JADPO_MATTER_SOCKETS";

/// The folder `jadpo matter`'s sockets are in: the one
/// [`FOLDER_VARIABLE`] names, else `jadpo-matter` in the system's
/// temporary folder.
pub fn folder(var: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    match var(FOLDER_VARIABLE).filter(|folder| !folder.is_empty()) {
        Some(folder) => PathBuf::from(folder),
        None => std::env::temp_dir().join("jadpo-matter"),
    }
}

/// The socket `jadpo matter` asks the app named `network` through, as
/// `jadpo services` names its own ([`crate::control::socket`]).
pub fn socket(folder: &Path, network: &str) -> PathBuf {
    crate::control::socket(folder, network)
}

/// Listens at `path` for `jadpo matter`, answering of `fabric`: one JSON
/// object a line, as `jadpo services`'s socket does.
///
/// | Request | Answer |
/// |---|---|
/// | `{"do": "fabric show"}` | `{"fabric": {...}}`, never a key |
///
/// Anything else is `{"refused": "request_unknown", "message": "..."}`.
#[cfg(unix)]
pub fn listen(path: &Path, fabric: &Arc<MatterFabric>) -> Result<crate::control::Control, String> {
    let fabric = Arc::clone(fabric);
    crate::control::Control::answering(
        path,
        FOLDER_VARIABLE,
        Arc::new(move |stream, _stop: &std::sync::atomic::AtomicBool| answer(stream, &fabric)),
    )
}

#[cfg(not(unix))]
pub fn listen(
    _path: &Path,
    _fabric: &Arc<MatterFabric>,
) -> Result<crate::control::Control, String> {
    Err("a control socket needs a Unix system".to_string())
}

#[cfg(unix)]
fn answer(stream: std::os::unix::net::UnixStream, fabric: &MatterFabric) {
    use std::io::{BufRead as _, BufReader, Write as _};
    let Ok(reader) = stream.try_clone() else {
        return;
    };
    let mut request = String::new();
    if BufReader::new(reader).read_line(&mut request).is_err() {
        return;
    }
    let request: Value = serde_json::from_str(&request).unwrap_or(Value::Null);
    let answer = match request.get("do").and_then(Value::as_str) {
        Some("fabric show") => json!({ "fabric": shown(&fabric.shown()) }),
        _ => json!({
            "refused": "request_unknown",
            "message": "The request isn't one the app's Matter socket answers",
        }),
    };
    let mut line = answer.to_string();
    line.push('\n');
    let mut stream = stream;
    let _ = stream.write_all(line.as_bytes());
    let _ = stream.flush();
}

/// What `fabric show` is answered: the fabric's id, vendor ID, root
/// fingerprint, Jadpo's node id, the next device's node id, how many
/// devices it holds and where this server stands with it. Never a key.
pub fn shown(shown: &Shown) -> Value {
    let summary = shown.summary.as_ref();
    json!({
        "connection": shown.connection,
        "fabric_id": summary.map(|summary| summary.fabric_id.clone()),
        "vendor_id": summary.map(|summary| summary.vendor_id),
        "root_fingerprint": summary.map(|summary| summary.root_fingerprint.clone()),
        "node_id": summary.map(|summary| summary.node_id.clone()),
        "next_node_id": shown.next_node_id,
        "devices": shown.devices,
        "standing": shown.standing.name(),
    })
}

/// The seconds since 1970 now, by the system clock.
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stand_in_holds_nothing() {
        let fabric = MatterFabric::stand_in("home");
        let controller = fabric.controller();
        assert_eq!(controller.standing(), Standing::NoFabric);
        assert_eq!(controller.fabric_id(), None);
        controller.took(Kept {
            next_node_id: 9,
            devices: 3,
        });
        assert_eq!(controller.standing(), Standing::NoFabric);
        assert_eq!(controller.devices(), (0, 0));
    }

    #[test]
    fn a_fabric_waits_until_its_lock_is_taken() {
        let (made, _root) = jadpo_matter::new_fabric(0xFFF1, now_unix()).unwrap();
        let setting = made.to_setting();
        let fabric = MatterFabric::read("home", &setting, now_unix()).unwrap();
        let first = fabric.controller();
        let second = fabric.controller();
        assert_eq!(first.standing(), Standing::Standby);
        first.took(Kept {
            next_node_id: 4,
            devices: 2,
        });
        // Every worker's handle sees the one fabric.
        assert_eq!(second.standing(), Standing::Held);
        assert_eq!(second.devices(), (0, 2));
        assert_eq!(fabric.shown().next_node_id, 4);
        assert_eq!(
            first.fabric_id(),
            Some(format!("{:016X}", made.fabric_id()))
        );
        first.lost();
        assert_eq!(second.standing(), Standing::Standby);
    }

    #[test]
    fn a_setting_that_isnt_a_fabric_is_named_never_shown() {
        let refused = MatterFabric::read("home", "jadpo-matter-fabric:1:AAAA", now_unix());
        let error = refused.unwrap_err().to_string();
        assert!(!error.contains("AAAA"), "the error repeats the setting");
    }
}
