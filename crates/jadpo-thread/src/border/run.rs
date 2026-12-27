//! The border router at work on the home's network (chunk MT17), on a
//! thread of its own: a raw socket for the messages routers and hosts send
//! each other, given to an [`Announcer`] and sent as it says, and the
//! addresses this machine has by them.
//!
//! What a neighbour can send is bounded before it is read as anything: one
//! message at a time into one buffer, [`BURST`] of them and then a pause,
//! while the kernel loses what doesn't fit. The kernel answers for the
//! machine's own addresses itself (neighbour discovery), so nothing here
//! does.

use std::io::IoSliceMut;
use std::net::{Ipv6Addr, SocketAddrV6};
use std::os::fd::AsRawFd as _;
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use async_io::{Async, Timer};
use futures_lite::future;
use nix::sys::socket::{ControlMessageOwned, MsgFlags, SockaddrIn6, recvmsg, setsockopt, sockopt};
use rustix::fd::OwnedFd;
use rustix::net::{
    AddressFamily, SendFlags, SocketFlags, SocketType, ipproto, socket_with, sockopt as options,
};

use super::announce::{Announcer, Sending, Standing};
use super::links::{Link, Links, Nowhere, up, ways};
use super::nd::{self, Prefix};
use super::{Doing, Interface, Known, Side, Waiting, netlink};

/// How often the machine's networks are looked at.
const LOOKING: Duration = Duration::from_secs(2);

/// How long the home's network may be away before another takes its place,
/// and before the log is told there is none.
const AWAY: Duration = Duration::from_secs(10);

/// The least time between two things the log is told.
const TELLING: Duration = Duration::from_secs(10);

/// The most messages read at once, and the pause after so many.
const BURST: usize = 32;
const PAUSE: Duration = Duration::from_millis(50);

/// How often what was announced is taken back as Jadpo stops, since a
/// wireless network may lose one, and how far apart.
const GOODBYES: u32 = 3;
const BETWEEN_GOODBYES: Duration = Duration::from_millis(100);

/// The border router, and all it holds.
pub(super) struct Work {
    interface: Interface,
    netlink: OwnedFd,
    links: Links,
    side: Side,
    doing: Arc<Mutex<Doing>>,
    /// The second half of the address its own interface has.
    host: u64,
    /// The address it has now, and why it hasn't the one it should.
    held: Option<Ipv6Addr>,
    unheld: Option<String>,
    on: Option<On>,
    /// When the machine's networks were last looked at.
    looked: Option<Instant>,
    /// Since when there is none to announce on, or nothing can be sent on
    /// the one there is, and why.
    nowhere: Option<(Instant, Waiting)>,
    /// What the log was last told, and when.
    told: Option<(Instant, Doing)>,
}

/// The network it announces on.
struct On {
    link: Link,
    socket: Async<OwnedFd>,
    announcer: Announcer,
    /// This machine's addresses in the ranges announced.
    addresses: Vec<Ipv6Addr>,
}

/// Runs it until `stopped` closes, then takes back what it announced.
pub(super) fn run(mut work: Work, stopped: &async_channel::Receiver<()>, say: &impl Fn(Doing)) {
    async_io::block_on(async {
        let stop = async {
            let _ = stopped.recv().await;
        };
        future::or(stop, work.run(say)).await;
        work.leave().await;
    });
}

impl Work {
    pub(super) fn new(
        interface: Interface,
        links: Links,
        side: Side,
        doing: Arc<Mutex<Doing>>,
    ) -> std::io::Result<Work> {
        Ok(Work {
            interface,
            netlink: netlink::socket()?,
            links,
            side,
            doing,
            // Another border router of the network has an address in the
            // same range, and its devices have theirs.
            host: random()?,
            held: None,
            unheld: None,
            on: None,
            looked: None,
            nowhere: None,
            told: None,
        })
    }

