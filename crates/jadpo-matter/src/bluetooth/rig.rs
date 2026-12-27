//! The test rig's Bluetooth: a virtual device on this machine, over TCP,
//! so that finding a device out of its box, opening its session and giving
//! it a network are tested where there is no Bluetooth
//! ([`super::Bluetooth::Rig`]). Nothing an app or a person says reaches it.
//!
//! A frame is its length in two bytes, the highest first, then as many
//! bytes. The device's first is its advertisement's service data and each
//! after it a value of C2; the controller's are values of C1, but for an
//! empty one, which asks for C2.

use std::net::{SocketAddr, TcpStream};

use async_io::Async;
use futures_lite::{AsyncReadExt as _, AsyncWriteExt as _, stream};
use rs_matter::transport::network::BtAddr;
use rs_matter::transport::network::btp::{AdvData, Btp};
use rs_matter::transport::network::mdns::CommissionableFilter;
use rs_matter::utils::timers::Timer;

use super::{FRAME_MAX, Link, carry};

pub(super) struct Machine {
    devices: Vec<SocketAddr>,
}

type Connection = Async<TcpStream>;

/// The next frame, or why there is none.
async fn frame(mut from: &Connection) -> Result<Vec<u8>, String> {
    let gone = |_| "the device closed its Bluetooth connection".to_string();
    let mut length = [0u8; 2];
    from.read_exact(&mut length).await.map_err(gone)?;
    let length = usize::from(u16::from_be_bytes(length));
    if length > FRAME_MAX {
        return Err("the device sent more at once than Bluetooth carries".to_string());
    }
    let mut value = vec![0u8; length];
    from.read_exact(&mut value).await.map_err(gone)?;
    Ok(value)
}

impl Machine {
    pub(super) fn open(devices: &[SocketAddr]) -> Machine {
        Machine {
            devices: devices.to_vec(),
        }
    }

    /// The address the `at`th device is known by.
    fn address(at: usize) -> BtAddr {
        BtAddr([0, 0, 0, 0, 0, u8::try_from(at + 1).unwrap_or(u8::MAX)])
    }

    /// A connection to the device at `at`, and what it advertises.
    async fn connect(at: SocketAddr) -> Result<(Connection, Vec<u8>), String> {
        let connection = Connection::connect(at)
            .await
            .map_err(|error| format!("the Bluetooth connection to the device failed: {error}"))?;
        let advertised = frame(&connection).await?;
        Ok((connection, advertised))
    }

    pub(super) async fn next(
        &self,
        filter: &CommissionableFilter,
        tried: &[BtAddr],
    ) -> Result<BtAddr, String> {
        loop {
            for (at, device) in self.devices.iter().enumerate() {
                let address = Machine::address(at);
                if !tried.contains(&address)
                    && let Ok((_, advertised)) = Machine::connect(*device).await
                    && AdvData::parse_service_data(&advertised)
                        .is_some_and(|said| said.matches(filter))
                {
                    return Ok(address);
                }
            }
            Timer::after_millis(200).await;
        }
    }

    pub(super) async fn talk(&self, device: BtAddr, btp: &Btp) -> Result<(), String> {
        let at = self
            .devices
            .iter()
            .enumerate()
            .find(|(at, _)| Machine::address(*at) == device)
            .map(|(_, at)| *at)
            .ok_or_else(|| "the device wasn't found by this scan".to_string())?;
        let (connection, _) = Machine::connect(at).await?;
        let said = stream::unfold(&connection, |connection| async move {
            Some((frame(connection).await, connection))
        });
        let mut said = std::pin::pin!(said);
        carry(btp, device, &Connected(&connection), &mut said).await
    }
}

struct Connected<'a>(&'a Connection);

impl Link for Connected<'_> {
    fn mtu(&self) -> Option<u16> {
        Some(247)
    }

    async fn write(&self, value: &[u8]) -> Result<(), String> {
        let length = u16::try_from(value.len()).map_err(|error| error.to_string())?;
        let mut frame = length.to_be_bytes().to_vec();
        frame.extend(value);
        let mut to = self.0;
        to.write_all(&frame)
            .await
            .map_err(|_| "the device didn't take a message over Bluetooth".to_string())
    }

    async fn subscribe(&self) -> Result<(), String> {
        self.write(&[]).await
    }
}
