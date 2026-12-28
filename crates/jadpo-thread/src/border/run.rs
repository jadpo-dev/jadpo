//! The border router at work on the home's network (chunk MT17), on a
//! thread of its own: a raw socket for the messages routers and hosts send
//! each other, given to an [`Announcer`] and sent as it says, and the
//! addresses this machine has by them; beside it mDNS's [`Port`], while
//! there are devices to be found there (chunk MT18); and the [`Relay`] that
//! passes on what is between the two networks (chunk MT19).
//!
//! What a neighbour can send is bounded before it is read as anything: one
//! message at a time into one buffer, [`BURST`] of them and then a pause,
//! while the kernel loses what doesn't fit. The kernel answers for the
//! machine's own addresses itself (neighbour discovery), so nothing here
//! does.

use std::io::IoSliceMut;
use std::net::{IpAddr, Ipv6Addr, SocketAddrV6};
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
use super::gate::Around;
use super::links::{Link, Links, Nowhere, up, ways};
use super::nat64::Mapped;
use super::nd::{self, Prefix};
use super::port::{self, Port};
use super::relay::Relay;
use super::{
    Beyond, Doing, Interface, Known, Now, Passage, Published, Side, Told, Unpublished, Unreached,
    Waiting, Whose, netlink,
};
use crate::srp::Registered;

/// How often the machine's networks are looked at.
const LOOKING: Duration = Duration::from_secs(2);

/// How long the home's network may be away before another takes its place,
/// and before the log is told there is none.
const AWAY: Duration = Duration::from_secs(10);

/// The least time between two things the log is told.
const TELLING: Duration = Duration::from_secs(10);

/// The most messages read at once, and the pause after so many.
pub(super) const BURST: usize = 32;
const PAUSE: Duration = Duration::from_millis(50);

/// How long after mDNS's port couldn't be had it is asked for again.
const ASKING: Duration = Duration::from_secs(10);

/// How long another border router's range may go with no router said to lead
/// there before that is said: they are asked meanwhile, three times.
const UNROUTED: Duration = Duration::from_secs(30);

/// The least time the thread rests, whatever is due.
const RESTS: Duration = Duration::from_millis(1);

/// How often what was announced is taken back as Jadpo stops, since a
/// wireless network may lose one, and how far apart.
const GOODBYES: u32 = 3;
const BETWEEN_GOODBYES: Duration = Duration::from_millis(100);

/// The border router, and all it holds.
pub(super) struct Work {
    interface: Interface,
    netlink: OwnedFd,
    /// Hears of each change of the machine's addresses.
    watched: OwnedFd,
    links: Links,
    side: Side,
    now: Arc<Mutex<Now>>,
    /// The second half of the address its own interface has.
    host: u64,
    /// The address it has now, and why it hasn't the one it should.
    held: Option<Ipv6Addr>,
    unheld: Option<String>,
    on: Option<On>,
    relay: Relay,
    /// The machine's addresses, each with its network's length and whether
    /// it is on the network it announces on, or why they can't be read:
    /// then nothing passes, since any address may be one of them.
    addresses: rustix::io::Result<Vec<(IpAddr, u8, bool)>>,
    /// Whether they may have changed since.
    moved: bool,
    /// Why nothing can be passed on.
    unpassed: Option<String>,
    /// Since when no host with IPv6 is reached, and why.
    unreached: Option<(Instant, Unreached)>,
    /// Why, as the log was last told.
    told_unreached: Option<Unreached>,
    /// When the machine's networks were last looked at.
    looked: Option<Instant>,
    /// Since when there is none to announce on, or nothing can be sent on
    /// the one there is, and why.
    nowhere: Option<(Instant, Waiting)>,
    /// What the log was last told, and when.
    told: Option<(Instant, Doing)>,
    /// Since when mDNS's port can't be had, and why.
    refused: Option<(Instant, Unpublished)>,
    /// Since when another border router's range has had no router here that
    /// leads there.
    unrouted: Option<Instant>,
    /// Why, as the log was last told.
    told_refused: Option<Unpublished>,
    /// No devices, for those there are to be taken back.
    nobody: Arc<Vec<Registered>>,
}

