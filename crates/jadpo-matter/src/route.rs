//! The route check (area 11, "Through a border router on your
//! network"; chunk MT3): a Thread device behind a border router is reached
//! over IPv6 by the route the border router announces, and a machine that
//! doesn't take the route has none. Whether it has one is asked of the
//! system itself, by connecting a UDP socket, which sends nothing.
//!
//! Which interface that route leaves by, for a connection whose
//! `interface:` names one, a connected socket doesn't say: the address it is
//! given may be another interface's. So the system's own table is asked
//! ([`leaves_by`]): over netlink on Linux and a routing socket on a Mac,
//! neither of which needs a permission to read.

use std::net::Ipv6Addr;

use rs_matter::transport::network::Address;

/// What a machine needs to take a border router's routes, as the log and
/// `jadpo matter devices show` name it.
#[cfg(target_os = "linux")]
pub const ADVICE: &str = "on Linux the machine takes a border router's routes with the interface's `accept_ra` at 1, or 2 when it forwards packets, and `accept_ra_rt_info_max_plen` at 64";

#[cfg(not(target_os = "linux"))]
pub const ADVICE: &str = "the machine takes a border router's routes from its router advertisements, so it must be on the same network as the border router";

/// Whether this machine has a route to `addr`.
pub fn routable(addr: &Address) -> bool {
    let Some(addr) = addr.udp() else {
        return false;
    };
    let addr = match addr {
        std::net::SocketAddr::V6(v6) => match v6.ip().to_ipv4_mapped() {
            Some(v4) => std::net::SocketAddr::from((v4, v6.port())),
            None => addr,
        },
        std::net::SocketAddr::V4(_) => addr,
    };
    let local: std::net::SocketAddr = match addr {
        std::net::SocketAddr::V4(_) => (std::net::Ipv4Addr::UNSPECIFIED, 0).into(),
        std::net::SocketAddr::V6(_) => (std::net::Ipv6Addr::UNSPECIFIED, 0).into(),
    };
    std::net::UdpSocket::bind(local)
        .and_then(|socket| socket.connect(addr))
        .is_ok()
}

/// The number of the interface this machine's route to `to` leaves by,
/// `None` when it has no route there. Nothing is sent to `to`.
pub(crate) fn leaves_by(to: Ipv6Addr) -> std::io::Result<Option<u32>> {
    system::leaves_by(to)
}

/// How long the system has to answer, which it does before the question's
/// `write` returns.
#[cfg(any(target_os = "linux", target_os = "macos"))]
const ANSWERS: std::time::Duration = std::time::Duration::from_millis(100);

/// The bytes of `message` at `at`.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn bytes<const N: usize>(message: &[u8], at: usize) -> Option<[u8; N]> {
    message.get(at..at.checked_add(N)?)?.try_into().ok()
}

#[cfg(target_os = "linux")]
mod system {
    use std::io::{Error, ErrorKind, Read, Write};
    use std::net::Ipv6Addr;

    use socket2::{Domain, Socket, Type};

    use super::bytes;

    /// Numbers of Linux's `socket.h`, `netlink.h`, `rtnetlink.h` and
    /// `errno.h`.
    const AF_NETLINK: i32 = 16;
    const AF_INET6: u8 = 10;
    const NLMSG_ERROR: u16 = 2;
    const NLM_F_REQUEST: u16 = 1;
    const RTM_NEWROUTE: u16 = 24;
    const RTM_GETROUTE: u16 = 26;
    const RTA_DST: u16 = 1;
    const RTA_OIF: u16 = 4;
    const ENETUNREACH: i32 = 101;
    const EHOSTUNREACH: i32 = 113;

    /// A netlink message's header, and an `rtmsg` after it.
    const HEADER: usize = 16;
    const RTMSG: usize = 12;

    /// The question's number, the only one its socket is asked.
    const NUMBER: u32 = 1;

    pub(super) fn leaves_by(to: Ipv6Addr) -> std::io::Result<Option<u32>> {
        let mut socket = Socket::new(Domain::from(AF_NETLINK), Type::RAW, None)?;
        socket.set_read_timeout(Some(super::ANSWERS))?;
        socket.write_all(&question(to))?;
        let mut room = [0; 1024];
        let length = socket.read(&mut room)?;
        answer(room.get(..length).unwrap_or_default())
    }

