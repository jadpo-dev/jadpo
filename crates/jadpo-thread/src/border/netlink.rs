//! What Linux's netlink is asked of an interface: of Jadpo's own, the
//! settings that keep it closed, then that it is up; an address given to
//! it, or to the one on the home's network, and taken back; and a route to
//! the Thread network by it. And what the machine's own addresses are asked:
//! whether they changed, and whether one it sends to is among them, or is
//! one another machine answers at.

use std::net::{IpAddr, Ipv6Addr};

use super::nd::Prefix;
use rustix::fd::OwnedFd;
use rustix::io::Errno;
use rustix::net::netlink::SocketAddrNetlink;
use rustix::net::{
    AddressFamily, RecvFlags, SendFlags, SocketFlags, SocketType, bind, recv, send, socket_with,
};

/// Thread's largest packet, IPv6's smallest (RFC 4944).
const MTU: u32 = 1280;

/// Numbers of Linux's `rtnetlink.h`, `if_link.h`, `if_addr.h` and
/// `netlink.h`.
const RTM_NEWLINK: u16 = 16;
const RTM_NEWADDR: u16 = 20;
const RTM_DELADDR: u16 = 21;
const RTM_NEWROUTE: u16 = 24;
const RTM_DELROUTE: u16 = 25;
const RTM_GETROUTE: u16 = 26;
const RTM_NEWNEIGH: u16 = 28;
const RTM_GETNEIGH: u16 = 30;
/// The groups told of each address the machine gains, loses or has changed.
const RTMGRP_IPV4_IFADDR: u32 = 0x10;
const RTMGRP_IPV6_IFADDR: u32 = 0x100;
const NLMSG_ERROR: u16 = 2;
const NLM_F_REQUEST: u16 = 1;
const NLM_F_ACK: u16 = 4;
const NLM_F_REPLACE: u16 = 0x100;
const NLM_F_CREATE: u16 = 0x400;
const NLA_F_NESTED: u16 = 1 << 15;
const IFLA_MTU: u16 = 4;
const IFLA_AF_SPEC: u16 = 26;
const AF_INET: u16 = 2;
const AF_INET6: u16 = 10;
const IFLA_INET6_ADDR_GEN_MODE: u16 = 8;
const IN6_ADDR_GEN_MODE_NONE: u8 = 1;
const IFF_UP: u32 = 1;
const IFA_ADDRESS: u16 = 1;
const IFA_LOCAL: u16 = 2;
const IFA_CACHEINFO: u16 = 6;
const RT_TABLE_MAIN: u8 = 254;
const RTPROT_STATIC: u8 = 4;
const RT_SCOPE_UNIVERSE: u8 = 0;
const RTN_UNICAST: u8 = 1;
const RTA_DST: u16 = 1;
const RTA_OIF: u16 = 4;
const RTA_PRIORITY: u16 = 6;
const NDA_DST: u16 = 1;
const NTF_USE: u8 = 1;
/// The states of a neighbour whose hardware address is known: reachable,
/// stale, being asked again, or one that isn't asked (`neighbour.h`).
const NUD_VALID: u16 = 0x02 | 0x04 | 0x08 | 0x10 | 0x40 | 0x80;

/// How a route of Jadpo's is preferred, after any other to the same place:
/// Linux gives those it is told of 1024, and takes the lowest.
const LAST: u32 = 65_536;

/// A socket the kernel is asked through.
pub(super) fn socket() -> rustix::io::Result<OwnedFd> {
    let flags = SocketFlags::CLOEXEC;
    socket_with(AddressFamily::NETLINK, SocketType::RAW, flags, None)
}

/// One that hears of the machine's addresses.
pub(super) fn watch() -> rustix::io::Result<OwnedFd> {
    let watched = socket()?;
    let groups = RTMGRP_IPV4_IFADDR | RTMGRP_IPV6_IFADDR;
    bind(&watched, &SocketAddrNetlink::new(0, groups))?;
    Ok(watched)
}