    async fn run(&mut self, say: &impl Fn(Doing)) {
        loop {
            let now = Instant::now();
            let known = self.side.known();
            self.hold(known);
            if let Known::Ours(_) = known
                && self.looked.is_none_or(|looked| now >= looked + LOOKING)
            {
                self.looked = Some(now);
                self.look(now);
            }
            self.announce(known, now);
            self.tell(known, now, say);
            let next = self.on.as_ref().and_then(|on| on.announcer.next());
            let wakes = next.map_or(now + LOOKING, |next| next.min(now + LOOKING));
            let changed = &self.side.0.changed.1;
            let socket = self.on.as_ref().map(|on| &on.socket);
            let heard = {
                let changed = pin!(async {
                    let _ = changed.recv().await;
                    false
                });
                let timed = pin!(async {
                    Timer::at(wakes).await;
                    false
                });
                let readable = pin!(async {
                    match socket {
                        Some(socket) if socket.readable().await.is_ok() => true,
                        _ => future::pending().await,
                    }
                });
                future::or(changed, future::or(readable, timed)).await
            };
            if heard && self.hear() {
                Timer::after(PAUSE).await;
            }
        }
    }

    /// Has Jadpo's own interface hold one address of the Thread network's
    /// while it is announced, and no route, so that nothing else sent there
    /// is lost in it.
    fn hold(&mut self, known: Known) {
        let wanted = match known {
            Known::Ours(network) => Some(network.route.address(self.host)),
            Known::Anothers | Known::Lost => None,
        };
        if wanted == self.held {
            return;
        }
        let index = self.interface.index;
        self.unheld = None;
        if let Some(held) = self.held.take() {
            let _ = netlink::remove(&self.netlink, index, (held, 128));
        }
        if let Some(wanted) = wanted {
            const ALWAYS: u32 = u32::MAX;
            match netlink::keep(&self.netlink, index, (wanted, 128), (ALWAYS, ALWAYS)) {
                Ok(()) => self.held = Some(wanted),
                // Tried again each time round.
                Err(error) => self.unheld = Some(error.to_string()),
            }
        }
    }

    /// Looks at the machine's networks, and moves to the one to announce
    /// on if it isn't on it: another, or the same by another address, where
    /// all is announced afresh. What was announced from an address that is
    /// gone can't be taken back, and runs out.
    fn look(&mut self, now: Instant) {
        let listed = |name: &str| {
            std::fs::read_to_string(format!("/proc/self/net/{name}")).unwrap_or_default()
        };
        let found = up(self.interface.index).map(|up| {
            let ways = ways(&listed("route"), &listed("ipv6_route"));
            self.links
                .choose(&up, &ways, self.on.as_ref().map(|on| &on.link))
        });
        let nowhere = match found {
            Err(error) => Waiting::Failed(error.to_string()),
            Ok(Err(Nowhere::Down)) => Waiting::Down,
            Ok(Err(Nowhere::Named(name))) => Waiting::Named(name),
            Ok(Err(Nowhere::Several(names))) => Waiting::Several(names),
            Ok(Ok(link)) => {
                let on = self.on.as_ref().map(|on| &on.link);
                if on == Some(&link) {
                    self.found();
                    return;
                }
                // One that is away may be back in a moment.
                let away = on.is_some_and(|on| on.index != link.index);
                let since = self.nowhere.as_ref().map(|(since, _)| *since);
                if away && since.is_none_or(|since| now < since + AWAY) {
                    self.nowhere.get_or_insert((now, Waiting::Down));
                    return;
                }
                match On::new(link) {
                    Ok(on) => {
                        self.close();
                        self.on = Some(on);
                        self.found();
                        return;
                    }
                    Err(error) => Waiting::Failed(error.to_string()),
                }
            }
        };
        let since = self.nowhere.take().map_or(now, |(since, _)| since);
        self.nowhere = Some((since, nowhere));
        if now >= since + AWAY {
            self.close();
        }
    }

