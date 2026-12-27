//! Where Jadpo has no Bluetooth: every search says so.

use rs_matter::transport::network::BtAddr;
use rs_matter::transport::network::btp::Btp;
use rs_matter::transport::network::mdns::CommissionableFilter;

pub(super) struct Machine;

const WHY: &str = "Jadpo reaches new devices over Bluetooth on Linux and macOS";

impl Machine {
    pub(super) async fn open(_joins: bool) -> Result<Machine, String> {
        Err(WHY.to_string())
    }

    pub(super) async fn next(
        &self,
        _filter: &CommissionableFilter,
        _tried: &[BtAddr],
    ) -> Result<BtAddr, String> {
        Err(WHY.to_string())
    }

    pub(super) async fn talk(&self, _device: BtAddr, _btp: &Btp) -> Result<(), String> {
        Err(WHY.to_string())
    }

    pub(super) async fn rest(&self, _talked: Option<BtAddr>) {}
}
