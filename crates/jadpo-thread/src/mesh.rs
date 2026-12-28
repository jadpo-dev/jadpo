//! What crosses between the radio's thread and the rest of Jadpo (chunk
//! MT13): Matter's datagrams, each way, and what devices have registered.
//!
//! OpenThread's state is its own thread's, so nothing here is OpenThread's.
//! Neither side waits for the other: a queue that is full loses the
//! datagram, as a network does, and Matter sends it again.

use std::net::{Ipv6Addr, SocketAddrV6};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};

use crate::border::announce::LOST;
use crate::border::nd::Prefix;
use crate::srp::Registered;

/// The most datagrams waiting each way.
const WAITING: usize = 64;

/// The longest datagram carried, a whole packet's: 1280 bytes less the
/// headers of IPv6 and UDP. Matter's are no longer.
pub const DATAGRAM_MAX: usize = 1280 - 48;

/// How long after the radio is lost Jadpo may still say where its devices
/// are: that it does no longer takes a moment to say too.
const UNSAID: Duration = Duration::from_secs(LOST.as_secs() + 5);

/// The device a datagram is to or from, and what it says.
pub type Datagram = (SocketAddrV6, Vec<u8>);

/// The network a radio is on, as the rest of Jadpo reaches it: the same
/// one before the radio has joined, and after it was lost and found.
#[derive(Clone, Debug)]
pub struct Mesh(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    sent: (Sender<Datagram>, Receiver<Datagram>),
    heard: (Sender<Datagram>, Receiver<Datagram>),
    known: Mutex<Known>,
}

#[derive(Debug, Default)]
struct Known {
    joined: bool,
    /// When it was last lost.
    lost: Option<Instant>,
    prefixes: Option<Prefixes>,
    /// The address range Jadpo gives the network, as its border router.
    given: Option<Prefix>,
    registered: Vec<Registered>,
}

/// The addresses of a network's devices, by their first halves.
///
/// Anything that holds the network's key can say what they are, so one that
/// would take in the devices of another network of this machine's isn't
/// kept: messages to those would go to the radio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Prefixes {
    /// Of those that mean nothing off the network.
    mesh_local: Option<[u8; 8]>,
    /// Of those a border router gave it.
    others: Vec<[u8; 8]>,
    /// Jadpo's own addresses, which are no device's.
    own: Vec<Ipv6Addr>,
}

impl Prefixes {
    /// The network's, where it says its own is `mesh_local` and that
    /// `announced` are on it, each with its length in bits, on a machine
    /// whose interfaces have the addresses `machine`, each with its
    /// network's length.
    pub(crate) fn new(
        mesh_local: [u8; 8],
        announced: &[(Ipv6Addr, u8)],
        machine: &[(Ipv6Addr, u8)],
    ) -> Prefixes {
        let ours = |half: &[u8; 8]| is_threads(*half, machine);
        // Thread's devices make addresses in prefixes of this length alone.
        let whole = announced.iter().filter(|(_, length)| *length == 64);
        let halves = whole.filter_map(|(prefix, _)| prefix.octets().first_chunk().copied());
        Prefixes {
            mesh_local: Some(mesh_local).filter(ours),
            others: halves.filter(ours).collect(),
            own: Vec::new(),
        }
    }

    /// The same, where Jadpo has the addresses `own` itself.
    pub(crate) fn but(self, own: Vec<Ipv6Addr>) -> Prefixes {
        Prefixes { own, ..self }
    }

    pub(crate) fn is_mesh_local(&self, address: &Ipv6Addr) -> bool {
        self.mesh_local
            .is_some_and(|half| address.octets().starts_with(&half))
    }

    /// Whether `address` is one a device on the network can have.
    pub(crate) fn hold(&self, address: &Ipv6Addr) -> bool {
        let octets = address.octets();
        self.is_mesh_local(address) || self.others.iter().any(|half| octets.starts_with(half))
    }

    /// Whether a device can register `address`: not one of Jadpo's, nor one
    /// that says where on the network a router is, which changes as the
    /// network does.
    pub(crate) fn can_register(&self, address: &Ipv6Addr) -> bool {
        self.hold(address)
            && !self.own.contains(address)
            && !(self.is_mesh_local(address) && is_locator(address))
    }
}