/// Whether the machine's addresses may have changed since this was last
/// asked. The kernel says so before anything sent to a new one comes to the
/// machine. What it says isn't read: they are all looked at again.
pub(super) fn changed(watched: &OwnedFd) -> bool {
    /// More are left for the next time, which finds them changed again.
    const AT_ONCE: usize = 64;
    let mut room = [0; 16];
    for turn in 0..AT_ONCE {
        match recv(watched, &mut room, RecvFlags::DONTWAIT) {
            Ok(_) => {}
            Err(Errno::AGAIN) => return turn > 0,
            // Something it had no room for, or can't be told of.
            Err(_) => return true,
        }
    }
    true
}

/// Whether the kernel would have what is sent to `address` come to this
/// machine, or to more than one: by an address of its own, or by a route
/// that makes a whole network's so.
pub(super) fn is_here(socket: &OwnedFd, address: IpAddr) -> rustix::io::Result<bool> {
    let octets = match address {
        IpAddr::V4(address) => address.octets().to_vec(),
        IpAddr::V6(address) => address.octets().to_vec(),
    };
    send(
        socket,
        &request(RTM_GETROUTE, 0, NUMBER, &way(&octets)),
        SendFlags::empty(),
    )?;
    let mut room = [0; 1024];
    let (length, _) = recv(socket, &mut room, RecvFlags::DONTWAIT)?;
    comes_here(room.get(..length).unwrap_or_default())
}

/// Whether another machine on the interface `index` answers at `address`,
/// as far as the kernel knows. One before Linux 5.0 can't be asked.
pub(super) fn is_there(socket: &OwnedFd, index: u32, address: IpAddr) -> rustix::io::Result<bool> {
    send(
        socket,
        &request(RTM_GETNEIGH, 0, NUMBER, &neighbour(index, 0, address)),
        SendFlags::empty(),
    )?;
    let mut room = [0; 1024];
    let (length, _) = recv(socket, &mut room, RecvFlags::DONTWAIT)?;
    answers(room.get(..length).unwrap_or_default())
}

/// Has the kernel find out who answers at `address` on the interface
/// `index`, as it does before it sends anything there.
pub(super) fn look_for(socket: &OwnedFd, index: u32, address: IpAddr) -> rustix::io::Result<()> {
    let message = neighbour(index, NTF_USE, address);
    ask(socket, RTM_NEWNEIGH, NLM_F_CREATE, &message)
}

/// Brings the interface `name` up, with no address: its number.
///
/// The kernel gives an interface a link-local address as it comes up unless
/// it was told not to before, so that is a message of its own.
pub(super) fn bring_up(socket: &OwnedFd, name: &str) -> rustix::io::Result<u32> {
    let index = rustix::net::netdevice::name_to_index(socket, name)?;
    let no_address = attribute(IFLA_INET6_ADDR_GEN_MODE, &[IN6_ADDR_GEN_MODE_NONE]);
    let no_address = attribute(AF_INET6 | NLA_F_NESTED, &no_address);
    let mut settings = attribute(IFLA_MTU, &MTU.to_ne_bytes());
    settings.extend(attribute(IFLA_AF_SPEC | NLA_F_NESTED, &no_address));
    ask(socket, RTM_NEWLINK, 0, &link(index, 0, &settings))?;
    ask(socket, RTM_NEWLINK, 0, &link(index, IFF_UP, &[]))?;
    Ok(index)
}

/// Has the interface `index` hold `address`, on a network whose length is
/// `length` bits, or hold it for longer: used for new connections for
/// `preferred` seconds, and gone after `valid`, whether or not this process
/// lives.
pub(super) fn keep(
    socket: &OwnedFd,
    index: u32,
    (address, length): (Ipv6Addr, u8),
    (preferred, valid): (u32, u32),
) -> rustix::io::Result<()> {
    // Then when it was made and changed, which the kernel says itself.
    let lasts = [preferred, valid, 0, 0].map(u32::to_ne_bytes).concat();
    let mut message = at(index, address, length);
    message.extend(attribute(IFA_CACHEINFO, &lasts));
    ask(socket, RTM_NEWADDR, NLM_F_CREATE | NLM_F_REPLACE, &message)
}

/// Takes `address` from the interface `index`.
pub(super) fn remove(
    socket: &OwnedFd,
    index: u32,
    (address, length): (Ipv6Addr, u8),
) -> rustix::io::Result<()> {
    ask(socket, RTM_DELADDR, 0, &at(index, address, length))
}

