//! What crosses between the radio's thread and the rest of Jadpo (chunk
//! MT13): Matter's datagrams, each way, and what devices have registered.
//!
//! OpenThread's state is its own thread's, so nothing here is OpenThread's.
//! Neither side waits for the other: a queue that is full loses the
//! datagram, as a network does, and Matter sends it again.

use std::net::{Ipv6Addr, SocketAddrV6};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_channel::{Receiver, Sender};

use crate::srp::Registered;

/// The most datagrams waiting each way.
const WAITING: usize = 64;

/// The longest datagram carried, a whole packet's: 1280 bytes less the
/// headers of IPv6 and UDP. Matter's are no longer.
pub const DATAGRAM_MAX: usize = 1280 - 48;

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
    prefixes: Option<Prefixes>,
    registered: Vec<Registered>,
}

/// The addresses of a network's devices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Prefixes {
    /// The first half of those that mean nothing off the network.
    pub(crate) mesh_local: [u8; 8],
    /// Those a border router gave it, with their lengths in bits.
    pub(crate) others: Vec<(Ipv6Addr, u8)>,
}

impl Prefixes {
    pub(crate) fn is_mesh_local(&self, address: &Ipv6Addr) -> bool {
        address.octets().starts_with(&self.mesh_local)
    }

    /// Whether `address` is one a device on the network can have.
    pub(crate) fn hold(&self, address: &Ipv6Addr) -> bool {
        self.is_mesh_local(address)
            || self.others.iter().any(|(prefix, length)| {
                let mask = u128::MAX.checked_shl(128_u32.saturating_sub((*length).into()));
                // One of no length would hold every address there is.
                mask.is_some_and(|mask| address.to_bits() & mask == prefix.to_bits() & mask)
            })
    }

    /// Whether a device can register `address`: not one that says where on
    /// the network a router is, which changes as the network does.
    pub(crate) fn can_register(&self, address: &Ipv6Addr) -> bool {
        self.hold(address) && !(self.is_mesh_local(address) && is_locator(address))
    }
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

    /// The Matter services devices have registered, none while the radio
    /// isn't on the network.
    pub fn registered(&self) -> Vec<Registered> {
        let known = self.known();
        if known.joined {
            known.registered.clone()
        } else {
            Vec::new()
        }
    }

    /// Whether `address` is reached through the radio: one that means
    /// nothing off the network, even while the radio is lost, or one
    /// registered here, while it isn't.
    pub fn carries(&self, address: &Ipv6Addr) -> bool {
        let known = self.known();
        let on = known.prefixes.as_ref();
        on.is_some_and(|on| on.is_mesh_local(address))
            || known.joined
                && known
                    .registered
                    .iter()
                    .any(|one| one.addresses.contains(address))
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
        self.known().joined = false;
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
        mesh.joined(Prefixes {
            mesh_local: [0xFD, 0x11, 0, 0, 0, 0, 0, 0],
            others: vec![("fd22::".parse().unwrap(), 64), ("::".parse().unwrap(), 0)],
        });
        mesh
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
            port: 5540,
            addresses: vec![*shared.ip()],
            text: Vec::new(),
        }]);
        assert!(mesh.carries(own.ip()) && mesh.carries(shared.ip()));
        assert!(!mesh.send(at("2001:db8::1"), b"one"));
        assert!(!mesh.send(own, &[0; DATAGRAM_MAX + 1]));
        assert!(mesh.send(own, b"one"));
        mesh.lost();
        assert!(mesh.registered().is_empty());
        assert!(!mesh.send(own, b"one"));
        // An address that means nothing elsewhere isn't sent elsewhere.
        assert!(mesh.carries(own.ip()) && !mesh.carries(shared.ip()));
        let on = mesh.prefixes().unwrap();
        mesh.joined(on);
        assert_eq!(mesh.registered().len(), 1);
        assert!(mesh.0.sent.1.is_empty());
    }
}
