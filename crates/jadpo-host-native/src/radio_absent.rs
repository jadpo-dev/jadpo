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
}

pub(crate) fn refused(_setting: &RadioSetting) -> Option<String> {
    None
}

/// A server with no radio is given no permission for one.
#[derive(Debug)]
pub struct Permitted;

#[expect(
    clippy::unnecessary_wraps,
    reason = "`radio.rs`'s starts a thread, which can fail"
)]
pub(crate) fn keep_permissions() -> std::io::Result<Permitted> {
    Ok(Permitted)
}

/// No border router, which a radio's network alone has.
#[derive(Debug)]
pub(crate) enum BorderRouter {}

impl BorderRouter {
    pub(crate) fn open(
        _named: Option<&str>,
        _told: &async_channel::Sender<Happened>,
        _permitted: &Permitted,
    ) -> Result<BorderRouter, Vec<(&'static str, String)>> {
        let why = "this server was built without OpenThread, which runs its radio";
        Err(vec![("radio_unbuilt", why.to_string())])
    }

    pub(crate) fn stop(&self) {
        match *self {}
    }

    pub(crate) fn interface(&self) -> &str {
        match *self {}
    }

    pub(crate) fn shown(&self) -> serde_json::Value {
        match *self {}
    }
}

pub(crate) struct Radio;

impl Radio {
    pub(crate) fn start(
        _setting: &RadioSetting,
        _dataset: &jadpo_matter::ThreadDataset,
        _border: Option<&BorderRouter>,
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