/// Has the machine's route to `range` go by the interface `index`. It is
/// gone with the interface.
pub(super) fn route(socket: &OwnedFd, index: u32, range: Prefix) -> rustix::io::Result<()> {
    let flags = NLM_F_CREATE | NLM_F_REPLACE;
    ask(socket, RTM_NEWROUTE, flags, &to(index, range))
}

/// Takes that route back.
pub(super) fn unroute(socket: &OwnedFd, index: u32, range: Prefix) -> rustix::io::Result<()> {
    ask(socket, RTM_DELROUTE, 0, &to(index, range))
}

/// The number of each message: one is asked at a time, so any tells its
/// answer from none.
const NUMBER: u32 = 1;

/// Asks the kernel something, and hears whether it did it.
fn ask(socket: &OwnedFd, kind: u16, flags: u16, body: &[u8]) -> rustix::io::Result<()> {
    send(
        socket,
        &request(kind, NLM_F_ACK | flags, NUMBER, body),
        SendFlags::empty(),
    )?;
    // The kernel answers before `send` returns, so nothing is waited for.
    let mut room = [0; 512];
    let (length, _) = recv(socket, &mut room, RecvFlags::DONTWAIT)?;
    answer(room.get(..length).unwrap_or_default(), NUMBER)
}

/// An `ifaddrmsg` about `address` on the interface `index`.
fn at(index: u32, address: Ipv6Addr, length: u8) -> Vec<u8> {
    let [family, _] = AF_INET6.to_le_bytes();
    let mut out = vec![family, length, 0, 0];
    out.extend(index.to_ne_bytes());
    for kind in [IFA_LOCAL, IFA_ADDRESS] {
        out.extend(attribute(kind, &address.octets()));
    }
    out
}

/// An `rtmsg` about the route to `range` by the interface `index`.
fn to(index: u32, range: Prefix) -> Vec<u8> {
    let [family, _] = AF_INET6.to_le_bytes();
    let mut out = vec![family, Prefix::LENGTH, 0, 0];
    out.extend([RT_TABLE_MAIN, RTPROT_STATIC, RT_SCOPE_UNIVERSE, RTN_UNICAST]);
    out.extend(0_u32.to_ne_bytes());
    out.extend(attribute(RTA_DST, &range.address(0).octets()));
    out.extend(attribute(RTA_OIF, &index.to_ne_bytes()));
    out.extend(attribute(RTA_PRIORITY, &LAST.to_ne_bytes()));
    out
}

/// An `rtmsg` that asks for the way to the address of `octets`.
fn way(octets: &[u8]) -> Vec<u8> {
    let (family, bits) = match octets.len() {
        4 => (AF_INET, 32),
        _ => (AF_INET6, 128),
    };
    let [family, _] = family.to_le_bytes();
    let mut out = vec![family, bits, 0, 0, 0, 0, 0, 0];
    out.extend(0_u32.to_ne_bytes());
    out.extend(attribute(RTA_DST, octets));
    out
}

/// An `ndmsg` about whoever is at `address` on the interface `index`.
fn neighbour(index: u32, flags: u8, address: IpAddr) -> Vec<u8> {
    let (family, octets) = match address {
        IpAddr::V4(address) => (AF_INET, address.octets().to_vec()),
        IpAddr::V6(address) => (AF_INET6, address.octets().to_vec()),
    };
    let [family, _] = family.to_le_bytes();
    let mut out = vec![family, 0, 0, 0];
    out.extend(index.to_ne_bytes());
    // Its state, which is the kernel's to say; the flags, and a kind.
    out.extend([0, 0, flags, 0]);
    out.extend(attribute(NDA_DST, &octets));
    out
}

/// An `ifinfomsg` that turns `flags` on for the interface `index`, and what
/// else is set of it.
fn link(index: u32, flags: u32, settings: &[u8]) -> Vec<u8> {
    let mut out = vec![0; 4];
    out.extend(index.to_ne_bytes());
    out.extend(flags.to_ne_bytes());
    out.extend(flags.to_ne_bytes());
    out.extend(settings);
    out
}

