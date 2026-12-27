//! Devices reached through a Thread radio of Jadpo's own (area 11, "Through
//! a radio of Jadpo's own"; chunk MT13): Matter's messages carried by the
//! radio's network, with no network interface of the machine's, and the
//! devices that registered there found as mDNS finds the others.
//!
//! The radio is another crate's, which the host gives as a [`Mesh`]. What it
//! says is what devices on that network said, so it is only where to look:
//! who a device is, its certificate proves, as over any network.

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv6Addr, SocketAddr, SocketAddrV6};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rs_matter::error::{Error, ErrorCode};
use rs_matter::transport::TransportHost;
use rs_matter::transport::network::mdns::{DottedName, MdnsRemoteService, MdnsTxt};
use rs_matter::transport::network::{Address, NetworkReceive, NetworkSend};

use crate::controller::embassy;

/// A Thread network a radio of Jadpo's own is on. None of it waits: the
/// radio may be lost at any time, and its messages with it.
pub trait Mesh: Send + Sync {
    /// Sends `data` to the device at `to`, or loses it.
    fn send(&self, to: SocketAddrV6, data: &[u8]);

    /// The messages devices send, each with the device's address.
    fn heard(&self) -> async_channel::Receiver<(SocketAddrV6, Vec<u8>)>;

    /// Whether `address` is reached through the radio.
    fn carries(&self, address: &Ipv6Addr) -> bool;

    /// The devices registered on the network now.
    fn registered(&self) -> Vec<Registered>;
}

/// What a device registered of a Matter service of its.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registered {
    /// Its instance's own label.
    pub instance: String,
    /// Whether it is of a device that can be paired (`_matterc._udp`), and
    /// not of one on a fabric (`_matter._tcp`).
    pub commissionable: bool,
    pub port: u16,
    pub addresses: Vec<Ipv6Addr>,
    /// Its text record: strings, each after its length.
    pub text: Vec<u8>,
}

/// How often what is registered is looked at while a device is looked for.
const EVERY: Duration = Duration::from_millis(50);

/// How long mDNS has to find a device before one registered under its name
/// is taken for it: a device on the machine's own networks is reached there,
/// whatever anything on the Thread network says it is. On a Mac that takes
/// longer than mDNS holds back the answer for a device looked for before,
/// so that a second search goes the way the first did.
///
/// The searches of several devices follow each other, and one that begins
/// as another ends can have what is left of the other's start.
const HEAD_START: Duration = Duration::from_millis(800);
#[cfg(target_os = "macos")]
const _: () = assert!(HEAD_START.as_millis() >= crate::mdns::SETTLES.as_millis() + 250);

/// The controller's side of a [`Mesh`], or of none.
pub(crate) struct Carrier {
    mesh: Option<Arc<dyn Mesh>>,
    heard: Option<async_channel::Receiver<(SocketAddrV6, Vec<u8>)>>,
    /// A message taken and not yet read: one at most.
    waiting: std::cell::RefCell<VecDeque<(SocketAddrV6, Vec<u8>)>>,
}

impl Carrier {
    pub(crate) fn new(mesh: Option<Arc<dyn Mesh>>) -> Carrier {
        Carrier {
            heard: mesh.as_ref().map(|mesh| mesh.heard()),
            mesh,
            waiting: std::cell::RefCell::default(),
        }
    }

    /// Whether there is a radio.
    pub(crate) fn is_there(&self) -> bool {
        self.mesh.is_some()
    }

    /// Whether messages to `address` go through the radio.
    pub(crate) fn carries(&self, address: &Address) -> bool {
        match (&self.mesh, address.udp()) {
            (Some(mesh), Some(SocketAddr::V6(v6))) => mesh.carries(v6.ip()),
            _ => false,
        }
    }

    /// Gives the devices registered to whoever looks for one, until dropped.
    /// The machine's mDNS takes each search ([`crate::mdns::Mdns::run`]),
    /// and this only looks at whether one is under way.
    pub(crate) async fn find(&self, node: &dyn TransportHost) {
        let Some(mesh) = &self.mesh else {
            return core::future::pending().await;
        };
        let transport = node.transport();
        let mut since: Option<Instant> = None;
        loop {
            embassy_time::Timer::after(embassy(EVERY)).await;
            if transport.mdns_browse_in_flight() {
                for found in mesh.registered().iter().filter(|one| one.commissionable) {
                    found.deposit(|service| transport.try_deposit_mdns_browse(&service));
                }
            }
            if !transport.mdns_resolve_in_flight() {
                since = None;
            } else if since.get_or_insert_with(Instant::now).elapsed() >= HEAD_START {
                for found in mesh.registered() {
                    found.deposit(|service| transport.try_deposit_mdns_resolve(&service, &[]));
                }
                // The next search has a start of its own, even one asked
                // for before this looks again.
                since = None;
            }
        }
    }
}

impl Registered {
    /// Gives `take` what is registered as rs-matter has a service found.
    fn deposit(
        &self,
        take: impl FnOnce(
            MdnsRemoteService<
                DottedName<'_>,
                core::iter::Map<
                    core::iter::Copied<core::slice::Iter<'_, Ipv6Addr>>,
                    fn(Ipv6Addr) -> IpAddr,
                >,
                MdnsTxt<'_>,
            >,
        ),
    ) {
        let of = if self.commissionable {
            "_matterc._udp"
        } else {
            "_matter._tcp"
        };
        let name = format!("{}.{of}.local", self.instance);
        take(MdnsRemoteService {
            instance_name: DottedName(&name),
            port: Some(self.port),
            addrs: self
                .addresses
                .iter()
                .copied()
                .map(IpAddr::V6 as fn(Ipv6Addr) -> IpAddr),
            txt: MdnsTxt::new(&self.text),
            scope_id: 0,
        });
    }
}

impl NetworkSend for &Carrier {
    async fn send_to(&mut self, data: &[u8], addr: Address) -> Result<(), Error> {
        let (Some(mesh), Some(SocketAddr::V6(to))) = (&self.mesh, addr.udp()) else {
            return Err(ErrorCode::NoNetworkInterface.into());
        };
        // One lost, as while the radio is, is sent again as any is.
        mesh.send(to, data);
        Ok(())
    }
}

impl NetworkReceive for &Carrier {
    async fn wait_available(&mut self) -> Result<(), Error> {
        if !self.waiting.borrow().is_empty() {
            return Ok(());
        }
        let heard = match &self.heard {
            Some(heard) => heard.recv().await.ok(),
            None => None,
        };
        // Without a radio, or once it is given up, nothing comes.
        let Some(heard) = heard else {
            return core::future::pending().await;
        };
        self.waiting.borrow_mut().push_back(heard);
        Ok(())
    }

    async fn recv_from(&mut self, buffer: &mut [u8]) -> Result<(usize, Address), Error> {
        loop {
            self.wait_available().await?;
            let Some((from, data)) = self.waiting.borrow_mut().pop_front() else {
                continue;
            };
            // One longer than Matter's are is none of its.
            if let Some(room) = buffer.get_mut(..data.len()) {
                room.copy_from_slice(&data);
                return Ok((data.len(), Address::Udp(SocketAddr::V6(from))));
            }
        }
    }
}
