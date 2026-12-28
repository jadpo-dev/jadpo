//! The packets a border router passes on (chunk MT19): IPv6 with a UDP
//! datagram or an ICMPv6 message right after its header, read, written, and
//! refused when it is anything else.
//!
//! Every length is checked against what is there, every sum is checked, and
//! nothing here allocates more than one packet.

use std::net::{Ipv4Addr, Ipv6Addr};

/// The largest packet Thread carries, IPv6's smallest (RFC 4944).
pub const PACKET_MAX: usize = 1280;

/// How long the headers are before a datagram's own bytes.
pub const HEADERS: usize = HEADER + 8;
const HEADER: usize = 40;

/// The most of a packet an error about it quotes: enough for its sender to
/// know which, and too little for errors to be worth provoking.
pub const QUOTED: usize = 128;

pub const UDP: u8 = 17;
pub const ICMP: u8 = 58;

/// Two of ICMPv6's kinds. Those from 1 to 4 are errors.
pub const ECHO: u8 = 128;
pub const ECHOED: u8 = 129;

/// The hop limit of a packet Jadpo makes.
const HOPS: u8 = 64;

/// What a packet's header says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub from: Ipv6Addr,
    pub to: Ipv6Addr,
    /// The kind of what comes after it.
    pub next: u8,
    pub hop_limit: u8,
    /// How long the whole packet is, by what it says itself.
    pub size: usize,
}

/// What a packet carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body<'a> {
    Datagram {
        from: u16,
        to: u16,
        data: &'a [u8],
    },
    Message {
        kind: u8,
        /// After its sum: four bytes that depend on the kind, and the rest.
        rest: &'a [u8],
    },
}

/// Why a packet wasn't delivered, as ICMPv6 says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Undelivered {
    /// There is no way to that address.
    NoWay,
    /// It isn't allowed.
    Prohibited,
    /// Nobody answers there.
    NoHost,
    /// Nothing there listens at that port.
    NoPort,
    /// It is larger than [`PACKET_MAX`].
    TooBig,
    /// It has been passed on too often.
    TooFar,
}

/// The packet an error is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quoted {
    pub from: Ipv6Addr,
    pub to: Ipv6Addr,
    pub which: Which,
}

/// What tells one exchange of packets between two hosts from another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Which {
    /// The ports a datagram is from and to.
    Datagram(u16, u16),
    /// The number a ping has.
    Echo(u16),
}

/// Reads a packet's header, where `packet` starts with one.
pub fn header(packet: &[u8]) -> Option<Header> {
    let (fixed, rest) = packet.split_first_chunk::<8>()?;
    let [first, _, _, _, high, low, next, hop_limit] = *fixed;
    let (from, rest) = rest.split_first_chunk::<16>()?;
    let to = rest.first_chunk::<16>()?;
    (first >> 4 == 6).then(|| Header {
        from: Ipv6Addr::from(*from),
        to: Ipv6Addr::from(*to),
        next,
        hop_limit,
        size: HEADER + usize::from(u16::from_be_bytes([high, low])),
    })
}

/// The packet `header` starts, whole, with what may come after it on a wire
/// left out and one hop less to go, once its sum is right.
///
/// A machine whose network hardware does sums, or that only passes a packet
/// from one of its own networks to another, leaves the sum to be done, with
/// a part of it in its place: that is what `packet` has where the two are
/// on one computer, and is finished here.
pub fn passed_on(header: &Header, packet: &[u8]) -> Option<Vec<u8>> {
    let mut out = packet.get(..header.size)?.to_vec();
    *out.get_mut(7)? = header.hop_limit.saturating_sub(1);
    let at = HEADER
        + match header.next {
            UDP => 6,
            ICMP => 2,
            _ => return None,
        };
    let there = u16::from_be_bytes([*out.get(at)?, *out.get(at + 1)?]);
    let body = out.get(HEADER..)?;
    let whole = sum(header, body);
    // UDP's sum may be left out only over IPv4.
    if whole == 0xFFFF && (there != 0 || header.next == ICMP) {
        return Some(out);
    }
    let before = sum(header, &[]);
    if there == before {
        // The rest of it, with nothing where the sum goes.
        let sum = !add(u64::from(whole) + u64::from(!there));
        write(&mut out, at, sum);
        return Some(out);
    }
    None
}