    /// Asks which way what is sent to `to` goes.
    pub(super) fn question(to: Ipv6Addr) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(48_u32.to_ne_bytes());
        out.extend(RTM_GETROUTE.to_ne_bytes());
        out.extend(NLM_F_REQUEST.to_ne_bytes());
        out.extend(NUMBER.to_ne_bytes());
        out.extend([0; 4]);
        out.extend([AF_INET6, 128, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend(20_u16.to_ne_bytes());
        out.extend(RTA_DST.to_ne_bytes());
        out.extend(to.octets());
        out
    }

    /// The interface the way the kernel answered with leaves by.
    pub(super) fn answer(message: &[u8]) -> std::io::Result<Option<u32>> {
        let odd = || Error::from(ErrorKind::InvalidData);
        let kind = bytes(message, 4).map(u16::from_ne_bytes);
        if bytes(message, 8).map(u32::from_ne_bytes) != Some(NUMBER) {
            return Err(odd());
        }
        if kind == Some(NLMSG_ERROR) {
            // An error is its number, negated.
            let error = bytes(message, HEADER).map(i32::from_ne_bytes);
            return match error.and_then(i32::checked_neg) {
                Some(ENETUNREACH | EHOSTUNREACH) => Ok(None),
                Some(error @ 1..) => Err(Error::from_raw_os_error(error)),
                _ => Err(odd()),
            };
        }
        if kind != Some(RTM_NEWROUTE) {
            return Err(odd());
        }
        let mut at = HEADER + RTMSG;
        while let Some(length) = bytes(message, at).map(u16::from_ne_bytes) {
            if bytes(message, at + 2).map(u16::from_ne_bytes) == Some(RTA_OIF) {
                let index = bytes(message, at + 4).map(u32::from_ne_bytes);
                return index.map(Some).ok_or_else(odd);
            }
            // Its own header at least, and whole words.
            at += usize::from(length).max(4).next_multiple_of(4);
        }
        Err(odd())
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::io::{Error, ErrorKind, Read, Write};
    use std::net::Ipv6Addr;
    use std::sync::atomic::{AtomicU32, Ordering};

    use socket2::{Domain, Protocol, Socket, Type};

    use super::bytes;

    /// Numbers of a Mac's `sys/socket.h`, `net/route.h` and `errno.h`.
    const PF_ROUTE: i32 = 17;
    const AF_INET6: u8 = 30;
    const RTM_VERSION: u8 = 5;
    const RTM_GET: u8 = 4;
    const RTA_DST: i32 = 1;
    const RTF_REJECT: i32 = 0x8;
    const RTF_BLACKHOLE: i32 = 0x1000;
    const ESRCH: i32 = 3;
    const ENETUNREACH: i32 = 51;
    const EHOSTUNREACH: i32 = 65;

    /// An `rt_msghdr`, and a `sockaddr_in6`.
    const HEADER: usize = 92;
    const ADDRESS: u8 = 28;

    /// Every routing socket hears of each change to the table and of each
    /// other's answers, and loses what it has no room for: how many are read
    /// for the answer, the room for them, and how often one lost is asked
    /// for again.
    const READ: usize = 256;
    const ROOM: usize = 128 * 1024;
    const ASKED: usize = 3;

    /// The number of the next question, which tells its answer from that of
    /// another thread's.
    static NEXT: AtomicU32 = AtomicU32::new(1);

    pub(super) fn leaves_by(to: Ipv6Addr) -> std::io::Result<Option<u32>> {
        let mut asked = ask(to);
        for _ in 1..ASKED {
            match &asked {
                Err(error) if unanswered(error) => asked = ask(to),
                _ => break,
            }
        }
        asked
    }

    fn unanswered(error: &Error) -> bool {
        matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock)
    }

    fn ask(to: Ipv6Addr) -> std::io::Result<Option<u32>> {
        let family = Protocol::from(i32::from(AF_INET6));
        let mut socket = Socket::new(Domain::from(PF_ROUTE), Type::RAW, Some(family))?;
        socket.set_read_timeout(Some(super::ANSWERS))?;
        // Where it refuses, the room it gives by itself has to do.
        let _ = socket.set_recv_buffer_size(ROOM);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        match socket.write(&question(to, number)) {
            Ok(_) => {}
            // It says that there is no route as it takes the question.
            Err(error) if none(error.raw_os_error()) => return Ok(None),
            Err(error) => return Err(error),
        }
        let mut room = [0; 2048];
        for _ in 0..READ {
            let length = socket.read(&mut room)?;
            let message = room.get(..length).unwrap_or_default();
            if let Some(answer) = answer(message, number, std::process::id()) {
                return answer;
            }
        }
        Err(ErrorKind::TimedOut.into())
    }

    fn none(error: Option<i32>) -> bool {
        matches!(error, Some(ESRCH | ENETUNREACH | EHOSTUNREACH))
    }

    /// Asks which way what is sent to `to` goes.
    pub(super) fn question(to: Ipv6Addr, number: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(120_u16.to_ne_bytes());
        out.extend([RTM_VERSION, RTM_GET]);
        out.extend([0; 8]);
        out.extend(RTA_DST.to_ne_bytes());
        out.extend([0; 4]);
        out.extend(number.to_ne_bytes());
        out.resize(HEADER, 0);
        out.extend([ADDRESS, AF_INET6, 0, 0, 0, 0, 0, 0]);
        out.extend(to.octets());
        out.extend([0; 4]);
        out
    }

    /// What `message` says of the interface, if it is the answer to
    /// question `number` of the process `own`.
    pub(super) fn answer(
        message: &[u8],
        number: u32,
        own: u32,
    ) -> Option<std::io::Result<Option<u32>>> {
        let word = |at: usize| bytes(message, at).map(i32::from_ne_bytes);
        let [version, kind] = bytes(message, 2)?;
        let asked = bytes(message, 16).map(u32::from_ne_bytes) == Some(own)
            && bytes(message, 20).map(u32::from_ne_bytes) == Some(number);
        if version != RTM_VERSION || kind != RTM_GET || !asked {
            return None;
        }
        let index = u32::from(u16::from_ne_bytes(bytes(message, 4)?));
        Some(match (word(24)?, word(8)?) {
            (0, flags) if flags & (RTF_REJECT | RTF_BLACKHOLE) != 0 => Ok(None),
            (0, _) if index == 0 => Err(ErrorKind::InvalidData.into()),
            (0, _) => Ok(Some(index)),
            (error, _) if none(Some(error)) => Ok(None),
            (error, _) => Err(Error::from_raw_os_error(error)),
        })
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod system {
    pub(super) fn leaves_by(_: std::net::Ipv6Addr) -> std::io::Result<Option<u32>> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loopback_address_is_routable() {
        assert!(routable(&Address::Udp("127.0.0.1:5540".parse().unwrap())));
        assert!(routable(&Address::Udp(
            "[::ffff:127.0.0.1]:5540".parse().unwrap()
        )));
    }

    /// Asked of the system itself. A machine may have no IPv6 at all, and
    /// then has no route.
    #[test]
    fn the_system_says_which_interface_a_route_leaves_by() {
        let own = Ipv6Addr::LOCALHOST;
        let there = routable(&Address::Udp((own, 5540).into()));
        let loopback = if_addrs::get_if_addrs()
            .unwrap()
            .into_iter()
            .find(|one| one.is_loopback())
            .and_then(|one| one.index);
        assert!(loopback.is_some());
        assert_eq!(leaves_by(own).unwrap(), loopback.filter(|_| there));
    }

    /// Many threads ask at once, and each has its own answer.
    #[test]
    fn questions_asked_at_once_have_their_own_answers() {
        let expected = leaves_by(Ipv6Addr::LOCALHOST).unwrap();
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..20 {
                        // Documentation's range (RFC 9637): on no interface.
                        let _ = leaves_by("3fff::1".parse().unwrap());
                        assert_eq!(leaves_by(Ipv6Addr::LOCALHOST).unwrap(), expected);
                    }
                });
            }
        });
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_kernels_answer_is_read_within_its_bounds() {
        let asked = system::question("fd00::1".parse().unwrap());
        assert_eq!(asked.len(), 48);
        let mut way = asked.clone();
        way[4..6].copy_from_slice(&24_u16.to_ne_bytes());
        // A way that names no interface.
        assert!(system::answer(&way).is_err());
        way.extend(8_u16.to_ne_bytes());
        way.extend(4_u16.to_ne_bytes());
        way.extend(7_u32.to_ne_bytes());
        assert_eq!(system::answer(&way).unwrap(), Some(7));
        for cut in 0..way.len() {
            assert!(system::answer(&way[..cut]).is_err(), "{cut}");
        }
        let error = |number: i32| {
            let mut out = asked[..16].to_vec();
            out[4..6].copy_from_slice(&2_u16.to_ne_bytes());
            out.extend((-number).to_ne_bytes());
            out
        };
        assert_eq!(system::answer(&error(101)).unwrap(), None);
        assert_eq!(system::answer(&error(113)).unwrap(), None);
        assert!(system::answer(&error(1)).is_err());
        assert!(system::answer(&error(0)).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_systems_answer_is_read_within_its_bounds() {
        let mut way = system::question("fd00::1".parse().unwrap(), 9);
        assert_eq!(way.len(), 120);
        way[4..6].copy_from_slice(&7_u16.to_ne_bytes());
        way[16..20].copy_from_slice(&5_u32.to_ne_bytes());
        let read = |way: &[u8]| system::answer(way, 9, 5);
        assert_eq!(read(&way).unwrap().unwrap(), Some(7));
        // Another's question, or another process's.
        assert!(system::answer(&way, 8, 5).is_none());
        assert!(system::answer(&way, 9, 6).is_none());
        for cut in 0..28 {
            assert!(read(&way[..cut]).is_none(), "{cut}");
        }
        // One that refuses what is sent there, and none at all.
        way[8..12].copy_from_slice(&0x8_i32.to_ne_bytes());
        assert_eq!(read(&way).unwrap().unwrap(), None);
        way[8..12].copy_from_slice(&0_i32.to_ne_bytes());
        way[24..28].copy_from_slice(&3_i32.to_ne_bytes());
        assert_eq!(read(&way).unwrap().unwrap(), None);
        way[24..28].copy_from_slice(&1_i32.to_ne_bytes());
        assert!(read(&way).unwrap().is_err());
    }
}