/// Whether the addresses that start with `half` can be a Thread network's
/// alone: they aren't of a kind each network has its own of, nor on a
/// network of the machine's, whose addresses `machine` gives.
fn is_threads(half: [u8; 8], machine: &[(Ipv6Addr, u8)]) -> bool {
    let half = u64::from_be_bytes(half);
    let first = Ipv6Addr::from_bits(u128::from(half) << 64);
    // Those of zeros hold the loopback address, and IPv4's.
    half != 0
        && !first.is_multicast()
        && !first.is_unicast_link_local()
        && machine.iter().all(|(address, length)| {
            // An interface with no network of its own is on its address's.
            let length = if *length == 0 { 64 } else { (*length).min(64) };
            let own = u64::try_from(address.to_bits() >> 64).unwrap_or_default();
            (own ^ half).leading_zeros() < u32::from(length)
        })
}

/// Whether a mesh-local address is made of a place in the network.
pub(crate) fn is_locator(address: &Ipv6Addr) -> bool {
    matches!(address.segments(), [_, _, _, _, 0, 0xFF, 0xFE00, _])
}

impl Default for Mesh {
    fn default() -> Mesh {
        Mesh(Arc::new(Shared {
            sent: async_channel::bounded(WAITING),
            heard: async_channel::bounded(WAITING),
            known: Mutex::default(),
        }))
    }
}

impl Mesh {
    /// Sends `data` to the device at `peer`, if the radio is on its network
    /// and has room for it: whether it was taken.
    pub fn send(&self, peer: SocketAddrV6, data: &[u8]) -> bool {
        let takes = {
            let known = self.known();
            let on = known.prefixes.as_ref();
            known.joined && on.is_some_and(|on| on.hold(peer.ip()))
        };
        takes
            && peer.port() != 0
            && data.len() <= DATAGRAM_MAX
            && self.0.sent.0.try_send((peer, data.to_vec())).is_ok()
    }

    /// What devices send, each datagram given once however many hold this.
    pub fn heard(&self) -> Receiver<Datagram> {
        self.0.heard.1.clone()
    }

    /// Whether the radio is on its network.
    pub fn is_on(&self) -> bool {
        self.known().joined
    }

    /// The Matter services devices have registered, none while the radio
    /// isn't on the network, each at the addresses that are the network's
    /// still.
    pub fn registered(&self) -> Vec<Registered> {
        let known = self.known();
        let Some(on) = known.prefixes.as_ref().filter(|_| known.joined) else {
            return Vec::new();
        };
        let mut registered = known.registered.clone();
        registered.retain_mut(|one| {
            one.addresses.retain(|address| on.can_register(address));
            !one.addresses.is_empty()
        });
        registered
    }

    /// Whether `address` is reached through the radio: one that means
    /// nothing off the network, even while the radio is lost, or one
    /// registered here, while it isn't.
    pub fn carries(&self, address: &Ipv6Addr) -> bool {
        let known = self.known();
        let on = known.prefixes.as_ref();
        on.is_some_and(|on| on.is_mesh_local(address))
            || known.joined
                && on.is_some_and(|on| on.hold(address))
                && known
                    .registered
                    .iter()
                    .any(|one| one.addresses.contains(address))
    }

    /// Whether `address` is one Jadpo itself has found on the home's network,
    /// as the Thread network's border router: what is sent there over IP
    /// would come back to this radio, if anywhere. It stays so for as long
    /// after the radio is lost as Jadpo says it.
    pub fn is_own(&self, address: &Ipv6Addr) -> bool {
        self.was_own(address, Instant::now())
    }

    fn was_own(&self, address: &Ipv6Addr, now: Instant) -> bool {
        let known = self.known();
        let is_said = known.joined || known.lost.is_some_and(|lost| now < lost + UNSAID);
        let mut registered = known.registered.iter();
        is_said
            && known.given == Some(Prefix::of(*address))
            && registered.any(|one| one.addresses.contains(address))
    }

    /// Jadpo gives the network the range `given`, or none.
    pub(crate) fn gives(&self, given: Option<Prefix>) {
        self.known().given = given;
    }

    pub(crate) fn joined(&self, prefixes: Prefixes) {
        let mut known = self.known();
        if !known.joined {
            // What was to be sent before is old, and Matter sends it again.
            while self.0.sent.1.try_recv().is_ok() {}
        }
        known.joined = true;
        known.prefixes = Some(prefixes);
    }

    pub(crate) fn lost(&self) {
        let mut known = self.known();
        if known.joined {
            known.lost = Some(Instant::now());
        }
        known.joined = false;
    }

    pub(crate) fn prefixes(&self) -> Option<Prefixes> {
        self.known().prefixes.clone()
    }

    pub(crate) fn register(&self, registered: Vec<Registered>) {
        self.known().registered = registered;
    }

