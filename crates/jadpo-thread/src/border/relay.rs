//! What passes between the home's network and the Thread network, on the
//! home's side (chunk MT19): the sockets of a [`Gate`], which decides it.
//!
//! Linux forwards nothing here. It would for every network the machine is
//! on, or for none, by a setting of the whole machine's; so Jadpo takes the
//! packets itself, off the one network:
//!
//! - **In**: a packet socket gets a copy of each packet that came by the
//!   home's network, to this machine's own hardware address, for the Thread
//!   network's range, and of no other: the kernel has a filter to that end,
//!   and what it lets by is looked at again. The kernel drops its own, as
//!   it isn't to forward, and doesn't say so to the sender since it has a
//!   route there ([`super::run`]).
//! - **Out**: a raw socket, held to that network, sends the device's packet
//!   as it is. The kernel finds the host, and what the machine's firewall
//!   says of what it sends holds.
//! - **To a host with no IPv6**: a socket for each session, held to that
//!   network and connected to that host.
//!
//! What is to a host waits until the kernel has heard from another machine
//! there. The machine may be given an address at any moment, also between
//! Jadpo's last look at those it has and the packet's leaving, which the
//! kernel would then hand to the machine itself. One it is given is nobody
//! else's, so nothing was on its way there.
//!
//! All of them are gone with the process, however it ends, and so is what
//! they did.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::io::IoSliceMut;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddrV4, SocketAddrV6};
use std::os::fd::AsRawFd as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_io::Async;
use futures_lite::future;
use nix::sys::socket::{LinkAddr, MsgFlags, recvmsg, setsockopt, sockopt};
use rustix::event::{Timespec, epoll};
use rustix::fd::OwnedFd;
use rustix::io::Errno;
use rustix::net::{
    AddressFamily, RecvFlags, SendFlags, SocketFlags, SocketType, connect, eth, ipproto, recv,
    send, sendto, socket_with,
};
use socket2::{SockFilter, SockRef};

use super::gate::{Around, COUNTED, Gate, LOOKED_AT, Passed, Passing};
use super::links::Link;
use super::nat64::{Far, Mapped};
use super::nd::Prefix;
use super::packet::Undelivered;
use super::run::{BURST, errno};
use super::{Side, netlink};
use crate::srp::Registered;

/// A packet that came to this machine's own hardware address (Linux's
/// `if_packet.h`), not to everyone's or, on a network that shows it all, to
/// another machine's.
const TO_THIS_MACHINE: u8 = 0;

/// How long the kernel's word that a host is another machine's is taken: one
/// that has gone is found out by what is sent to it, within seconds.
const TAKEN: Duration = Duration::from_secs(1);

/// How long what is to a host waits for it to be found, as long as the
/// kernel asks for it; how often it is looked at; and how much waits, in all
/// and for one host, as the kernel keeps for one.
const FINDING: Duration = Duration::from_secs(3);
const AGAIN: Duration = Duration::from_millis(20);
const WAITING: usize = 32;
const WAITING_EACH: usize = 3;

/// The gate, and its sockets while it is open.
pub(super) struct Relay {
    gate: Gate,
    on: Option<Sockets>,
    /// The services it was last told of.
    registered: Arc<Vec<Registered>>,
}

struct Sockets {
    link: Link,
    range: Prefix,
    heard: Async<OwnedFd>,
    says: OwnedFd,
    /// What the kernel is asked of an address through, and those it said
    /// are other machines', each with how long that is taken.
    asks: OwnedFd,
    others: HashMap<IpAddr, Instant>,
    /// What is to hosts that are being found, in order, and when they are
    /// looked at again.
    waiting: VecDeque<Waiting>,
    again: Instant,
    sessions: HashMap<u32, OwnedFd>,
    /// Who each session is with, from when it is to begin.
    hosts: HashMap<u32, Ipv4Addr>,
    /// Which of the sessions have something to read.
    answered: Async<OwnedFd>,
}

/// Something to a host that is being found.
struct Waiting {
    passing: Passing,
    to: IpAddr,
    since: Instant,
}