/// An attribute, `value` padded to whole words after it.
fn attribute(kind: u16, value: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(u16::try_from(4 + value.len()).unwrap_or(4).to_ne_bytes());
    out.extend(kind.to_ne_bytes());
    out.extend(value);
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

/// A message asking the kernel for something.
fn request(kind: u16, flags: u16, number: u32, body: &[u8]) -> Vec<u8> {
    let length = u32::try_from(16 + body.len()).unwrap_or(16);
    let mut out = Vec::new();
    out.extend(length.to_ne_bytes());
    out.extend(kind.to_ne_bytes());
    out.extend((NLM_F_REQUEST | flags).to_ne_bytes());
    out.extend(number.to_ne_bytes());
    out.extend(0_u32.to_ne_bytes());
    out.extend(body);
    out
}

/// Whether the way the kernel answered with ends at this machine.
fn comes_here(message: &[u8]) -> rustix::io::Result<bool> {
    /// Where an `rtmsg` says what kind of way it is, after the header.
    const KIND: usize = 16 + 7;
    let is_way = message.get(4..6) == Some(&RTM_NEWROUTE.to_ne_bytes()[..])
        && message.get(8..12) == Some(&NUMBER.to_ne_bytes()[..]);
    if is_way {
        let kind = message.get(KIND).ok_or(Errno::BADMSG)?;
        return Ok(*kind != RTN_UNICAST);
    }
    match answer(message, NUMBER) {
        // There is no way there, so none here.
        Err(Errno::NETUNREACH | Errno::HOSTUNREACH) => Ok(false),
        Err(error) => Err(error),
        Ok(()) => Err(Errno::BADMSG),
    }
}

/// Whether the neighbour the kernel answered with has been heard from.
fn answers(message: &[u8]) -> rustix::io::Result<bool> {
    /// Where an `ndmsg` says its state, after the header.
    const STATE: usize = 16 + 8;
    let is_one = message.get(4..6) == Some(&RTM_NEWNEIGH.to_ne_bytes()[..])
        && message.get(8..12) == Some(&NUMBER.to_ne_bytes()[..]);
    if is_one {
        let state = message.get(STATE..).and_then(<[u8]>::first_chunk::<2>);
        let state = u16::from_ne_bytes(*state.ok_or(Errno::BADMSG)?);
        return Ok(state & NUD_VALID != 0);
    }
    match answer(message, NUMBER) {
        // It knows of none there.
        Err(Errno::NOENT) => Ok(false),
        Err(error) => Err(error),
        Ok(()) => Err(Errno::BADMSG),
    }
}

/// What the kernel said of message `number`.
fn answer(message: &[u8], number: u32) -> rustix::io::Result<()> {
    let word = |at: usize| <[u8; 4]>::try_from(message.get(at..at + 4)?).ok();
    let kind = message.get(4..6);
    let said = (kind == Some(&NLMSG_ERROR.to_ne_bytes()[..])
        && word(8) == Some(number.to_ne_bytes()))
    .then(|| word(16).map(i32::from_ne_bytes))
    .flatten();
    match said {
        Some(0) => Ok(()),
        // An error is its number, negated.
        Some(error @ -4095..0) => Err(Errno::from_raw_os_error(-error)),
        _ => Err(Errno::BADMSG),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_as_the_kernel_reads_it() {
        let mtu = attribute(IFLA_MTU, &MTU.to_ne_bytes());
        assert_eq!(mtu.len(), 8);
        // One byte, its length said without the padding.
        let mode = attribute(IFLA_INET6_ADDR_GEN_MODE, &[1]);
        assert_eq!((mode.len(), &mode[..2]), (8, &5_u16.to_ne_bytes()[..]));
        let message = request(RTM_NEWLINK, 0, 7, &link(3, IFF_UP, &mtu));
        assert_eq!(message.len(), 16 + 16 + 8);
        assert_eq!(message[..4], 40_u32.to_ne_bytes());
        assert_eq!(message[20..24], 3_u32.to_ne_bytes());
        // Two addresses, a header's and an attribute's length each more.
        let address = at(3, "fd00::1".parse().unwrap(), 64);
        assert_eq!(address.len(), 8 + 2 * 20);
        assert_eq!((address[0], address[1]), (10, 64));
        assert_eq!(address[4..8], 3_u32.to_ne_bytes());
        // An address, and two words, a header's length each more.
        let route = to(3, Prefix::of("fd00::".parse().unwrap()));
        assert_eq!(route.len(), 12 + 20 + 2 * 8);
        assert_eq!(route[..8], [10, 64, 0, 0, 254, 4, 0, 1]);
        assert_eq!(route[36..40], 3_u32.to_ne_bytes());
        // An address of either kind, whole.
        for (octets, family) in [(&[192, 0, 2, 1][..], 2), (&[0xFD; 16], 10)] {
            let way = way(octets);
            assert_eq!(way.len(), 12 + 4 + octets.len());
            assert_eq!(usize::from(way[1]), 8 * octets.len());
            assert_eq!((way[0], &way[16..]), (family, octets));
        }
    }

    /// Only a way to one other machine is none to this one.
    #[test]
    fn a_way_says_whether_it_ends_here() {
        let way = |kind: u8| {
            let mut body = vec![0; 12];
            body[7] = kind;
            request(RTM_NEWROUTE, 0, NUMBER, &body)
        };
        assert_eq!(comes_here(&way(RTN_UNICAST)), Ok(false));
        // Local, broadcast, anycast and multicast.
        for kind in 2..=5 {
            assert_eq!(comes_here(&way(kind)), Ok(true), "{kind}");
        }
        let said = |error: Errno| {
            let error = -error.raw_os_error();
            request(NLMSG_ERROR, 0, NUMBER, &error.to_ne_bytes())
        };
        assert_eq!(comes_here(&said(Errno::NETUNREACH)), Ok(false));
        assert_eq!(comes_here(&said(Errno::PERM)), Err(Errno::PERM));
        assert_eq!(comes_here(&way(RTN_UNICAST)[..20]), Err(Errno::BADMSG));
        assert_eq!(comes_here(&[]), Err(Errno::BADMSG));
    }

    /// One being looked for, or that wasn't found, isn't there.
    #[test]
    fn a_neighbour_is_there_once_it_was_heard_from() {
        let asked = neighbour(3, NTF_USE, "192.0.2.1".parse().unwrap());
        assert_eq!(asked.len(), 12 + 4 + 4);
        assert_eq!((asked[0], &asked[4..8]), (2, &3_u32.to_ne_bytes()[..]));
        assert_eq!((asked[10], &asked[16..]), (1, &[192, 0, 2, 1][..]));
        let asked = neighbour(3, 0, "fd00::1".parse().unwrap());
        assert_eq!((asked.len(), asked[0], asked[10]), (12 + 4 + 16, 10, 0));
        let is = |state: u16| {
            let mut body = vec![0; 12];
            body[8..10].copy_from_slice(&state.to_ne_bytes());
            request(RTM_NEWNEIGH, 0, NUMBER, &body)
        };
        for state in [0x02, 0x04, 0x08, 0x10, 0x40, 0x80] {
            assert_eq!(answers(&is(state)), Ok(true), "{state}");
        }
        for state in [0, 0x01, 0x20] {
            assert_eq!(answers(&is(state)), Ok(false), "{state}");
        }
        let said = |error: Errno| {
            let error = -error.raw_os_error();
            request(NLMSG_ERROR, 0, NUMBER, &error.to_ne_bytes())
        };
        assert_eq!(answers(&said(Errno::NOENT)), Ok(false));
        assert_eq!(answers(&said(Errno::OPNOTSUPP)), Err(Errno::OPNOTSUPP));
        assert_eq!(answers(&is(2)[..24]), Err(Errno::BADMSG));
        assert_eq!(answers(&[]), Err(Errno::BADMSG));
    }

    #[test]
    fn an_answer_is_the_one_asked_for() {
        let said = |error: i32, number: u32| {
            let mut body = error.to_ne_bytes().to_vec();
            body.extend([0; 16]);
            let mut message = request(NLMSG_ERROR, 0, number, &body);
            message.truncate(36);
            message
        };
        assert_eq!(answer(&said(0, 1), 1), Ok(()));
        assert_eq!(answer(&said(-1, 1), 1), Err(Errno::PERM));
        assert_eq!(answer(&said(-97, 1), 1), Err(Errno::AFNOSUPPORT));
        assert_eq!(answer(&said(0, 2), 1), Err(Errno::BADMSG));
        for impossible in [1, i32::MIN] {
            assert_eq!(answer(&said(impossible, 1), 1), Err(Errno::BADMSG));
        }
        assert_eq!(answer(&said(0, 1)[..18], 1), Err(Errno::BADMSG));
        assert_eq!(answer(&[], 1), Err(Errno::BADMSG));
    }
}