    pub(crate) async fn to_send(&self) -> Datagram {
        match self.0.sent.1.recv().await {
            Ok(datagram) => datagram,
            // It isn't closed while this holds both its ends.
            Err(_) => std::future::pending().await,
        }
    }

    pub(crate) fn hear(&self, datagram: Datagram) {
        let _ = self.0.heard.0.try_send(datagram);
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::srp::Kind;

    fn at(address: &str) -> SocketAddrV6 {
        SocketAddrV6::new(address.parse().unwrap(), 5540, 0, 0)
    }

    fn joined() -> Mesh {
        let mesh = Mesh::default();
        mesh.joined(on(&[("fd22::", 64)], &[]));
        mesh
    }

    /// A network whose own addresses start with `fd11::`.
    fn on(announced: &[(&str, u8)], machine: &[(&str, u8)]) -> Prefixes {
        let read = |all: &[(&str, u8)]| -> Vec<(Ipv6Addr, u8)> {
            let read = |&(address, length): &(&str, u8)| (address.parse().unwrap(), length);
            all.iter().map(read).collect()
        };
        let own = [0xFD, 0x11, 0, 0, 0, 0, 0, 0];
        Prefixes::new(own, &read(announced), &read(machine))
    }

    #[test]
    fn no_network_of_the_machines_is_taken_for_the_radios() {
        let device: Ipv6Addr = "2001:db8:1:2::7".parse().unwrap();
        let lan = [("2001:db8:1:2::", 64)];
        assert!(on(&lan, &[]).hold(&device));
        // An address of the machine's there, however long its network is.
        for (address, length) in [
            ("2001:db8:1:2::1", 64),
            ("2001:db8:1:2::1", 128),
            ("2001:db8:1:2::1", 0),
            ("2001:db8:1:9::1", 48),
        ] {
            let on = on(&lan, &[(address, length)]);
            assert!(!on.hold(&device), "{address}/{length}");
            assert!(on.hold(&"fd11::1".parse().unwrap()));
        }
        // A border router's own prefix beside the network's isn't on it.
        assert!(on(&lan, &[("2001:db8:1:3::1", 64), ("fe80::1", 64)]).hold(&device));
        // Those that would hold more than a network, or each has its own of.
        for (announced, length, address) in [
            ("2001:db8:1::", 48, "2001:db8:1:2::7"),
            ("::", 0, "2001:db8:1:2::7"),
            ("2001:db8:1:2::", 96, "2001:db8:1:2::7"),
            ("fe80::", 64, "fe80::1"),
            ("ff02::", 64, "ff02::fb"),
            ("::", 64, "::1"),
            ("::", 64, "::ffff:192.0.2.1"),
        ] {
            let on = on(&[(announced, length)], &[]);
            assert!(!on.hold(&address.parse().unwrap()), "{announced}/{length}");
        }
        // Nor is its own prefix kept once it is a network of the machine's.
        let own = on(&[], &[("fd11::9", 64)]);
        assert!(!own.is_mesh_local(&"fd11::1".parse().unwrap()));
    }

    /// An interface may come after the device registered.
    #[test]
    fn a_device_isnt_reached_by_the_radio_once_its_network_is_the_machines() {
        let mesh = Mesh::default();
        let lan = [("2001:db8:1:2::", 64)];
        let (own, shared) = (at("fd11::1"), at("2001:db8:1:2::7"));
        mesh.joined(on(&lan, &[]));
        let until = Instant::now() + Duration::from_secs(60);
        let registered = |addresses| Registered {
            instance: "1-1".to_string(),
            kind: Kind::Operational,
            host: None,
            port: 5540,
            addresses,
            text: Vec::new(),
            subtypes: Vec::new(),
            until,
        };
        mesh.register(vec![
            registered(vec![*own.ip(), *shared.ip()]),
            registered(vec![*shared.ip()]),
        ]);
        assert!(mesh.carries(shared.ip()) && mesh.registered().len() == 2);
        mesh.joined(on(&lan, &[("2001:db8:1:2::1", 64)]));
        assert!(!mesh.carries(shared.ip()) && !mesh.send(shared, b"one"));
        assert_eq!(mesh.registered(), [registered(vec![*own.ip()])]);
        mesh.joined(on(&lan, &[]));
        assert_eq!(mesh.registered().len(), 2);
    }

    #[test]
    fn only_the_networks_own_addresses_are_its() {
        let on = joined().prefixes().unwrap();
        for (address, held, registers) in [
            ("fd11::1", true, true),
            ("fd11::ff:fe00:fc00", true, false),
            ("fd22::1", true, true),
            ("fd22:0:0:1::1", false, false),
            ("2001:db8::1", false, false),
            ("fe80::1", false, false),
        ] {
            let address = address.parse().unwrap();
            assert_eq!(on.hold(&address), held, "{address}");
            assert_eq!(on.can_register(&address), registers, "{address}");
        }
    }

    /// Jadpo's own address there is no device's, whoever says it is.
    #[test]
    fn jadpos_own_addresses_are_not_registered() {
        let owns: Vec<Ipv6Addr> = vec!["fd11::9".parse().unwrap(), "fd22::9".parse().unwrap()];
        let on = on(&[("fd22::", 64)], &[]).but(owns.clone());
        let other: Ipv6Addr = "fd22::1".parse().unwrap();
        assert!(on.can_register(&other));
        assert!(owns.iter().all(|own| on.hold(own) && !on.can_register(own)));
        // Nor one that was a device's until it was Jadpo's.
        let mesh = joined();
        let one = |addresses| Registered {
            instance: "1-1".to_string(),
            kind: Kind::Operational,
            host: None,
            port: 5540,
            addresses,
            text: Vec::new(),
            subtypes: Vec::new(),
            until: Instant::now() + Duration::from_secs(60),
        };
        mesh.register(vec![one(vec![other, owns[1]]), one(owns)]);
        mesh.joined(on);
        let registered = mesh.registered();
        assert_eq!(registered.len(), 1);
        assert_eq!(registered[0].addresses, [other]);
    }

    #[test]
    fn a_full_queue_loses_a_datagram_and_never_waits() {
        let mesh = joined();
        for _ in 0..WAITING {
            assert!(mesh.send(at("fd11::1"), b"one"));
        }
        assert!(!mesh.send(at("fd11::1"), b"one more"));
        let datagram = (at("fd11::1"), b"one".to_vec());
        for _ in 0..=WAITING {
            mesh.hear(datagram.clone());
        }
        assert_eq!(mesh.0.heard.1.len(), WAITING);
    }

    #[test]
    fn a_lost_radio_carries_nothing_and_leaves_ip_its_addresses() {
        let mesh = joined();
        let (own, shared) = (at("fd11::1"), at("fd22::1"));
        assert!(!mesh.carries(shared.ip()));
        mesh.register(vec![Registered {
            instance: "1-1".to_string(),
            kind: Kind::Operational,
            host: None,
            port: 5540,
            addresses: vec![*shared.ip()],
            text: Vec::new(),
            subtypes: Vec::new(),
            until: Instant::now() + Duration::from_secs(60),
        }]);
        assert!(mesh.carries(own.ip()) && mesh.carries(shared.ip()));
        assert!(!mesh.send(at("2001:db8::1"), b"one"));
        assert!(!mesh.send(own, &[0; DATAGRAM_MAX + 1]));
        assert!(mesh.send(own, b"one"));
        assert!(mesh.is_on());
        mesh.lost();
        assert!(!mesh.is_on() && mesh.registered().is_empty());
        assert!(!mesh.send(own, b"one"));
        // An address that means nothing elsewhere isn't sent elsewhere.
        assert!(mesh.carries(own.ip()) && !mesh.carries(shared.ip()));
        let on = mesh.prefixes().unwrap();
        mesh.joined(on);
        assert_eq!(mesh.registered().len(), 1);
        assert!(mesh.0.sent.1.is_empty());
    }

    /// What Jadpo has found on the home's network leads back to it.
    #[test]
    fn an_address_jadpo_itself_gives_and_says_is_its_own() {
        let mesh = joined();
        let (given, elsewhere) = (at("fd22::1"), at("fd22::2"));
        let one = Registered {
            instance: "1-1".to_string(),
            kind: Kind::Operational,
            host: None,
            port: 5540,
            addresses: vec![*given.ip(), *at("fd33::1").ip()],
            text: Vec::new(),
            subtypes: Vec::new(),
            until: Instant::now() + Duration::from_secs(60),
        };
        mesh.register(vec![one]);
        assert!(!mesh.is_own(given.ip()), "another border router's range");
        mesh.gives(Some(Prefix::of(*given.ip())));
        assert!(mesh.is_own(given.ip()));
        assert!(!mesh.is_own(elsewhere.ip()) && !mesh.is_own(at("fd33::1").ip()));
        mesh.lost();
        let now = Instant::now();
        assert!(mesh.was_own(given.ip(), now + LOST));
        // Another Jadpo of the network's may route to it by then.
        assert!(!mesh.was_own(given.ip(), now + UNSAID));
        mesh.lost();
        assert!(!mesh.was_own(given.ip(), now + UNSAID));
    }
}
