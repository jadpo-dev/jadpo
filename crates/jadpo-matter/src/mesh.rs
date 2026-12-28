//! Devices reached through a Thread radio of Jadpo's own (area 11, "Through
//! a radio of Jadpo's own"; chunk MT13): Matter's messages carried by the
//! radio's network, with no network interface of the machine's, and the
//! devices that registered there.
//!
//! An address may be reached through the radio and through the machine's own
//! networks both, as one a border router gave a device is. So an address
//! reached through the radio is marked as such ([`by_radio`]), a session's
//! messages go the way its device's address says, and which way that is to be
//! is decided as it opens (`controller/ways.rs`, chunk MT14).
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
use rs_matter::transport::network::mdns::{DottedName, MdnsRemoteService, MdnsTxt, ResolvedNode};
use rs_matter::transport::network::{Address, NetworkReceive, NetworkSend};
use rs_matter::transport::session::PeerMrpParams;

use crate::controller::embassy;

/// A Thread network a radio of Jadpo's own is on. None of it waits: the
/// radio may be lost at any time, and its messages with it.
pub trait Mesh: Send + Sync {
    /// Sends `data` to the device at `to`, or loses it.
    fn send(&self, to: SocketAddrV6, data: &[u8]);

    /// The messages devices send, each with the device's address.
    fn heard(&self) -> async_channel::Receiver<(SocketAddrV6, Vec<u8>)>;

    /// Whether the radio is on its network now.
    fn is_on(&self) -> bool;

    /// Whether `address` is reached through the radio.
    fn carries(&self, address: &Ipv6Addr) -> bool;

    /// Whether `address` is one Jadpo itself has found on the machine's own
    /// networks, as this one's border router (chunk MT18): what is sent
    /// there over IP leads back to this radio.
    fn is_own(&self, address: IpAddr) -> bool;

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

/// The scope that marks an address as one reached through the radio. No
/// interface has this number, which the system counts from 1, and what mDNS
/// says of a device's addresses gives them none.
const RADIO: u32 = u32::MAX;

/// The most addresses of a device tried through the radio, as many as
/// rs-matter keeps of one found by mDNS.
const ADDRESSES: usize = 4;

/// Whether `address` is marked as reached through the radio.
pub(crate) fn by_radio(address: &Address) -> bool {
    matches!(address.udp(), Some(SocketAddr::V6(v6)) if v6.scope_id() == RADIO)
}

/// Half of an instance's name: 16 hex digits, and nothing else.
fn hex(half: &str) -> Option<u64> {
    (half.len() == 16 && half.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| u64::from_str_radix(half, 16).ok())
        .flatten()
}

/// `address`, marked as reached through the radio.
fn marked(address: Ipv6Addr, port: u16) -> Address {
    Address::Udp(SocketAddrV6::new(address, port, 0, RADIO).into())
}

/// How long mDNS has to find a device to pair before one registered under
/// its name is taken for it: a device on the machine's own networks is
/// paired there, whatever anything on the Thread network says it is. On a
/// Mac that takes longer than mDNS holds back the answer for a device looked
/// for before, so that a second search goes the way the first did.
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

    /// Whether there is a radio, on its network now.
    pub(crate) fn is_on(&self) -> bool {
        self.mesh.as_ref().is_some_and(|mesh| mesh.is_on())
    }

    /// `address`, of a device found to pair, marked when it is reached
    /// through the radio.
    pub(crate) fn mark(&self, address: Address) -> Address {
        match (&self.mesh, address.udp()) {
            (Some(mesh), Some(SocketAddr::V6(v6))) if mesh.carries(v6.ip()) => {
                marked(*v6.ip(), v6.port())
            }
            _ => address,
        }
    }

    /// Whether `address` leads back to the radio: where a device found over
    /// IP is by Jadpo's own word alone, that is no other way to it.
    pub(crate) fn is_own(&self, address: &Address) -> bool {
        match (&self.mesh, address.udp()) {
            (Some(mesh), Some(at)) => mesh.is_own(at.ip()),
            _ => false,
        }
    }

    /// The node ids of the devices of the fabric whose compressed id is
    /// `fabric` that are registered on the radio's network now, as
    /// [`Carrier::registered`] would find them.
    pub(crate) fn nodes(&self, fabric: u64) -> std::collections::BTreeSet<u64> {
        let Some(mesh) = self.mesh.as_ref().filter(|mesh| mesh.is_on()) else {
            return std::collections::BTreeSet::new();
        };
        let node = |one: &Registered| {
            if one.commissionable || one.port == 0 || one.addresses.is_empty() {
                return None;
            }
            let (of, node) = one.instance.split_once('-')?;
            (hex(of)? == fabric).then(|| hex(node)).flatten()
        };
        mesh.registered().iter().filter_map(node).collect()
    }

    /// Where the paired device whose instance is `name` is on the radio's
    /// network, by what is registered there now, and the pace it asks for.
    pub(crate) fn registered(&self, name: &str) -> Option<(Vec<Address>, PeerMrpParams)> {
        let mesh = self.mesh.as_ref().filter(|mesh| mesh.is_on())?;
        let registered = mesh.registered();
        let one = registered.iter().find(|one| {
            !one.commissionable && one.port != 0 && one.instance.eq_ignore_ascii_case(name)
        })?;
        let addresses: Vec<Address> = one
            .addresses
            .iter()
            .take(ADDRESSES)
            .map(|address| marked(*address, one.port))
            .collect();
        (!addresses.is_empty()).then(|| (addresses, one.pace()))
    }