/// Whose an address is, by the kernel's word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holder {
    /// Another machine's, which it has heard from.
    Another,
    /// This machine's, or it can't be told.
    Here,
    /// Nobody's yet: it is looking.
    Unknown,
}

/// What becomes of something that is to be sent.
enum Sending {
    Now(Passing),
    /// It is kept until its host is found.
    Later,
    /// It isn't sent: it is to this machine, or its host wasn't found.
    Not(Passing, Undelivered),
}

impl Relay {
    /// A closed one, that hosts with no IPv6 are at `mapped` through.
    pub(super) fn new(mapped: Mapped) -> Relay {
        Relay {
            gate: Gate::new(mapped),
            on: None,
            registered: Arc::default(),
        }
    }

    /// Is open between the Thread network and the home's on `link`, where
    /// the machine is `around`, or closed if there is none. One whose
    /// sockets can't be had is closed.
    pub(super) fn keep(
        &mut self,
        wanted: Option<(&Link, Around)>,
        now: Instant,
    ) -> rustix::io::Result<()> {
        let is_on = |on: &Sockets| {
            let there = wanted.as_ref();
            there.is_some_and(|(link, around)| on.link == **link && on.range == around.range)
        };
        if !self.on.as_ref().is_some_and(is_on) {
            self.gate.is_at(None, now);
            self.on = None;
            if let Some((link, around)) = &wanted {
                self.on = Some(Sockets::open(link, around.range)?);
            }
        }
        self.gate.is_at(wanted.map(|(_, around)| around), now);
        Ok(())
    }

    /// The Matter services devices have registered with Jadpo.
    pub(super) fn devices(&mut self, registered: &Arc<Vec<Registered>>) {
        if !Arc::ptr_eq(&self.registered, registered) {
            self.gate.devices(registered);
            self.registered = Arc::clone(registered);
        }
    }

    /// The machine's addresses are others, or may be, so what is one of
    /// them is asked again.
    pub(super) fn moved(&mut self) {
        if let Some(on) = &mut self.on {
            on.others.clear();
        }
    }

    /// The home's ranges passed between now, and whether it has more.
    pub(super) fn ranges(&self) -> (&[Prefix], bool) {
        self.gate.ranges()
    }

    pub(super) fn is_passing(&self) -> bool {
        self.on.is_some()
    }

    pub(super) fn passed(&self) -> Passed {
        self.gate.passed()
    }

    /// Where hosts with no IPv6 are.
    pub(super) fn mapped(&self) -> Mapped {
        self.gate.mapped()
    }

    /// When something is over by itself.
    pub(super) fn next(&self) -> Option<Instant> {
        let waiting = self.on.as_ref().filter(|on| !on.waiting.is_empty());
        let again = waiting.map(|on| on.again);
        self.gate.next().into_iter().chain(again).min()
    }

    /// Waits until there is something to hear.
    pub(super) async fn readable(&self) {
        match &self.on {
            Some(on) => {
                let _ = future::or(on.heard.readable(), on.answered.readable()).await;
            }
            None => future::pending().await,
        }
    }

    /// Reads what came by the home's network: whether there may be more
    /// than is read at once.
    pub(super) fn hear(&mut self, now: Instant) -> bool {
        let Some(on) = &self.on else {
            return false;
        };
        let mut room = [0; LOOKED_AT];
        let mut more = true;
        for _ in 0..BURST {
            match on.read(&mut room) {
                Ok(Some(length)) => {
                    let start = room.get(..length).unwrap_or(&room);
                    self.gate.from_home(start, length, now);
                }
                Ok(None) => {}
                Err(_) => {
                    more = false;
                    break;
                }
            }
        }
        // One from each at a time: the rest are there the next time.
        for number in on.ready() {
            let Some(session) = on.sessions.get(&number) else {
                continue;
            };
            match recv(session, &mut room[..], RecvFlags::DONTWAIT) {
                Ok((length, _)) => {
                    let data = room.get(..length).unwrap_or_default();
                    self.gate.from_session(number, data, now);
                }
                Err(error) => {
                    if let Some(why) = undelivered(error) {
                        self.gate.session_failed(number, why, now);
                    }
                }
            }
        }
        more
    }