/// Reads what a whole packet carries, whose sum was checked.
pub fn body(packet: &[u8]) -> Option<(Header, Body<'_>)> {
    let header = header(packet)?;
    let after = packet.get(HEADER..header.size)?;
    let body = match header.next {
        UDP => {
            let ([a, b, c, d, e, f, _, _], data) = after.split_first_chunk::<8>()?;
            (usize::from(u16::from_be_bytes([*e, *f])) == after.len()).then_some(())?;
            Body::Datagram {
                from: u16::from_be_bytes([*a, *b]),
                to: u16::from_be_bytes([*c, *d]),
                data,
            }
        }
        ICMP => {
            let ([kind, _, _, _], rest) = after.split_first_chunk::<4>()?;
            // Of the kinds passed on, each has four bytes more at least.
            (rest.len() >= 4).then_some(())?;
            Body::Message { kind: *kind, rest }
        }
        _ => return None,
    };
    Some((header, body))
}

/// Which packet an error is about, by what comes after its sum.
pub fn quoted(rest: &[u8]) -> Option<Quoted> {
    let about = rest.get(4..)?;
    let header = header(about)?;
    let start = about.get(HEADER..)?;
    let which = match header.next {
        UDP => {
            let [a, b, c, d] = *start.first_chunk::<4>()?;
            Which::Datagram(u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]))
        }
        ICMP => {
            let [kind, _, _, _, a, b] = *start.first_chunk::<6>()?;
            matches!(kind, ECHO | ECHOED).then_some(())?;
            Which::Echo(u16::from_be_bytes([a, b]))
        }
        _ => return None,
    };
    Some(Quoted {
        from: header.from,
        to: header.to,
        which,
    })
}

/// A ping's number, its turn and what it carries, by what comes after its
/// sum.
pub fn echo(rest: &[u8]) -> Option<(u16, u16, &[u8])> {
    let ([a, b, c, d], data) = rest.split_first_chunk::<4>()?;
    let (number, turn) = (u16::from_be_bytes([*a, *b]), u16::from_be_bytes([*c, *d]));
    Some((number, turn, data))
}

/// A packet with a datagram, none if it would be larger than Thread's.
pub fn datagram(
    (from, from_port): (Ipv6Addr, u16),
    (to, to_port): (Ipv6Addr, u16),
    data: &[u8],
) -> Option<Vec<u8>> {
    let length = u16::try_from(8 + data.len()).ok()?;
    let mut body = Vec::with_capacity(8 + data.len());
    for word in [from_port, to_port, length, 0] {
        body.extend(word.to_be_bytes());
    }
    body.extend(data);
    packet(from, to, UDP, 6, &body)
}

/// A packet with the answer to a ping, none if it would be larger than
/// Thread's.
pub fn echoed(
    from: Ipv6Addr,
    to: Ipv6Addr,
    (number, turn): (u16, u16),
    data: &[u8],
) -> Option<Vec<u8>> {
    let mut body = vec![ECHOED, 0, 0, 0];
    body.extend(number.to_be_bytes());
    body.extend(turn.to_be_bytes());
    body.extend(data);
    packet(from, to, ICMP, 2, &body)
}

/// A packet that tells the sender of `about`, at `to`, why it wasn't
/// delivered.
pub fn error(from: Ipv6Addr, to: Ipv6Addr, why: Undelivered, about: &[u8]) -> Option<Vec<u8>> {
    let (kind, code, more) = match why {
        Undelivered::NoWay => (1, 0, 0),
        Undelivered::Prohibited => (1, 1, 0),
        Undelivered::NoHost => (1, 3, 0),
        Undelivered::NoPort => (1, 4, 0),
        Undelivered::TooBig => (2, 0, 1280_u32),
        Undelivered::TooFar => (3, 0, 0),
    };
    let mut body = vec![kind, code, 0, 0];
    body.extend(more.to_be_bytes());
    body.extend(about.get(..QUOTED).unwrap_or(about));
    packet(from, to, ICMP, 2, &body)
}

