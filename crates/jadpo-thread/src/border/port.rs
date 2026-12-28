//! mDNS's port on the home's network (chunk MT18), for what a [`Publisher`]
//! says there and hears.
//!
//! Other programs on the machine have the port too, as Avahi and
//! systemd-resolved do, and Jadpo's own search for devices. What is sent to
//! the group each of them gets, but what is sent to the machine alone just
//! one: so the sockets here are bound to the group's own addresses, and that
//! one is never Jadpo's. They are of the one network, by its number.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::sync::Arc;
use std::time::Instant;

use async_io::Async;
use futures_lite::future;
use nix::sys::socket::{setsockopt, sockopt};
use rustix::fd::OwnedFd;
use rustix::io::Errno;
use rustix::net::{
    AddressFamily, RecvFlags, SendFlags, SocketFlags, SocketType, ipproto, recvfrom, sendto,
    socket_with, sockopt as options,
};

use super::links::Link;
use super::mdns::{HEARD_MAX, PORT};
use super::publish::{Count, Place, Publisher, Sending, To};
use super::run::{BURST, errno, random};
use super::{Known, Unpublished};
use crate::srp::Registered;

/// mDNS's groups.
const V4: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const V6: Ipv6Addr = Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 0, 0, 0xFB);

/// As mDNS sends everything (RFC 6762, section 11).
const HOP_LIMIT: u8 = 255;

/// The port, and what is said there.
pub(super) struct Port {
    index: u32,
    v6: Async<OwnedFd>,
    /// Where the machine has an IPv4 address on the network.
    v4: Option<Async<OwnedFd>>,
    /// The machine's addresses, each with its network's length, and whether
    /// it is on this network.
    addresses: Vec<(IpAddr, u8, bool)>,
    publisher: Publisher,
    /// What the publisher was last told of.
    told: Option<(Known, Option<Ipv6Addr>, Arc<Vec<Registered>>)>,
    room: Vec<u8>,
}

impl Port {
    /// Takes the port on `link`.
    pub(super) fn open(link: &Link, now: Instant) -> Result<Port, Unpublished> {
        let failed = |error: Errno| match error {
            Errno::ADDRINUSE => Unpublished::Taken,
            other => Unpublished::Failed(other.to_string()),
        };
        let addresses = addresses(link.index).map_err(failed)?;
        let has_v4 = addresses.iter().any(|(ip, _, on)| *on && ip.is_ipv4());
        let v4 = has_v4.then(|| v4(link)).transpose().map_err(failed)?;
        let name = rustix::system::uname();
        let seed = random().map_err(|error| Unpublished::Failed(error.to_string()))?;
        Ok(Port {
            index: link.index,
            v6: v6(link).map_err(failed)?,
            v4,
            addresses,
            publisher: Publisher::new(&name.nodename().to_string_lossy(), seed, now),
            told: None,
            room: vec![0; HEARD_MAX + 1],
        })
    }

    /// Looks at the machine's addresses: whether the port is on the network
    /// `link` still, by each version of IP the machine has there.
    pub(super) fn is_on(&mut self, link: &Link) -> bool {
        // What can't be read is as it was.
        if let Ok(addresses) = addresses(link.index) {
            self.addresses = addresses;
        }
        let has_v4 = self.addresses.iter().any(|(ip, _, on)| *on && ip.is_ipv4());
        self.index == link.index && self.v4.is_some() == has_v4
    }

    /// Tells the publisher what it is to say: the network's `devices`, but
    /// at the address `own`, which is Jadpo's.
    pub(super) fn tell(
        &mut self,
        known: Known,
        own: Option<Ipv6Addr>,
        devices: &Arc<Vec<Registered>>,
        now: Instant,
    ) {
        let range = match known {
            Known::Ours(network) => network.route,
            Known::Anothers(range) => range,
            Known::Lost => {
                self.publisher.lost(now);
                self.told = None;
                return;
            }
        };
        let told = self.told.as_ref();
        let is_told = told
            .is_some_and(|(on, at, had)| (*on, *at) == (known, own) && Arc::ptr_eq(had, devices));
        if !is_told {
            self.publisher.devices((range, own), devices, now);
            self.told = Some((known, own, Arc::clone(devices)));
        }
    }