    /// Takes what came from the Thread network, and sends all there is to
    /// send, each way: whether there may be more. Nothing is taken once the
    /// machine's addresses `moved`, until it is told where the machine is.
    pub(super) fn pass(
        &mut self,
        side: &Side,
        now: Instant,
        mut moved: impl FnMut() -> bool,
    ) -> bool {
        self.gate.expire(now);
        let mut more = true;
        for _ in 0..BURST {
            if moved() {
                return true;
            }
            let Some(packet) = side.left() else {
                more = false;
                break;
            };
            self.gate.from_thread(&packet, now);
            self.send(side, now);
        }
        self.send(side, now);
        more
    }

    /// Sends all there is to send, first what waited longest.
    fn send(&mut self, side: &Side, now: Instant) {
        let waited = self.on.as_mut().map(|on| on.waited(now));
        let mut waited = waited.unwrap_or_default();
        loop {
            let (passing, since) = match waited.pop_front() {
                Some(waiting) => (waiting.passing, waiting.since),
                None => match self.gate.poll() {
                    Some(passing) => (passing, now),
                    None => return,
                },
            };
            let Some(on) = &mut self.on else {
                continue;
            };
            let passing = match on.sending(passing, since, now) {
                Sending::Now(passing) => passing,
                Sending::Later => continue,
                Sending::Not(Passing::Begins(number, _) | Passing::Says(number, _), why) => {
                    self.gate.session_failed(number, why, now);
                    continue;
                }
                Sending::Not(_, Undelivered::Prohibited) => {
                    self.gate.was_here();
                    continue;
                }
                // Lost, as what the kernel finds no host for is.
                Sending::Not(..) => continue,
            };
            match passing {
                Passing::Home(packet) => on.put(&packet),
                Passing::Thread(packet) => {
                    if !side.enter(packet) {
                        self.gate.lost();
                    }
                }
                Passing::Begins(number, far) => {
                    if let Err(error) = on.begin(number, far) {
                        let why = undelivered(error).unwrap_or(Undelivered::NoHost);
                        self.gate.session_failed(number, why, now);
                    }
                }
                Passing::Says(number, data) => {
                    if let Some(session) = on.sessions.get(&number)
                        && let Err(error) = send(session, &data, SendFlags::NOSIGNAL)
                        && let Some(why) = undelivered(error)
                    {
                        self.gate.session_failed(number, why, now);
                    }
                }
                Passing::Ends(number) => on.end(number),
            }
        }
    }
}

/// What a session's socket fails of, unless it only has no room, or nothing
/// to read, for now.
fn undelivered(error: Errno) -> Option<Undelivered> {
    match error {
        Errno::AGAIN | Errno::NOBUFS | Errno::INTR => None,
        Errno::CONNREFUSED => Some(Undelivered::NoPort),
        Errno::MSGSIZE => Some(Undelivered::TooBig),
        Errno::PERM | Errno::ACCESS => Some(Undelivered::Prohibited),
        _ => Some(Undelivered::NoHost),
    }
}

impl Sockets {
    fn open(link: &Link, range: Prefix) -> rustix::io::Result<Sockets> {
        let name = OsString::from(&link.name);
        let heard = socket(AddressFamily::PACKET, SocketType::DGRAM, eth::IPV6)?;
        let filter = filter(link.index, range);
        SockRef::from(&heard)
            .attach_filter(&filter)
            .map_err(|error| Errno::from_io_error(&error).unwrap_or(Errno::IO))?;
        // Whose packets say themselves where they are from and to.
        let says = socket(AddressFamily::INET6, SocketType::RAW, ipproto::RAW)?;
        setsockopt(&says, sockopt::BindToDevice, &name).map_err(errno)?;
        let watched = |socket| Async::new_nonblocking(socket).map_err(|_| Errno::IO);
        Ok(Sockets {
            link: link.clone(),
            range,
            heard: watched(heard)?,
            says,
            asks: netlink::socket()?,
            others: HashMap::new(),
            waiting: VecDeque::new(),
            again: Instant::now(),
            sessions: HashMap::new(),
            hosts: HashMap::new(),
            answered: watched(epoll::create(epoll::CreateFlags::CLOEXEC)?)?,
        })
    }

