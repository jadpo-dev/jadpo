//! What `radio.rs` is in a host built without the `radio` feature, and on
//! Windows: no radio, since such a host refuses to start a plan that names
//! one ([`crate::matter::fabric`]).

use jadpo_runtime::fabric::Radio as Happened;

use crate::matter::RadioSetting;

pub(crate) const BUILT: bool = false;

/// The network of no radio.
#[derive(Clone, Debug, Default)]
pub(crate) struct Mesh;

impl Mesh {
    pub(crate) fn shared(&self) -> Option<std::sync::Arc<dyn jadpo_matter::Mesh>> {
        None
    }

    pub(crate) fn instances(&self) -> Vec<String> {
        Vec::new()
    }
}

pub(crate) fn refused(_setting: &RadioSetting) -> Option<String> {
    None
}

pub(crate) struct Radio;

impl Radio {
    pub(crate) fn start(
        _setting: &RadioSetting,
        _dataset: &jadpo_matter::ThreadDataset,
        _mesh: &Mesh,
        _told: &async_channel::Sender<Happened>,
    ) -> Option<Radio> {
        None
    }

    pub(crate) fn word(&self) -> &'static str {
        "stopped"
    }

    pub(crate) fn shown(&self) -> serde_json::Value {
        serde_json::Value::Null
    }

    pub(crate) fn stop(self) {}
}