    /// Sends what is to be sent by now.
    pub(super) fn send(&mut self, now: Instant) -> Result<(), Unpublished> {
        while let Some(Sending { to, message }) = self.publisher.poll(now) {
            match to {
                To::Everyone => self.put(&message)?,
                To::One(to) => {
                    let socket = match (to, &self.v4) {
                        (SocketAddr::V4(_), None) => continue,
                        (SocketAddr::V4(_), Some(v4)) => v4,
                        (SocketAddr::V6(_), _) => &self.v6,
                    };
                    // One that isn't answered asks again.
                    let _ = sendto(socket, &message, SendFlags::NOSIGNAL, &to);
                }
            }
        }
        Ok(())
    }

    /// Sends `message` to everyone, by each version of IP there is.
    fn put(&self, message: &[u8]) -> Result<(), Unpublished> {
        let to = SocketAddrV6::new(V6, PORT, 0, self.index);
        let mut sent = sendto(&self.v6, message, SendFlags::NOSIGNAL, &to);
        if let Some(v4) = &self.v4 {
            let to = SocketAddrV4::new(V4, PORT);
            sent = sent.or(sendto(v4, message, SendFlags::NOSIGNAL, &to));
        }
        match sent {
            // One there is no room for is lost, as the network may lose any.
            Ok(_) | Err(Errno::AGAIN | Errno::NOBUFS) => Ok(()),
            Err(error) => Err(Unpublished::Failed(error.to_string())),
        }
    }

    /// Reads what was said: whether there may be more than is read at once.
    pub(super) fn hear(&mut self, now: Instant) -> bool {
        for socket in [Some(&self.v6), self.v4.as_ref()].into_iter().flatten() {
            for turn in 1..=BURST {
                let flags = RecvFlags::DONTWAIT | RecvFlags::TRUNC;
                let Ok((_, length, from)) = recvfrom(socket, &mut self.room[..], flags) else {
                    break;
                };
                let from = from.and_then(|from| SocketAddr::try_from(from).ok());
                // One longer than there is room for is no mDNS.
                if let (Some(from), Some(message)) = (from, self.room.get(..length)) {
                    let place = place(&self.addresses, from.ip());
                    self.publisher.heard(from, place, message, now);
                }
                if turn == BURST {
                    return true;
                }
            }
        }
        false
    }

    /// Waits until there is something to hear.
    pub(super) async fn readable(&self) {
        let one = async |socket: Option<&Async<OwnedFd>>| match socket {
            Some(socket) if socket.readable().await.is_ok() => {}
            _ => future::pending().await,
        };
        future::or(one(Some(&self.v6)), one(self.v4.as_ref())).await;
    }

    pub(super) fn next(&self) -> Option<Instant> {
        self.publisher.next()
    }

    pub(super) fn count(&self) -> Count {
        self.publisher.count()
    }

    /// Whether nothing is said, nor to be said.
    pub(super) fn is_idle(&self) -> bool {
        self.publisher.is_idle()
    }

    /// The messages that take back all that was said, to be [sent][
    /// Port::part] more than once.
    pub(super) fn goodbyes(&mut self) -> Vec<Vec<u8>> {
        self.publisher.stop()
    }

    pub(super) fn part(&self, messages: &[Vec<u8>]) {
        for message in messages {
            let _ = self.put(message);
        }
    }
}

/// Where `from` is, of a machine that has `addresses`.
fn place(addresses: &[(IpAddr, u8, bool)], from: IpAddr) -> Place {
    if addresses.iter().any(|(own, ..)| *own == from) {
        return Place::Here;
    }
    let near = |(own, length, on): &(IpAddr, u8, bool)| {
        let shift = |bits: u32| bits.saturating_sub(u32::from(*length));
        let same = match (own, from) {
            (IpAddr::V4(own), IpAddr::V4(from)) => {
                (own.to_bits() ^ from.to_bits()).checked_shr(shift(32))
            }
            (IpAddr::V6(own), IpAddr::V6(from)) => {
                let differs = (own.to_bits() ^ from.to_bits()).checked_shr(shift(128));
                differs.map(|differs| u32::from(differs != 0))
            }
            _ => return false,
        };
        // Of no length at all, it is on no network.
        *on && *length > 0 && same == Some(0)
    };
    if addresses.iter().any(near) {
        Place::Link
    } else {
        Place::Beyond
    }
}

