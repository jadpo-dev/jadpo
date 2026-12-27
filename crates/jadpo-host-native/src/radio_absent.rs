//! What `radio.rs` is in a host built without the `radio` feature, and on
//! Windows: no radio, since such a host refuses to start a plan that names
//! one ([`crate::matter::fabric`]).

use jadpo_runtime::fabric::Radio as Happened;

use crate::matter::RadioSetting;

pub(crate) const BUILT: bool = false;

pub(crate) struct Radio;

impl Radio {
    pub(crate) fn start(
        _setting: &RadioSetting,
        _dataset: &jadpo_matter::ThreadDataset,
        _told: &async_channel::Sender<Happened>,
    ) -> Option<Radio> {
        None
    }

    pub(crate) fn stop(self) {}
}
