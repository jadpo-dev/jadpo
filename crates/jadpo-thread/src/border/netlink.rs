//! What Linux's netlink is asked of an interface: of Jadpo's own, the
//! settings that keep it closed, then that it is up; and an address given
//! to it, or to the one on the home's network, and taken back.

use std::net::Ipv6Addr;

use rustix::fd::OwnedFd;
use rustix::io::Errno;
use rustix::net::{
    AddressFamily, RecvFlags, SendFlags, SocketFlags, SocketType, recv, send, socket_with,
};

/// Thread's largest packet, IPv6's smallest (RFC 4944).
const MTU: u32 = 1280;

/// Numbers of Linux's `rtnetlink.h`, `if_link.h`, `if_addr.h` and
/// `netlink.h`.
const RTM_NEWLINK: u16 = 16;
const RTM_NEWADDR: u16 = 20;
const RTM_DELADDR: u16 = 21;
const NLMSG_ERROR: u16 = 2;
const NLM_F_REQUEST: u16 = 1;
const NLM_F_ACK: u16 = 4;
const NLM_F_REPLACE: u16 = 0x100;
const NLM_F_CREATE: u16 = 0x400;
const NLA_F_NESTED: u16 = 1 << 15;
const IFLA_MTU: u16 = 4;
const IFLA_AF_SPEC: u16 = 26;
const AF_INET6: u16 = 10;
const IFLA_INET6_ADDR_GEN_MODE: u16 = 8;
const IN6_ADDR_GEN_MODE_NONE: u8 = 1;
const IFF_UP: u32 = 1;
const IFA_ADDRESS: u16 = 1;
const IFA_LOCAL: u16 = 2;
const IFA_CACHEINFO: u16 = 6;

/// A socket the kernel is asked through.
pub(super) fn socket() -> rustix::io::Result<OwnedFd> {
    let flags = SocketFlags::CLOEXEC;
    socket_with(AddressFamily::NETLINK, SocketType::RAW, flags, None)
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

/// Asks the kernel something, and hears whether it did it.
fn ask(socket: &OwnedFd, kind: u16, flags: u16, body: &[u8]) -> rustix::io::Result<()> {
    // One is asked at a time, so any number tells its answer from none.
    const NUMBER: u32 = 1;
    send(
        socket,
        &request(kind, flags, NUMBER, body),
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

/// A message asking to be answered whether it worked.
fn request(kind: u16, flags: u16, number: u32, body: &[u8]) -> Vec<u8> {
    let length = u32::try_from(16 + body.len()).unwrap_or(16);
    let mut out = Vec::new();
    out.extend(length.to_ne_bytes());
    out.extend(kind.to_ne_bytes());
    out.extend((NLM_F_REQUEST | NLM_F_ACK | flags).to_ne_bytes());
    out.extend(number.to_ne_bytes());
    out.extend(0_u32.to_ne_bytes());
    out.extend(body);
    out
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
