//! A Thread device's datagrams and pings to a host that has no IPv6 (chunk
//! MT19; RFC 6146, RFC 6052): which of its packets are to one, the sessions
//! they are in, and the packets the host's answers come back to it in.
//!
//! What is sent goes from a socket of this machine's for each session,
//! connected to the one host and port it is with, so Linux gives it a port
//! nothing else has, does its sums and fragments, and lets no one else
//! answer. Nothing listens, and nothing of the machine's is passed on.
//!
//! [`Translator`] has no socket and no clock of its own: [`super::gate`]
//! asks it, and `relay` has the sockets.

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddrV4};
use std::time::{Duration, Instant};

use super::packet::{self, QUOTED, Undelivered, Which};

/// The most sessions one device has, and all of them: each is a socket.
pub const SESSIONS_EACH: usize = 8;
pub const SESSIONS: usize = 64;

/// How long a session lasts after the device last sent something in it (RFC
/// 4787, REQ-5, and RFC 5508, REQ-2).
pub const QUIET: Duration = Duration::from_secs(120);
pub const QUIET_PING: Duration = Duration::from_secs(60);

/// A range whose addresses are each a host's of IPv4, in the last four
/// bytes (RFC 6052, 2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Mapped([u8; 12]);

impl Mapped {
    /// Its length in bits.
    pub const LENGTH: u8 = 96;

    /// One of this machine's own, which nobody else has: `random` is.
    pub fn of(random: u64) -> Mapped {
        let [a, b, c, d, e, _, _, _] = random.to_be_bytes();
        Mapped([0xFD, a, b, c, d, e, 0, 0x64, 0, 0, 0, 0])
    }

    pub fn new(octets: [u8; 12]) -> Mapped {
        Mapped(octets)
    }

    /// Where `host` is in it.
    pub fn address(self, host: Ipv4Addr) -> Ipv6Addr {
        let mut octets = [0; 16];
        let (first, last) = octets.split_at_mut(12);
        first.copy_from_slice(&self.0);
        last.copy_from_slice(&host.octets());
        Ipv6Addr::from(octets)
    }

    /// The host whose address in it `address` is.
    pub fn host(self, address: Ipv6Addr) -> Option<Ipv4Addr> {
        let octets = address.octets();
        let last = octets.strip_prefix(&self.0[..])?;
        Some(Ipv4Addr::from(*last.first_chunk::<4>()?))
    }
}

impl std::fmt::Display for Mapped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Its address of zeros, not written as if it held an IPv4 one.
        write!(
            f,
            "{}/{}",
            self.address(Ipv4Addr::UNSPECIFIED),
            Self::LENGTH
        )
    }
}

/// What a session's socket is, and with whom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Far {
    Datagrams(SocketAddrV4),
    Pings(Ipv4Addr),
}

impl Far {
    pub fn host(&self) -> Ipv4Addr {
        match self {
            Far::Datagrams(to) => *to.ip(),
            Far::Pings(host) => *host,
        }
    }
}

/// One device's exchange with one host.
#[derive(Debug)]
struct Session {
    number: u32,
    device: Ipv6Addr,
    /// The port of the device's it is from, or its ping's number.
    near: u16,
    far: Far,
    used: Instant,
    /// How the last packet in it began, for an error to quote.
    last: Vec<u8>,
}

impl Session {
    fn is_of(&self, packet: &Outward<'_>) -> bool {
        self.device == packet.device && (self.near, self.far) == packet.ends()
    }

    fn ends(&self) -> Instant {
        self.used
            + match self.far {
                Far::Datagrams(_) => QUIET,
                Far::Pings(_) => QUIET_PING,
            }
    }
}

/// A packet of a device's to a host with no IPv6.
#[derive(Clone, Copy, Debug)]
pub struct Outward<'a> {
    pub device: Ipv6Addr,
    pub host: Ipv4Addr,
    pub which: Which,
    /// All of it, for an error to quote.
    pub packet: &'a [u8],
}

impl Outward<'_> {
    /// The port, or the number, it has at the device, and what it is to.
    fn ends(&self) -> (u16, Far) {
        match self.which {
            Which::Datagram(from, to) => (from, Far::Datagrams(SocketAddrV4::new(self.host, to))),
            Which::Echo(number) => (number, Far::Pings(self.host)),
        }
    }
}

/// What becomes of a packet in a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InSession {
    pub number: u32,
    /// Whether it has just begun, and who with.
    pub begins: Option<Far>,
    /// One that ended to make room.
    pub ends: Option<u32>,
}

/// The sessions there are.
#[derive(Debug)]
pub struct Translator {
    mapped: Mapped,
    sessions: Vec<Session>,
    next: u32,
}

impl Translator {
    pub fn new(mapped: Mapped) -> Translator {
        Translator {
            mapped,
            sessions: Vec::new(),
            next: 0,
        }
    }

    pub fn mapped(&self) -> Mapped {
        self.mapped
    }

    /// How many sessions there are.
    pub fn count(&self) -> usize {
        self.sessions.len()
    }

    /// Whether `packet` is in a session there is.
    pub fn is_in_one(&self, packet: &Outward<'_>) -> bool {
        self.sessions.iter().any(|one| one.is_of(packet))
    }