    /// Reads one packet: how long it is, or none if it isn't one to look
    /// at. What was there before the filter was may be any at all.
    fn read(&self, room: &mut [u8]) -> nix::Result<Option<usize>> {
        let mut parts = [IoSliceMut::new(room)];
        let flags = MsgFlags::MSG_DONTWAIT | MsgFlags::MSG_TRUNC;
        let read = recvmsg::<LinkAddr>(self.heard.as_raw_fd(), &mut parts, None, flags)?;
        let is_ours = read.address.is_some_and(|by| {
            u32::try_from(by.ifindex()) == Ok(self.link.index) && by.pkttype() == TO_THIS_MACHINE
        });
        Ok(is_ours.then_some(read.bytes))
    }

    /// The sessions that have something to read, a burst of them at most.
    fn ready(&self) -> Vec<u32> {
        let mut events = Vec::with_capacity(BURST);
        let at_once = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let spare = rustix::buffer::spare_capacity(&mut events);
        let _ = epoll::wait(&self.answered, spare, Some(&at_once));
        let number = |event: &epoll::Event| u32::try_from(event.data.u64()).ok();
        events.iter().filter_map(number).collect()
    }

    /// Whose `host` is, by the kernel's word, which is what decides where a
    /// packet goes. It is asked again once the machine's addresses change,
    /// or after a while.
    fn holder(&mut self, host: IpAddr, now: Instant) -> Holder {
        if self.others.get(&host).is_some_and(|until| now < *until) {
            return Holder::Another;
        }
        if netlink::is_here(&self.asks, host) != Ok(false) {
            return Holder::Here;
        }
        let index = self.link.index;
        match netlink::is_there(&self.asks, index, host) {
            // Before Linux 5.0 there is no asking, only its way there.
            Ok(true) | Err(Errno::OPNOTSUPP) => {
                if self.others.len() >= COUNTED {
                    self.others.clear();
                }
                self.others.insert(host, now + TAKEN);
                Holder::Another
            }
            Ok(false) | Err(_) => {
                let _ = netlink::look_for(&self.asks, index, host);
                Holder::Unknown
            }
        }
    }

    /// The host `passing` is to, if it is to one.
    fn to(&mut self, passing: &Passing) -> Option<IpAddr> {
        match passing {
            Passing::Home(packet) => destination(packet).map(IpAddr::V6),
            Passing::Begins(number, far) => {
                self.hosts.insert(*number, far.host());
                Some(IpAddr::V4(far.host()))
            }
            Passing::Says(number, _) => self.hosts.get(number).copied().map(IpAddr::V4),
            Passing::Thread(_) | Passing::Ends(_) => None,
        }
    }

    /// Whether `passing`, there to be sent `since`, is sent now: behind
    /// whatever waits for the same host.
    fn sending(&mut self, passing: Passing, since: Instant, now: Instant) -> Sending {
        let Some(to) = self.to(&passing) else {
            return Sending::Now(passing);
        };
        let before = self.waiting.iter().filter(|one| one.to == to).count();
        if before == 0 {
            match self.holder(to, now) {
                Holder::Another => return Sending::Now(passing),
                Holder::Here => return Sending::Not(passing, Undelivered::Prohibited),
                Holder::Unknown => {}
            }
        }
        let fits = before < WAITING_EACH && self.waiting.len() < WAITING;
        if !fits || now >= since + FINDING {
            return Sending::Not(passing, Undelivered::NoHost);
        }
        if self.waiting.is_empty() {
            self.again = now + AGAIN;
        }
        self.waiting.push_back(Waiting { passing, to, since });
        Sending::Later
    }

    /// What waited, when it is time to look again.
    fn waited(&mut self, now: Instant) -> VecDeque<Waiting> {
        match now >= self.again {
            true => std::mem::take(&mut self.waiting),
            false => VecDeque::new(),
        }
    }

    /// Ends the session `number`, with all that waits to be said in it.
    fn end(&mut self, number: u32) {
        self.sessions.remove(&number);
        self.hosts.remove(&number);
        self.waiting.retain(|one| {
            !matches!(one.passing, Passing::Begins(of, _) | Passing::Says(of, _) if of == number)
        });
    }