    /// Leaves the network it was on, with the addresses it had there.
    fn close(&mut self) {
        if let Some(on) = self.on.take() {
            for address in on.addresses {
                let _ = netlink::remove(&self.netlink, on.link.index, (address, Prefix::LENGTH));
            }
        }
    }

    /// There is a network to announce on; that something can be sent there
    /// is known once it has been.
    fn found(&mut self) {
        self.nowhere = self
            .nowhere
            .take()
            .filter(|(_, why)| matches!(why, Waiting::Failed(_)));
    }

    fn failed(&mut self, why: &str) {
        self.nowhere
            .get_or_insert((Instant::now(), Waiting::Failed(why.to_string())));
    }

    /// Tells the announcer of the Thread network, and sends what it says.
    fn announce(&mut self, known: Known, now: Instant) {
        let Some(on) = &mut self.on else {
            return;
        };
        match known {
            Known::Ours(network) => on.announcer.network(Some(network), now),
            Known::Anothers => on.announcer.network(None, now),
            Known::Lost => on.announcer.lost(now),
        }
        while let Some(sending) = on.announcer.poll(now) {
            if let Err(error) = on.send(&self.netlink, &sending) {
                // The network it is on went, or is taken up afresh as it is
                // next looked at.
                self.failed(&error.to_string());
                self.close();
                return;
            }
            self.nowhere = None;
        }
    }

    /// Reads what neighbours said: whether there may be more than is read
    /// at once.
    fn hear(&mut self) -> bool {
        let Some(on) = &mut self.on else {
            return false;
        };
        for _ in 0..BURST {
            if !on.read(Instant::now()) {
                return false;
            }
        }
        true
    }

    /// Says what it does now, to whoever asks, and to the log when that
    /// changed.
    fn tell(&mut self, known: Known, now: Instant, say: &impl Fn(Doing)) {
        let ours = matches!(known, Known::Ours(_));
        let waits = self
            .nowhere
            .as_ref()
            .filter(|(since, _)| now >= *since + AWAY);
        let waits = match (&self.unheld, waits) {
            (Some(why), _) => Some(Waiting::Failed(why.clone())),
            (None, waits) => waits.map(|(_, why)| why.clone()),
        };
        let doing = match (waits.filter(|_| ours), &self.on) {
            (Some(why), _) => Doing::Waiting(why),
            _ if known == Known::Anothers => Doing::Anothers,
            (None, None) if ours => Doing::Looking { interface: None },
            (None, None) => Doing::Idle,
            (None, Some(on)) => {
                let interface = on.link.name.clone();
                match on.announcer.standing() {
                    Standing::Idle => Doing::Idle,
                    Standing::Looking => Doing::Looking {
                        interface: Some(interface),
                    },
                    Standing::Announcing { route, range } => Doing::Announcing {
                        interface,
                        route,
                        range,
                    },
                    Standing::Elsewhere { route } => {
                        Doing::Waiting(Waiting::Elsewhere { interface, route })
                    }
                }
            }
        };
        *self.doing.lock().unwrap_or_else(PoisonError::into_inner) = doing.clone();
        let (last, before) = match &self.told {
            Some((last, before)) => (Some(*last), before),
            None => (None, &Doing::Idle),
        };
        if doing != *before
            && !matches!(doing, Doing::Looking { .. })
            && last.is_none_or(|last| now >= last + TELLING)
        {
            say(doing.clone());
            self.told = Some((now, doing));
        }
    }

    /// Takes back what it announced.
    async fn leave(&mut self) {
        if let Some(on) = &mut self.on
            && let Some(goodbye) = on.announcer.stop(Instant::now())
        {
            for turn in 0..GOODBYES {
                if turn > 0 {
                    Timer::after(BETWEEN_GOODBYES).await;
                }
                let _ = on.put(nd::HOSTS, &goodbye);
            }
        }
        self.close();
        *self.doing.lock().unwrap_or_else(PoisonError::into_inner) = Doing::Idle;
    }
}