    /// The session `packet` is in, one it begins if there is none. That
    /// ends another where there are as many as may be: the one left longest
    /// of the device's own, or where it has room still, of the device's
    /// that has the most.
    pub fn enter(&mut self, packet: &Outward<'_>, now: Instant) -> InSession {
        let (near, far) = packet.ends();
        let last = packet.packet;
        let last = last.get(..QUOTED).unwrap_or(last).to_vec();
        if let Some(session) = self.sessions.iter_mut().find(|one| one.is_of(packet)) {
            session.used = now;
            session.last = last;
            return InSession {
                number: session.number,
                begins: None,
                ends: None,
            };
        }
        let its = |device: Ipv6Addr| self.sessions.iter().filter(move |one| one.device == device);
        let of = if its(packet.device).count() >= SESSIONS_EACH {
            Some(packet.device)
        } else if self.sessions.len() >= SESSIONS {
            busiest(self.sessions.iter().map(|one| (one.device, one.used)))
        } else {
            None
        };
        let oldest = of.and_then(|of| its(of).min_by_key(|one| one.used));
        let ends = oldest.map(|one| one.number);
        if let Some(ends) = ends {
            self.end(ends);
        }
        // Come round after four billion, it isn't one there is still.
        while self.sessions.iter().any(|one| one.number == self.next) {
            self.next = self.next.wrapping_add(1);
        }
        let number = self.next;
        self.next = self.next.wrapping_add(1);
        self.sessions.push(Session {
            number,
            device: packet.device,
            near,
            far,
            used: now,
            last,
        });
        InSession {
            number,
            begins: Some(far),
            ends,
        }
    }

    /// Ends the session `number`.
    pub fn end(&mut self, number: u32) {
        self.sessions.retain(|one| one.number != number);
    }

    /// Ends those that are over by `now`, or with a host there is no way to
    /// any more: their numbers.
    pub fn expire(&mut self, now: Instant, may: impl Fn(Ipv4Addr) -> bool) -> Vec<u32> {
        let over = |one: &Session| one.ends() <= now || !may(one.far.host());
        let ended = self.sessions.iter().filter(|one| over(one));
        let ended: Vec<u32> = ended.map(|one| one.number).collect();
        self.sessions.retain(|one| !ended.contains(&one.number));
        ended
    }

    /// When the next session is over.
    pub fn next(&self) -> Option<Instant> {
        self.sessions.iter().map(Session::ends).min()
    }

    /// Who the session `number` is with.
    pub fn far(&self, number: u32) -> Option<Far> {
        let session = self.sessions.iter().find(|one| one.number == number);
        session.map(|one| one.far)
    }

    /// The packet that takes a datagram the host sent in the session
    /// `number` to the device: none if it is too large for Thread, or there
    /// is no such session.
    pub fn datagram(&self, number: u32, data: &[u8]) -> Option<Vec<u8>> {
        let session = self.sessions.iter().find(|one| one.number == number)?;
        let Far::Datagrams(far) = session.far else {
            return None;
        };
        let from = (self.mapped.address(*far.ip()), far.port());
        packet::datagram(from, (session.device, session.near), data)
    }

    /// The same for an answer to a ping, by the IPv4 packet it came in.
    pub fn echoed(&self, number: u32, packet: &[u8]) -> Option<Vec<u8>> {
        let session = self.sessions.iter().find(|one| one.number == number)?;
        let (from, said, turn, data) = packet::echoed_v4(packet)?;
        if session.far != Far::Pings(from) || said != ping(number) {
            return None;
        }
        let from = self.mapped.address(from);
        packet::echoed(from, session.device, (session.near, turn), data)
    }

    /// The packet that tells the device why its last one in the session
    /// `number`, which that ends, wasn't delivered.
    pub fn failed(&mut self, number: u32, why: Undelivered) -> Option<Vec<u8>> {
        let at = self.sessions.iter().position(|one| one.number == number)?;
        let session = self.sessions.swap_remove(at);
        let from = self.mapped.address(session.far.host());
        packet::error(from, session.device, why, &session.last)
    }
}

/// Whichever device has the most of `all`, each of them one's, with when it
/// was last used: of two with as many, the one that left one the longest.
pub(super) fn busiest(all: impl Iterator<Item = (Ipv6Addr, Instant)>) -> Option<Ipv6Addr> {
    let mut each: HashMap<Ipv6Addr, (usize, Instant)> = HashMap::new();
    for (device, used) in all {
        let (count, oldest) = each.entry(device).or_insert((0, used));
        (*count, *oldest) = (*count + 1, used.min(*oldest));
    }
    let most = each
        .into_iter()
        .max_by_key(|(_, (count, oldest))| (*count, std::cmp::Reverse(*oldest)));
    most.map(|(device, _)| device)
}

/// The number the pings of the session `number` have over IPv4, each its
/// own, so that two devices' to one host aren't taken for each other's.
pub fn ping(number: u32) -> u16 {
    let [_, _, high, low] = number.to_be_bytes();
    u16::from_be_bytes([high, low])
}