    /// Gives the devices registered to be paired to whoever looks for one,
    /// until dropped. A paired one is looked for by [`Carrier::registered`].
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
                for found in mesh.registered().iter().filter(|one| one.commissionable) {
                    found.deposit(|service| transport.try_deposit_mdns_resolve(&service, &[]));
                }
                // The next search has a start of its own, even one asked
                // for before this looks again.
                since = None;
            }
        }
    }
}

/// What is registered, as rs-matter has a service found.
type Found<'a> = MdnsRemoteService<
    DottedName<'a>,
    core::iter::Map<core::iter::Copied<core::slice::Iter<'a, Ipv6Addr>>, fn(Ipv6Addr) -> IpAddr>,
    MdnsTxt<'a>,
>;

impl Registered {
    /// How often it asks for a message to be sent again.
    fn pace(&self) -> PeerMrpParams {
        self.deposit(|found| {
            let (sii, sai, sat) = found.session_params();
            let long_idle = found.long_idle();
            ResolvedNode {
                addrs: Default::default(),
                tcp_capable: false,
                sii,
                sai,
                sat,
                long_idle,
            }
            .peer_mrp_params()
        })
    }

    /// Gives `take` what is registered as rs-matter has a service found.
    fn deposit<R>(&self, take: impl FnOnce(Found<'_>) -> R) -> R {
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
        })
    }
}

impl NetworkSend for &Carrier {
    async fn send_to(&mut self, data: &[u8], addr: Address) -> Result<(), Error> {
        let (Some(mesh), Some(SocketAddr::V6(to))) = (&self.mesh, addr.udp()) else {
            return Err(ErrorCode::NoNetworkInterface.into());
        };
        // One lost, as while the radio is, is sent again as any is.
        mesh.send(SocketAddrV6::new(*to.ip(), to.port(), 0, 0), data);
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
                return Ok((data.len(), marked(*from.ip(), from.port())));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    /// A network with one device registered on it.
    struct One(Registered, AtomicBool);

    impl Mesh for One {
        fn send(&self, _: SocketAddrV6, _: &[u8]) {}

        fn heard(&self) -> async_channel::Receiver<(SocketAddrV6, Vec<u8>)> {
            async_channel::bounded(1).1
        }

        fn is_on(&self) -> bool {
            self.1.load(Ordering::SeqCst)
        }

        fn carries(&self, address: &Ipv6Addr) -> bool {
            self.0.addresses.contains(address)
        }

        fn is_own(&self, address: IpAddr) -> bool {
            self.0.addresses.first().map(|own| IpAddr::V6(*own)) == Some(address)
        }

        fn registered(&self) -> Vec<Registered> {
            vec![self.0.clone()]
        }
    }

    const NAME: &str = "00000000000000AB-0000000000000007";

    fn registered(commissionable: bool, port: u16) -> Registered {
        Registered {
            instance: NAME.to_ascii_lowercase(),
            commissionable,
            port,
            addresses: (1..=8).map(Ipv6Addr::from_bits).collect(),
            text: b"\x08SII=5000\x07SAI=300\x08SAT=4000".to_vec(),
        }
    }

    fn carrier(one: Registered, on: bool) -> Carrier {
        Carrier::new(Some(Arc::new(One(one, AtomicBool::new(on)))))
    }

    #[test]
    fn a_paired_device_is_where_it_registered_while_the_radio_is_on() {
        let (addresses, pace) = carrier(registered(false, 5540), true)
            .registered(NAME)
            .unwrap();
        assert_eq!(addresses.len(), ADDRESSES);
        assert!(addresses.iter().all(by_radio));
        assert_eq!(
            (pace.sii, pace.sai, pace.sat),
            (Some(5000), Some(300), Some(4000))
        );
        for (one, on, name) in [
            (registered(false, 5540), false, NAME),
            (registered(true, 5540), true, NAME),
            (registered(false, 0), true, NAME),
            (registered(false, 5540), true, "another"),
        ] {
            assert!(carrier(one, on).registered(name).is_none());
        }
    }

    #[test]
    fn only_an_address_on_the_radios_network_is_marked() {
        let carrier = carrier(registered(true, 5540), true);
        let at = |text: &str| Address::Udp(text.parse().unwrap());
        assert!(by_radio(&carrier.mark(at("[::1]:5540"))));
        for other in ["[fe80::1%4]:5540", "[fd00::1]:5540", "192.0.2.1:5540"] {
            assert!(!by_radio(&carrier.mark(at(other))), "{other}");
        }
        // Whatever the radio does, one Jadpo says itself leads back to it.
        assert!(carrier.is_own(&at("[::1]:5540")));
        for other in ["[::2]:5540", "192.0.2.1:5540"] {
            assert!(!carrier.is_own(&at(other)), "{other}");
        }
        assert!(!Carrier::new(None).is_own(&at("[::1]:5540")));
    }

    #[test]
    fn a_fabrics_devices_are_told_by_the_names_they_registered() {
        let one = |instance: &str| Registered {
            instance: instance.to_string(),
            ..registered(false, 5540)
        };
        let nodes = |one: Registered, on: bool| -> Vec<u64> {
            carrier(one, on).nodes(0xAB).into_iter().collect()
        };
        assert_eq!(nodes(registered(false, 5540), true), [7]);
        assert!(nodes(registered(false, 5540), false).is_empty());
        assert!(nodes(registered(true, 5540), true).is_empty());
        assert!(nodes(registered(false, 0), true).is_empty());
        for name in [
            "00000000000000AC-0000000000000007",
            "AB-7",
            "00000000000000AB",
            "+0000000000000AB-0000000000000007",
            "00000000000000AB-0000000000000007-",
            "",
        ] {
            assert!(nodes(one(name), true).is_empty(), "{name}");
        }
    }
}