    /// Sends a device's packet to the host it is to. One the network has no
    /// room for is lost, as it may lose any.
    fn put(&self, packet: &[u8]) {
        if let Some(to) = destination(packet) {
            let to = SocketAddrV6::new(to, 0, 0, self.link.index);
            let _ = sendto(&self.says, packet, SendFlags::NOSIGNAL, &to);
        }
    }

    /// Opens the socket of the session `number`, connected to who it is
    /// with, so that nobody else is heard by it.
    fn begin(&mut self, number: u32, far: Far) -> rustix::io::Result<()> {
        let (socket, to) = match far {
            Far::Datagrams(to) => (
                socket(AddressFamily::INET, SocketType::DGRAM, ipproto::UDP)?,
                to,
            ),
            Far::Pings(host) => (
                socket(AddressFamily::INET, SocketType::RAW, ipproto::ICMP)?,
                SocketAddrV4::new(host, 0),
            ),
        };
        let name = OsString::from(&self.link.name);
        setsockopt(&socket, sockopt::BindToDevice, &name).map_err(errno)?;
        // It is told too when the host's own firewall refuses it. That no
        // host is there the kernel would say by its loopback, which a
        // socket held to a network doesn't hear.
        setsockopt(&socket, sockopt::Ipv4RecvErr, &true).map_err(errno)?;
        connect(&socket, &to)?;
        let data = epoll::EventData::new_u64(number.into());
        epoll::add(&self.answered, &socket, data, epoll::EventFlags::IN)?;
        self.sessions.insert(number, socket);
        Ok(())
    }
}

/// Where an IPv6 packet is to.
fn destination(packet: &[u8]) -> Option<Ipv6Addr> {
    let to = packet.get(24..40).and_then(<[u8]>::first_chunk::<16>);
    to.map(|to| Ipv6Addr::from(*to))
}

fn socket(
    family: AddressFamily,
    kind: SocketType,
    protocol: rustix::net::Protocol,
) -> rustix::io::Result<OwnedFd> {
    let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
    socket_with(family, kind, flags, Some(protocol))
}

/// Whether a packet socket may be opened, as it may not under a systemd
/// unit that doesn't have it among those it allows.
pub(super) fn allowed() -> rustix::io::Result<()> {
    let flags = SocketFlags::CLOEXEC;
    // With no protocol, it hears nothing.
    socket_with(AddressFamily::PACKET, SocketType::DGRAM, flags, None).map(|_| ())
}

/// The kernel's filter (Linux's `filter.h`), which each packet the machine
/// hears by IPv6 is run through: all of one to this machine's hardware
/// address, by the interface `index`, for an address in `range`, and
/// nothing of any other.
fn filter(index: u32, range: Prefix) -> [SockFilter; 10] {
    /// Loads a word, compares it, and ends with how much is let by.
    const LOAD: u16 = 0x20;
    const IS: u16 = 0x15;
    const ENDS: u16 = 0x06;
    /// Where the kernel says what it knows of a packet, past its bytes.
    const KNOWN: u32 = 0xFFFF_F000;
    const KIND: u32 = KNOWN + 4;
    const INTERFACE: u32 = KNOWN + 8;
    /// Where the address it is to begins.
    const TO: u32 = 24;
    let [a, b, c, d, e, f, g, h] = range.octets();
    let halves = [[a, b, c, d], [e, f, g, h]].map(u32::from_be_bytes);
    let load = |from| SockFilter::new(LOAD, 0, 0, from);
    // To the last, which lets nothing by, past `left` more.
    let is = |value, left| SockFilter::new(IS, 0, left, value);
    [
        load(KIND),
        is(TO_THIS_MACHINE.into(), 7),
        load(INTERFACE),
        is(index, 5),
        load(TO),
        is(halves[0], 3),
        load(TO + 4),
        is(halves[1], 1),
        SockFilter::new(ENDS, 0, 0, u32::MAX),
        SockFilter::new(ENDS, 0, 0, 0),
    ]
}