/// The machine's addresses, each with its network's length, and whether it
/// is on the interface numbered `index`.
pub(super) fn addresses(index: u32) -> rustix::io::Result<Vec<(IpAddr, u8, bool)>> {
    let name = nix::net::if_::if_indextoname(index).map_err(errno)?;
    let one = |one: nix::ifaddrs::InterfaceAddress| {
        let on = one.interface_name.as_bytes() == name.as_bytes();
        let (address, mask) = (one.address?, one.netmask?);
        let (ip, length) = if let Some(v4) = address.as_sockaddr_in() {
            let mask = mask.as_sockaddr_in()?.ip().to_bits();
            (IpAddr::V4(v4.ip()), mask.leading_ones())
        } else {
            let mask = mask.as_sockaddr_in6()?.ip().to_bits();
            (
                IpAddr::V6(address.as_sockaddr_in6()?.ip()),
                mask.leading_ones(),
            )
        };
        Some((ip, u8::try_from(length).ok()?, on))
    };
    Ok(nix::ifaddrs::getifaddrs()
        .map_err(errno)?
        .filter_map(one)
        .collect())
}

fn socket(family: AddressFamily) -> rustix::io::Result<OwnedFd> {
    let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
    let socket = socket_with(family, SocketType::DGRAM, flags, Some(ipproto::UDP))?;
    options::set_socket_reuseaddr(&socket, true)?;
    Ok(socket)
}

fn v6(link: &Link) -> rustix::io::Result<Async<OwnedFd>> {
    let socket = socket(AddressFamily::INET6)?;
    options::set_ipv6_v6only(&socket, true)?;
    options::set_ipv6_multicast_if(&socket, link.index)?;
    options::set_ipv6_multicast_hops(&socket, u32::from(HOP_LIMIT))?;
    options::set_ipv6_unicast_hops(&socket, Some(HOP_LIMIT))?;
    // The machine's other programs are to hear it, and say so if they have
    // the name.
    options::set_ipv6_multicast_loop(&socket, true)?;
    options::set_ipv6_add_membership(&socket, &V6, link.index)?;
    rustix::net::bind(&socket, &SocketAddrV6::new(V6, PORT, 0, link.index))?;
    Async::new(socket).map_err(|_| Errno::IO)
}

fn v4(link: &Link) -> rustix::io::Result<Async<OwnedFd>> {
    let socket = socket(AddressFamily::INET)?;
    let any = Ipv4Addr::UNSPECIFIED;
    // Its address says no interface, as IPv6's does.
    let name = std::ffi::OsString::from(&link.name);
    setsockopt(&socket, sockopt::BindToDevice, &name).map_err(errno)?;
    options::set_ip_multicast_if_with_ifindex(&socket, &V4, &any, link.index)?;
    options::set_ip_multicast_ttl(&socket, u32::from(HOP_LIMIT))?;
    options::set_ip_ttl(&socket, u32::from(HOP_LIMIT))?;
    options::set_ip_multicast_loop(&socket, true)?;
    options::set_ip_add_membership_with_ifindex(&socket, &V4, &any, link.index)?;
    rustix::net::bind(&socket, &SocketAddrV4::new(V4, PORT))?;
    Async::new(socket).map_err(|_| Errno::IO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_neighbour_is_on_the_link() {
        let addresses = [
            ("127.0.0.1", 8, false),
            ("192.0.2.5", 24, true),
            ("198.51.100.5", 24, false),
            ("fe80::5", 64, true),
            ("2001:db8::5", 128, true),
            ("fd00::5", 64, true),
        ];
        let addresses =
            addresses.map(|(address, length, on)| (address.parse().unwrap(), length, on));
        for (from, expected) in [
            ("192.0.2.5", Place::Here),
            ("198.51.100.5", Place::Here),
            ("fe80::5", Place::Here),
            ("192.0.2.9", Place::Link),
            ("fe80::9", Place::Link),
            ("fd00::9", Place::Link),
            ("198.51.100.9", Place::Beyond),
            ("127.0.0.9", Place::Beyond),
            ("2001:db8::9", Place::Beyond),
            ("fd00:0:0:1::9", Place::Beyond),
            ("203.0.113.9", Place::Beyond),
        ] {
            assert_eq!(place(&addresses, from.parse().unwrap()), expected, "{from}");
        }
    }
}