/// A packet that carries `body`, whose sum goes `at` a place in it.
fn packet(from: Ipv6Addr, to: Ipv6Addr, next: u8, at: usize, body: &[u8]) -> Option<Vec<u8>> {
    let size = HEADER + body.len();
    if size > PACKET_MAX {
        return None;
    }
    let header = Header {
        from,
        to,
        next,
        hop_limit: HOPS,
        size,
    };
    let mut out = Vec::with_capacity(size);
    out.extend([0x60, 0, 0, 0]);
    out.extend(u16::try_from(body.len()).ok()?.to_be_bytes());
    out.extend([next, HOPS]);
    out.extend(from.octets());
    out.extend(to.octets());
    out.extend(body);
    write(&mut out, HEADER + at, !sum(&header, body));
    Some(out)
}

/// Writes a sum, one of zero as UDP has it: zero itself says there is none.
fn write(packet: &mut [u8], at: usize, sum: u16) {
    let sum = if sum == 0 { 0xFFFF } else { sum };
    if let Some(place) = packet.get_mut(at..at + 2) {
        place.copy_from_slice(&sum.to_be_bytes());
    }
}

/// The sum of a packet's addresses, its length, its kind and `body`, as
/// ICMPv6 and UDP both have it (RFC 8200, 8.1), before it is turned over.
fn sum(header: &Header, body: &[u8]) -> u16 {
    let length = u32::try_from(header.size.saturating_sub(HEADER)).unwrap_or_default();
    let ends = [header.from.octets(), header.to.octets()].concat();
    let about = [length.to_be_bytes(), [0, 0, 0, header.next]].concat();
    let parts = [&ends[..], &about[..], body];
    add(parts.into_iter().map(words).sum())
}

/// The sum of the 16-bit words of `bytes`.
fn words(bytes: &[u8]) -> u64 {
    let word = |pair: &[u8]| match *pair {
        [high, low] => u64::from(u16::from_be_bytes([high, low])),
        [high] => u64::from(high) << 8,
        _ => 0,
    };
    bytes.chunks(2).map(word).sum()
}

/// A sum with what is over 16 bits of it added in again.
fn add(mut sum: u64) -> u16 {
    while sum > 0xFFFF {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    u16::try_from(sum).unwrap_or_default()
}

/// An IPv4 ping: what comes after the IPv4 header.
pub fn echo_v4(number: u16, turn: u16, data: &[u8]) -> Vec<u8> {
    const ECHO_V4: u8 = 8;
    let mut out = vec![ECHO_V4, 0, 0, 0];
    out.extend(number.to_be_bytes());
    out.extend(turn.to_be_bytes());
    out.extend(data);
    let sum = !add(words(&out));
    if let Some(place) = out.get_mut(2..4) {
        place.copy_from_slice(&sum.to_be_bytes());
    }
    out
}

/// The number, the turn and the bytes of an answer to an IPv4 ping, and who
/// it is from, by the whole IPv4 packet it came in.
pub fn echoed_v4(packet: &[u8]) -> Option<(Ipv4Addr, u16, u16, &[u8])> {
    let first = *packet.first()?;
    let from = *packet.get(12..16)?.first_chunk::<4>()?;
    let is_icmp = first >> 4 == 4 && *packet.get(9)? == 1;
    let message = packet.get(usize::from(first & 0xF) * 4..)?;
    let ([kind, _, _, _], rest) = message.split_first_chunk::<4>()?;
    let (number, turn, data) = echo(rest)?;
    (is_icmp && *kind == 0 && add(words(message)) == 0xFFFF).then_some((
        Ipv4Addr::from(from),
        number,
        turn,
        data,
    ))
}