/// The network it announces on.
struct On {
    link: Link,
    socket: Async<OwnedFd>,
    announcer: Announcer,
    /// This machine's addresses in the ranges announced.
    addresses: Vec<Ipv6Addr>,
    port: Option<Port>,
}

/// Runs it until `stopped` closes, then takes back what it announced.
pub(super) fn run(mut work: Work, stopped: &async_channel::Receiver<()>, say: &impl Fn(Told)) {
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
        now: Arc<Mutex<Now>>,
    ) -> std::io::Result<Work> {
        Ok(Work {
            interface,
            netlink: netlink::socket()?,
            watched: netlink::watch()?,
            links,
            side,
            now,
            // Another border router of the network has an address in the
            // same range, and its devices have theirs.
            host: random()?,
            held: None,
            unheld: None,
            on: None,
            relay: Relay::new(Mapped::of(random()?)),
            addresses: Ok(Vec::new()),
            moved: false,
            unpassed: None,
            unreached: None,
            told_unreached: None,
            looked: None,
            nowhere: None,
            told: None,
            refused: None,
            unrouted: None,
            told_refused: None,
            nobody: Arc::default(),
        })
    }

    async fn run(&mut self, say: &impl Fn(Told)) {
        loop {
            let now = Instant::now();
            let known = self.side.known();
            self.hold(known);
            let devices = self.side.registered();
            let on_a_network = match known {
                Known::Ours(_) => true,
                Known::Anothers(_) => !devices.is_empty(),
                Known::Lost => false,
            };
            if on_a_network && self.looked.is_none_or(|looked| now >= looked + LOOKING) {
                self.looked = Some(now);
                self.look(now);
            }
            // Nothing passes between a change and this. On no network there
            // is nothing to pass, and they are read as it finds one.
            self.moved |= netlink::changed(&self.watched);
            if std::mem::take(&mut self.moved)
                && let Some(index) = self.on.as_ref().map(|on| on.link.index)
            {
                self.read(index);
            }
            let more = self.pass(known, &devices, now);
            self.announce(known, now);
            self.publish(known, &devices, now);
            self.tell(known, now, say);
            let port = self.on.as_ref().and_then(|on| on.port.as_ref());
            let next = self.on.as_ref().and_then(|on| on.announcer.next());
            let next = next.into_iter().chain(port.and_then(Port::next));
            let next = next.chain(self.relay.next()).min();
            let next = if more { Some(now) } else { next };
            let wakes = next.map_or(now + LOOKING, |next| next.min(now + LOOKING));
            let wakes = wakes.max(now + RESTS);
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
                let asked = pin!(async {
                    match port {
                        Some(port) => port.readable().await,
                        None => future::pending().await,
                    }
                    true
                });
                let passing = pin!(async {
                    self.relay.readable().await;
                    true
                });
                let heard = future::or(readable, future::or(asked, passing));
                future::or(changed, future::or(heard, timed)).await
            };
            if heard && self.hear() {
                Timer::after(PAUSE).await;
            }
        }
    }

    /// Has Jadpo's own interface hold one address of the Thread network's
    /// while it is announced, and the machine's route to the rest: what is
    /// sent there by a host, which Jadpo passes on, the kernel drops at it,
    /// where with no route it would tell the host there is no way.
    fn hold(&mut self, known: Known) {
        let is_announced = |on: &On| on.announcer.standing() != Standing::Idle;
        let wanted = match known {
            Known::Ours(network) => Some(network.route.address(self.host)),
            // It may be back in a moment, and hosts write to it still.
            Known::Lost if self.on.as_ref().is_some_and(is_announced) => self.held,
            Known::Anothers(_) | Known::Lost => None,
        };
        if wanted == self.held {
            return;
        }
        let index = self.interface.index;
        self.unheld = None;
        if let Some(held) = self.held.take() {
            let _ = netlink::unroute(&self.netlink, index, Prefix::of(held));
            let _ = netlink::remove(&self.netlink, index, (held, 128));
        }
        if let Some(wanted) = wanted {
            const ALWAYS: u32 = u32::MAX;
            let held = netlink::keep(&self.netlink, index, (wanted, 128), (ALWAYS, ALWAYS))
                .and_then(|()| netlink::route(&self.netlink, index, Prefix::of(wanted)));
            match held {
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
                    self.read(link.index);
                    self.found();
                    self.keep_port();
                    return;
                }
                // One that is away may be back in a moment.
                let away = on.is_some_and(|on| on.index != link.index);
                let since = self.nowhere.as_ref().map(|(since, _)| *since);
                if away && since.is_none_or(|since| now < since + AWAY) {
                    self.nowhere.get_or_insert((now, Waiting::Down));
                    self.lose_port();
                    return;
                }
                match On::new(link) {
                    Ok(mut on) => {
                        self.read(on.link.index);
                        // By another address, it is the same network.
                        on.port = self.on.as_mut().and_then(|last| {
                            last.port.take_if(|_| last.link.index == on.link.index)
                        });
                        self.close();
                        self.on = Some(on);
                        self.found();
                        return;
                    }
                    Err(error) => Waiting::Failed(error.to_string()),
                }
            }
        };
        self.lose_port();
        let since = self.nowhere.take().map_or(now, |(since, _)| since);
        self.nowhere = Some((since, nowhere));
        if now >= since + AWAY {
            self.close();
        }
    }

    /// Reads the machine's addresses, those on the interface `index` as the
    /// home's. A change from here on has them read again. When they can't be
    /// they are at the next look, and nothing passes until they are.
    fn read(&mut self, index: u32) {
        let _ = netlink::changed(&self.watched);
        self.addresses = port::addresses(index);
        self.moved = false;
        self.relay.moved();
    }

    /// Asks for mDNS's port afresh where the machine has another version of
    /// IP on the network now, or has one no more.
    fn keep_port(&mut self) {
        if let Some(on) = &mut self.on
            && let Some(port) = &mut on.port
            && !port.is_on(&on.link)
        {
            let devices = port.goodbyes();
            port.part(&devices);
            on.port = None;
        }
    }

    /// The network is away: once it is back, names are asked for again
    /// there, since they may be others' by then (RFC 6762, section 8).
    fn lose_port(&mut self) {
        if let Some(on) = &mut self.on {
            on.port = None;
        }
    }

    /// Leaves the network it was on, with the addresses it had there.
    fn close(&mut self) {
        if let Some(mut on) = self.on.take() {
            if let Some(port) = &mut on.port {
                let devices = port.goodbyes();
                port.part(&devices);
            }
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

    /// Passes on what came from either network while the Thread network has
    /// its range by Jadpo and the home's is there, and nothing otherwise:
    /// whether there may be more.
    fn pass(&mut self, known: Known, devices: &Arc<Vec<Registered>>, now: Instant) -> bool {
        let there = match (known, &self.on, self.held) {
            (Known::Ours(network), Some(on), Some(held)) => Some((network.route, on, held)),
            _ => None,
        };
        let unread = self.addresses.as_ref().err().filter(|_| there.is_some());
        let unread = unread.map(|error| format!("its addresses couldn't be read ({error})"));
        let wanted = there.zip(self.addresses.as_ref().ok());
        let wanted =
            wanted.map(|((range, on, held), all)| (&on.link, Around::of(range, held, all)));
        let name = wanted.as_ref().map(|(link, _)| link.name.clone());
        let has_v4 = wanted
            .as_ref()
            .is_some_and(|(_, around)| !around.v4.is_empty());
        let kept = self.relay.keep(wanted, now);
        self.unpassed = kept.err().map(|error| error.to_string()).or(unread);
        let (ranges, is_crowded) = self.relay.ranges();
        let why = match name {
            Some(name) if ranges.is_empty() => Some(Unreached::Addressless(name)),
            Some(name) if is_crowded => Some(Unreached::Crowded(name)),
            _ => None,
        };
        let since = |why: &Unreached| {
            let last = self.unreached.as_ref().filter(|(_, last)| last == why);
            last.map_or(now, |(since, _)| *since)
        };
        self.unreached = why.map(|why| (since(&why), why));
        self.side.reaches(match self.relay.is_passing() {
            true => Beyond {
                ranges: ranges.to_vec(),
                nat64: has_v4.then(|| self.relay.mapped()),
            },
            false => Beyond::default(),
        });
        self.relay.devices(devices);
        let (watched, moved) = (&self.watched, &mut self.moved);
        self.relay.pass(&self.side, now, || {
            *moved |= netlink::changed(watched);
            *moved
        })
    }

    /// Tells the announcer of the Thread network, and sends what it says: no
    /// host is told of a way that leads nowhere.
    fn announce(&mut self, known: Known, now: Instant) {
        let Some(on) = &mut self.on else {
            return;
        };
        match known {
            Known::Ours(_) if !self.relay.is_passing() => on.announcer.network(None, now),
            Known::Ours(network) => on.announcer.network(Some(network), now),
            Known::Anothers(_) => on.announcer.network(None, now),
            Known::Lost => on.announcer.lost(now),
        }
        match known {
            Known::Ours(_) => on.announcer.anothers(None, now),
            Known::Anothers(range) => on.announcer.anothers(Some(range), now),
            Known::Lost => {}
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

    /// Has the network's `devices` found, and sends what that takes: mDNS's
    /// port is Jadpo's too while there are any. Those in another border
    /// router's range are only where a router here leads there, since that
    /// range is what any device of the Thread network's says it is.
    fn publish(&mut self, known: Known, devices: &Arc<Vec<Registered>>, now: Instant) {
        let Some(on) = &mut self.on else {
            self.unrouted = None;
            return;
        };
        let leads = |range| {
            let addresses = self.addresses.as_ref();
            addresses.is_ok_and(|all| on.announcer.leads_to(range, all, now))
        };
        let devices = match known {
            Known::Anothers(range) if !leads(range) => {
                let since = self.unrouted.unwrap_or(now);
                self.unrouted = (!devices.is_empty()).then_some(since);
                &self.nobody
            }
            _ => {
                self.unrouted = None;
                devices
            }
        };
        if on.port.is_none() {
            let waits = |(since, _): &(Instant, Unpublished)| now < *since + ASKING;
            if known == Known::Lost || devices.is_empty() {
                self.refused = None;
                return;
            }
            if self.refused.as_ref().is_some_and(waits) {
                return;
            }
            match Port::open(&on.link, now) {
                Ok(port) => on.port = Some(port),
                Err(why) => {
                    self.refused = Some((now, why));
                    return;
                }
            }
        }
        if let Some(port) = &mut on.port {
            port.tell(known, self.held, devices, now);
            match port.send(now) {
                Err(why) => {
                    on.port = None;
                    self.refused = Some((now, why));
                }
                Ok(()) => {
                    self.refused = None;
                    if port.is_idle() {
                        on.port = None;
                    }
                }
            }
        }
    }

    /// Reads what neighbours said: whether there may be more than is read
    /// at once.
    fn hear(&mut self) -> bool {
        let Some(on) = &mut self.on else {
            return false;
        };
        let now = Instant::now();
        let more = on.port.as_mut().is_some_and(|port| port.hear(now));
        let more = self.relay.hear(now) || more;
        for _ in 0..BURST {
            if !on.read(now) {
                return more;
            }
        }
        true
    }

    /// Says what it does now, to whoever asks, and to the log when that
    /// changed.
    fn tell(&mut self, known: Known, now: Instant, say: &impl Fn(Told)) {
        let ours = matches!(known, Known::Ours(_));
        let waits = self
            .nowhere
            .as_ref()
            .filter(|(since, _)| now >= *since + AWAY);
        let waits = match (self.unheld.as_ref().or(self.unpassed.as_ref()), waits) {
            (Some(why), _) => Some(Waiting::Failed(why.clone())),
            (None, waits) => waits.map(|(_, why)| why.clone()),
        };
        let doing = match (waits.filter(|_| ours), &self.on) {
            (Some(why), _) => Doing::Waiting(why),
            _ if matches!(known, Known::Anothers(_)) => Doing::Anothers,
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
        let port = self.on.as_ref().and_then(|on| on.port.as_ref());
        let refused = self.refused.as_ref().map(|(_, why)| why.clone());
        let unrouted = self.unrouted.filter(|since| now >= *since + UNROUTED);
        let refused = refused.or(unrouted.map(|_| Unpublished::Unrouted));
        // An address comes a moment after the range it is in.
        let unreached = self.unreached.as_ref();
        let unreached = unreached.filter(|(since, _)| now >= *since + AWAY);
        let unreached = unreached.map(|(_, why)| why.clone());
        let nat64 = self.side.nat64();
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = Now {
            doing: doing.clone(),
            published: Published {
                count: port.map(Port::count).unwrap_or_default(),
                refused: refused.clone(),
            },
            passage: Passage {
                is_passing: self.relay.is_passing(),
                passed: self.relay.passed(),
                nat64: (self.relay.is_passing() && nat64 == Whose::Ours)
                    .then(|| self.relay.mapped()),
                nat64_elsewhere: nat64 == Whose::Anothers,
                refused: unreached.clone(),
            },
        };
        if let Some(why) = unreached.filter(|why| self.told_unreached.as_ref() != Some(why)) {
            say(Told::Unreached(why.clone()));
            self.told_unreached = Some(why);
        }
        // Once for each reason, which is asked about again only so often.
        if let Some(why) = refused.filter(|why| self.told_refused.as_ref() != Some(why)) {
            say(Told::Unpublished(why.clone()));
            self.told_refused = Some(why);
        }
        let (last, before) = match &self.told {
            Some((last, before)) => (Some(*last), before),
            None => (None, &Doing::Idle),
        };
        if doing != *before
            && !matches!(doing, Doing::Looking { .. })
            && last.is_none_or(|last| now >= last + TELLING)
        {
            say(Told::Doing(doing.clone()));
            self.told = Some((now, doing));
        }
    }

    /// Passes on nothing more, and takes back what it announced.
    async fn leave(&mut self) {
        let _ = self.relay.keep(None, Instant::now());
        self.side.reaches(Beyond::default());
        if let Some(on) = &mut self.on {
            let goodbye = on.announcer.stop(Instant::now());
            let devices = on.port.as_mut().map(Port::goodbyes).unwrap_or_default();
            for turn in 0..GOODBYES {
                if goodbye.is_none() && devices.is_empty() {
                    break;
                }
                if turn > 0 {
                    Timer::after(BETWEEN_GOODBYES).await;
                }
                if let Some(goodbye) = &goodbye {
                    let _ = on.put(nd::HOSTS, goodbye);
                }
                if let Some(port) = &on.port {
                    port.part(&devices);
                }
            }
        }
        self.close();
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = Now::default();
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
            port: None,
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

pub(super) fn errno(error: nix::errno::Errno) -> rustix::io::Errno {
    rustix::io::Errno::from_raw_os_error(error as i32)
}

pub(super) fn random() -> std::io::Result<u64> {
    let mut random = [0; 8];
    getrandom::fill(&mut random).map_err(|_| std::io::Error::other("no random numbers"))?;
    Ok(u64::from_ne_bytes(random))
}