impl On {
    fn new(link: Link) -> rustix::io::Result<On> {
        let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
        let socket = socket_with(
            AddressFamily::INET6,
            SocketType::RAW,
            flags,
            Some(ipproto::ICMPV6),
        )?;
        options::set_ipv6_multicast_hops(&socket, u32::from(nd::HOP_LIMIT))?;
        setsockopt(&socket, sockopt::Ipv6RecvHopLimit, &true).map_err(errno)?;
        for group in [nd::HOSTS, nd::ROUTERS] {
            options::set_ipv6_add_membership(&socket, &group, link.index)?;
        }
        // To its link-local address, so all it hears is of this network,
        // and all it says comes from there.
        let own = SocketAddrV6::new(link.address, 0, 0, link.index);
        rustix::net::bind(&socket, &own)?;
        let seed = random().map_err(|_| rustix::io::Errno::IO)?;
        Ok(On {
            announcer: Announcer::new(link.address, seed),
            socket: Async::new(socket).map_err(|_| rustix::io::Errno::IO)?,
            link,
            addresses: Vec::new(),
        })
    }

    /// Sends a message, and has this machine take an address in each range
    /// it gives, as the hosts that hear it do: it doesn't hear itself, and
    /// couldn't answer them without.
    fn send(&mut self, netlink: &OwnedFd, sending: &Sending) -> rustix::io::Result<()> {
        self.put(sending.to, &sending.message)?;
        // The second half no other machine on the link has.
        let host = u64::try_from(self.link.address.to_bits() & u128::from(u64::MAX));
        for range in &sending.ranges {
            let address = range.prefix.address(host.unwrap_or_default());
            let lasts = (range.preferred, range.valid);
            netlink::keep(netlink, self.link.index, (address, Prefix::LENGTH), lasts)?;
            if !self.addresses.contains(&address) {
                self.addresses.push(address);
            }
        }
        Ok(())
    }

    fn put(&self, to: Ipv6Addr, message: &[u8]) -> rustix::io::Result<()> {
        let to = SocketAddrV6::new(to, 0, 0, self.link.index);
        rustix::net::sendto(&self.socket, message, SendFlags::NOSIGNAL, &to).map(|_| ())
    }

    /// Reads one message, if there is one: whether there was.
    fn read(&mut self, now: Instant) -> bool {
        let mut room = [0; nd::MESSAGE_MAX];
        let mut beside = nix::cmsg_space!(std::ffi::c_int);
        let mut parts = [IoSliceMut::new(&mut room)];
        let socket = self.socket.as_raw_fd();
        let flags = MsgFlags::MSG_DONTWAIT;
        let Ok(read) = recvmsg::<SockaddrIn6>(socket, &mut parts, Some(&mut beside), flags) else {
            return false;
        };
        let hop_limit = read.cmsgs().ok().and_then(|mut all| {
            all.find_map(|one| match one {
                ControlMessageOwned::Ipv6HopLimit(limit) => u8::try_from(limit).ok(),
                _ => None,
            })
        });
        let (length, whole) = (read.bytes, !read.flags.contains(MsgFlags::MSG_TRUNC));
        if let (Some(from), Some(hop_limit), true) = (read.address, hop_limit, whole) {
            let message = room.get(..length).unwrap_or_default();
            self.announcer.heard(from.ip(), hop_limit, message, now);
        }
        true
    }
}

fn errno(error: nix::errno::Errno) -> rustix::io::Errno {
    rustix::io::Errno::from_raw_os_error(error as i32)
}

fn random() -> std::io::Result<u64> {
    let mut random = [0; 8];
    getrandom::fill(&mut random).map_err(|_| std::io::Error::other("no random numbers"))?;
    Ok(u64::from_ne_bytes(random))
}
