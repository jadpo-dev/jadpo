//! What a border router passes on between the home's network and its Thread
//! network (chunk MT19), and what it refuses.
//!
//! A [`Gate`] has no socket and no clock of its own: it is told what came
//! from [the home](Gate::from_home) and [the Thread network](
//! Gate::from_thread), where the machine is ([`Around`]) and which devices
//! there are, and [`Gate::poll`] gives what is to be sent. It is closed
//! unless something here opens it:
//!
//! - **In**, from a host on the home's network, by an address there, to a
//!   device's by the Thread network's own range: datagrams to a Matter
//!   port, and what answers one of the device's own; pings; and errors
//!   about what the device sent.
//! - **Out**, from an address in that range to a host on the home's
//!   network: datagrams, but to no service of the network's own
//!   ([`is_service`]), pings, and errors. One with no IPv6 is reached
//!   through [`super::nat64`].
//! - **Never** to this machine, by any address of it, nor to another
//!   network it is on, nor to the internet, either way; nor to a group.
//! - **At most** what the radio can carry, and a half of it for one
//!   address, so one busy host leaves room for the rest; and an eighth for
//!   all that may be to nobody, such as pings. An address is only what a
//!   packet says, so this holds a busy machine and not a hostile one.
//!
//! One refused is told so where that helps whoever sent it, in few and
//! short messages, and never one that isn't on the network it came by. All
//! that is remembered is bounded, by address and in all.

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use super::nat64::{self, Far, InSession, Mapped, Outward, Translator};
use super::nd::Prefix;
use super::packet::{self, Body, Header, PACKET_MAX, Undelivered, Which};
use crate::srp::Registered;

/// Matter's port, which its devices have unless they registered another.
pub const MATTER: u16 = 5540;

/// Whether `port` is one where a network's own services are asked, which no
/// Matter device needs of a host. Some would open the home to the internet:
/// a router opens a port of the internet's to whoever asks it so (SSDP's
/// 1900, and 5350 and 5351, NAT-PMP's and PCP's), which for a host with no
/// IPv6 is this machine, and its name service (53) carries what it is asked
/// to anybody. The rest are the system's own ports, among them those that
/// give addresses and the time, and mDNS's.
pub fn is_service(port: u16) -> bool {
    port < 1024 || matches!(port, 1900 | 5350 | 5351 | 5353)
}

/// Whether a device has `port` opened to the home by registering it: not
/// the system's own, nor those Thread's devices manage each other by, with
/// CoAP and no proof of who asks but that they are on the network.
pub fn opens(port: u16) -> bool {
    port >= 1024 && !matches!(port, 5683 | 5684 | 61631)
}

/// The most of a packet looked at, longer than any passed on.
pub const LOOKED_AT: usize = PACKET_MAX + 1;

/// The bytes a second passed on to the Thread network, about what its radio
/// carries, and what one address on the home's may send of them. Twice as
/// many pass at once, as when a controller speaks to every device it has.
pub const INWARD: u32 = 12_800;
pub const INWARD_EACH: u32 = INWARD / 2;

/// What may be to nobody of that: pings, errors, and what is sent to an
/// address no device registered, all of which any host can make up.
pub const STRAYS: u32 = INWARD / 8;

/// The same from it, which its radio keeps under by itself.
pub const OUTWARD: u32 = 64_000;
pub const OUTWARD_EACH: u32 = OUTWARD / 2;

/// The least a packet counts as: a small one takes its time in the air too.
pub const LEAST: usize = 256;

/// The most hosts, and devices, whose own part is counted at once.
pub const COUNTED: usize = 256;

/// The errors a second to the home's network, and as many to devices. Twice
/// as many are sent at once.
pub const ERRORS: u32 = 10;

/// The sessions with hosts that have no IPv6 begun a second, and one
/// device's of them. Twice as many begin at once.
pub const BEGUN: u32 = 8;
pub const BEGUN_EACH: u32 = BEGUN / 2;

/// The exchanges a device began that are remembered, in all and one's, so
/// they are answered, and how long after the last packet of its own (RFC
/// 6092, REC-14).
pub const EXCHANGES: usize = 256;
pub const EXCHANGES_EACH: usize = 32;
pub const ANSWERED: Duration = Duration::from_secs(120);

/// The most ranges of the home's network that are passed between: it has one
/// or two, and each takes room in what the Thread network is told. Those in
/// use stay while the machine has them, whatever others anybody announces.
pub const RANGES: usize = 3;

/// Where the machine is, as it was last looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Around {
    /// The Thread network's own range.
    pub range: Prefix,
    /// The address this machine has in it.
    pub held: Ipv6Addr,
    /// The ranges its home's network has, by the addresses it has there.
    pub v6: Vec<Prefix>,
    /// Its IPv4 addresses there, each with its network's length.
    pub v4: Vec<(Ipv4Addr, u8)>,
    /// Every address it has, on whatever network.
    pub own: Vec<IpAddr>,
}

impl Around {
    /// By `addresses`, all the machine has, each with its network's length
    /// and whether it is on the home's.
    pub fn of(range: Prefix, held: Ipv6Addr, addresses: &[(IpAddr, u8, bool)]) -> Around {
        let (mut v6, mut v4) = (Vec::new(), Vec::new());
        for (address, length, _) in addresses.iter().filter(|(.., on)| *on) {
            match address {
                IpAddr::V6(address) => {
                    let near = Prefix::of(*address);
                    let new = near != range && !v6.contains(&near);
                    if *length == Prefix::LENGTH && near.is_for_hosts() && new {
                        v6.push(near);
                    }
                }
                IpAddr::V4(address) => v4.push((*address, *length)),
            }
        }
        Around {
            range,
            held,
            v6,
            v4,
            own: addresses.iter().map(|(address, ..)| *address).collect(),
        }
    }

    /// Leaves out all but [`RANGES`] of the home's ranges: those `used`
    /// stay, then come those the machine has had longest, which the system
    /// lists last. Whether there were more.
    fn keep(&mut self, used: &[Prefix]) -> bool {
        let before = used.iter().filter(|range| self.v6.contains(range));
        let mut kept: Vec<Prefix> = before.copied().collect();
        for range in self.v6.iter().rev() {
            if kept.len() < RANGES && !kept.contains(range) {
                kept.push(*range);
            }
        }
        let more = self.v6.len() > kept.len();
        self.v6 = kept;
        more
    }

    /// Whom devices are told an error by: this machine, by an address
    /// OpenThread takes a packet from, as it doesn't by one in the Thread
    /// network's range.
    fn teller(&self, mapped: Mapped) -> Ipv6Addr {
        let near = |address: &IpAddr| match address {
            IpAddr::V6(address) if self.v6.contains(&Prefix::of(*address)) => Some(*address),
            _ => None,
        };
        let v4 = self.v4.first().map(|(address, _)| mapped.address(*address));
        let v6 = self.own.iter().find_map(near);
        v6.or(v4).unwrap_or(self.held)
    }

    /// Whether `address` is another machine's on the home's network.
    fn is_neighbour(&self, address: Ipv6Addr) -> bool {
        let range = Prefix::of(address);
        self.v6.contains(&range)
            && range != self.range
            && address != range.address(0)
            && !self.is_own(IpAddr::V6(address))
    }

    /// The same of an IPv4 one.
    fn is_neighbour_v4(&self, address: Ipv4Addr) -> bool {
        let is_one = !address.is_loopback()
            && !address.is_link_local()
            && !address.is_multicast()
            && !address.is_broadcast()
            && address.octets()[0] != 0;
        let near = |(own, length): &(Ipv4Addr, u8)| {
            // One host's network, or two's, has none to leave out.
            let hosts = 32_u32
                .checked_sub(u32::from(*length))
                .filter(|bits| *bits < 32);
            let Some(hosts) = hosts else { return false };
            let mask = u32::MAX.checked_shl(hosts).unwrap_or_default();
            let (own, address) = (own.to_bits(), address.to_bits());
            let ends = hosts > 1 && (address & !mask == 0 || address & !mask == !mask);
            own & mask == address & mask && !ends
        };
        is_one && self.v4.iter().any(near) && !self.is_own(IpAddr::V4(address))
    }

    fn is_own(&self, address: IpAddr) -> bool {
        self.own.contains(&address) || address == IpAddr::V6(self.held)
    }

    /// Whether `address` is one a device can have in the Thread network's
    /// range: the first is every router's there (RFC 4291, 2.6.1).
    fn is_device(&self, address: Ipv6Addr) -> bool {
        Prefix::of(address) == self.range
            && address != self.range.address(0)
            && address != self.held
    }
}

/// What is to be sent, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Passing {
    /// An IPv6 packet, on the home's network.
    Home(Vec<u8>),
    /// An IPv6 packet, on the Thread network.
    Thread(Vec<u8>),
    /// A session begins, with who it is with.
    Begins(u32, Far),
    /// What is to be sent in one: a datagram's bytes, or a whole ping.
    Says(u32, Vec<u8>),
    Ends(u32),
}

/// How much was passed on, and why the rest wasn't.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Passed {
    /// The packets to the Thread network, and from it.
    pub inward: u64,
    pub outward: u64,
    pub refused: Refused,
    /// The sessions with hosts that have no IPv6 there are now.
    pub sessions: usize,
}

/// The packets refused, by why.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Refused {
    /// One end of it isn't on the network it should be.
    pub elsewhere: u64,
    /// It isn't what Matter takes: another kind, or another port.
    pub not_matter: u64,
    /// It is to this machine.
    pub here: u64,
    /// There were too many.
    pub too_many: u64,
    /// It couldn't be read, its sum was wrong, or it was too large.
    pub broken: u64,
}

/// How many seconds' worth of anything passes at once.
const AT_ONCE: Duration = Duration::from_secs(2);

/// So much a second, and [`AT_ONCE`] of it at once.
#[derive(Clone, Copy, Debug)]
struct Allowance {
    a_second: u32,
    /// When all of it is there to be used again.
    whole: Option<Instant>,
}

impl Allowance {
    fn new(a_second: u32) -> Allowance {
        Allowance {
            a_second,
            whole: None,
        }
    }

    /// When all of it would be there again if `cost` were used of it now:
    /// none if there isn't so much.
    fn after(&self, cost: u32, now: Instant) -> Option<Instant> {
        let from = self.whole.map_or(now, |whole| whole.max(now));
        let one = Duration::from_secs(1) / self.a_second.max(1);
        let whole = from + one * cost;
        (whole <= now + AT_ONCE).then_some(whole)
    }

    fn uses(&mut self, cost: u32, now: Instant) -> bool {
        let after = self.after(cost, now);
        self.whole = after.or(self.whole);
        after.is_some()
    }
}

/// What passes one way: so much in all, and so much of one sender's.
#[derive(Debug)]
struct Way {
    all: Allowance,
    each: u32,
    senders: HashMap<Ipv6Addr, Allowance>,
}

impl Way {
    fn new(all: u32, each: u32) -> Way {
        Way {
            all: Allowance::new(all),
            each,
            senders: HashMap::new(),
        }
    }

    fn uses(&mut self, sender: Ipv6Addr, cost: u32, now: Instant) -> bool {
        if self.senders.len() >= COUNTED && !self.senders.contains_key(&sender) {
            // One with all of its part there again is as a new one.
            self.senders
                .retain(|_, one| one.whole.is_some_and(|whole| whole > now));
            if self.senders.len() >= COUNTED {
                return false;
            }
        }
        let its = self.senders.entry(sender);
        let its = its.or_insert_with(|| Allowance::new(self.each));
        // What one side has no room for isn't taken from the other.
        its.after(cost, now).is_some() && self.all.uses(cost, now) && its.uses(cost, now)
    }
}

/// What a packet uses of what may pass.
fn cost(packet: &[u8]) -> u32 {
    u32::try_from(packet.len().max(LEAST)).unwrap_or(u32::MAX)
}

/// An exchange a device began with a host on the home's network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Exchange {
    device: Ipv6Addr,
    host: Ipv6Addr,
    /// As the device's packets have it.
    which: Which,
}

/// How a host's packet is let in: as one to a device there is, or as one
/// that may be to nobody.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Enters {
    Known,
    Stray,
}

/// What passes between the two networks.
#[derive(Debug)]
pub struct Gate {
    around: Option<Around>,
    /// The home's ranges last passed between, and whether it has more.
    used: Vec<Prefix>,
    is_crowded: bool,
    /// Where devices registered, and the ports they did as a Matter
    /// service's, each at its device.
    registered: HashSet<Ipv6Addr>,
    ports: HashSet<(Ipv6Addr, u16)>,
    exchanges: HashMap<Exchange, Instant>,
    translator: Translator,
    begun: Way,
    inward: Way,
    strays: Allowance,
    outward: Way,
    /// The errors told the home's network, and devices.
    told: (Allowance, Allowance),
    sending: VecDeque<Passing>,
    passed: Passed,
}

impl Gate {
    /// A closed one, that hosts with no IPv6 are at `mapped` through.
    pub fn new(mapped: Mapped) -> Gate {
        Gate {
            around: None,
            used: Vec::new(),
            is_crowded: false,
            registered: HashSet::new(),
            ports: HashSet::new(),
            exchanges: HashMap::new(),
            translator: Translator::new(mapped),
            begun: Way::new(BEGUN, BEGUN_EACH),
            inward: Way::new(INWARD, INWARD_EACH),
            strays: Allowance::new(STRAYS),
            outward: Way::new(OUTWARD, OUTWARD_EACH),
            told: (Allowance::new(ERRORS), Allowance::new(ERRORS)),
            sending: VecDeque::new(),
            passed: Passed::default(),
        }
    }

    /// The machine is here now, or nowhere: then nothing passes.
    pub fn is_at(&mut self, mut around: Option<Around>, now: Instant) {
        if let Some(around) = &mut around {
            self.is_crowded = around.keep(&self.used);
            self.used.clone_from(&around.v6);
        }
        if around == self.around {
            return;
        }
        self.around = around;
        if self.around.is_none() {
            self.exchanges.clear();
        }
        self.expire(now);
    }

    /// The home's ranges passed between now, and whether it has more.
    pub fn ranges(&self) -> (&[Prefix], bool) {
        let ranges = self.around.as_ref().map(|around| &around.v6[..]);
        (ranges.unwrap_or_default(), self.is_crowded)
    }

    /// The Matter services devices have registered with Jadpo: none, where
    /// they do with another border router.
    pub fn devices(&mut self, registered: &[Registered]) {
        let ports = registered.iter().flat_map(|one| {
            let addresses = one.addresses.iter();
            addresses.map(move |address| (*address, one.port))
        });
        self.registered = ports.clone().map(|(address, _)| address).collect();
        self.ports = ports.filter(|(_, port)| opens(*port)).collect();
    }

    pub fn passed(&self) -> Passed {
        Passed {
            sessions: self.translator.count(),
            ..self.passed
        }
    }

    /// Where hosts with no IPv6 are.
    pub fn mapped(&self) -> Mapped {
        self.translator.mapped()
    }

    /// What is to be sent next.
    pub fn poll(&mut self) -> Option<Passing> {
        self.sending.pop_front()
    }

    /// When something is over by itself.
    pub fn next(&self) -> Option<Instant> {
        self.translator.next()
    }

    /// Ends what is over by `now`.
    pub fn expire(&mut self, now: Instant) {
        let around = self.around.as_ref();
        let may = |host| around.is_some_and(|around| around.is_neighbour_v4(host));
        let ended = self.translator.expire(now, may);
        self.sending.extend(ended.into_iter().map(Passing::Ends));
    }

    /// A packet came from the home's network: how it starts, and how long
    /// it was.
    pub fn from_home(&mut self, packet: &[u8], length: usize, now: Instant) {
        let Some(around) = &self.around else {
            return;
        };
        let Some(header) = packet::header(packet) else {
            return refuse(&mut self.passed.refused.broken);
        };
        if !around.is_device(header.to) {
            // This machine's own, which the kernel answers.
            return;
        }
        if !around.is_neighbour(header.from) {
            return refuse(&mut self.passed.refused.elsewhere);
        }
        let held = around.held;
        let tell = |gate: &mut Gate, why| {
            if gate.told.0.uses(1, now)
                && let Some(error) = packet::error(held, header.from, why, packet)
            {
                gate.sending.push_back(Passing::Home(error));
            }
        };
        if header.next != packet::UDP && header.next != packet::ICMP {
            refuse(&mut self.passed.refused.not_matter);
            return tell(self, Undelivered::Prohibited);
        }
        if header.size > length {
            return refuse(&mut self.passed.refused.broken);
        }
        let is_error =
            header.next == packet::ICMP && packet.get(40).is_none_or(|kind| *kind < packet::ECHO);
        if header.size > PACKET_MAX {
            refuse(&mut self.passed.refused.broken);
            if !is_error {
                tell(self, Undelivered::TooBig);
            }
            return;
        }
        let Some(passing) = packet::passed_on(&header, packet) else {
            return refuse(&mut self.passed.refused.broken);
        };
        let Some((_, body)) = packet::body(&passing) else {
            return refuse(&mut self.passed.refused.broken);
        };
        let Some(enters) = self.may_enter(&header, &body, now) else {
            refuse(&mut self.passed.refused.not_matter);
            if matches!(body, Body::Datagram { .. }) {
                tell(self, Undelivered::Prohibited);
            }
            return;
        };
        if header.hop_limit <= 1 {
            refuse(&mut self.passed.refused.elsewhere);
            if !is_error {
                tell(self, Undelivered::TooFar);
            }
            return;
        }
        if enters == Enters::Stray && !self.strays.uses(cost(&passing), now) {
            return refuse(&mut self.passed.refused.too_many);
        }
        self.enters(header.from, passing, now);
    }

    /// Whether what a host sends a device is let in, and as what.
    fn may_enter(&self, header: &Header, body: &Body<'_>, now: Instant) -> Option<Enters> {
        let (device, host) = (header.to, header.from);
        let answers = |which| {
            let exchange = Exchange {
                device,
                host,
                which,
            };
            let last = self.exchanges.get(&exchange);
            last.is_some_and(|last| now < *last + ANSWERED)
        };
        let known = |is_known: bool| match is_known {
            true => Enters::Known,
            false => Enters::Stray,
        };
        match *body {
            Body::Datagram { from: 0, .. } => None,
            Body::Datagram { from, to, .. } if answers(Which::Datagram(to, from)) => {
                Some(Enters::Known)
            }
            // Where none registered with Jadpo, there is no telling.
            Body::Datagram { to, .. } => self
                .is_matters(device, to)
                .then(|| known(self.registered.is_empty() || self.registered.contains(&device))),
            Body::Message {
                kind: packet::ECHO, ..
            } => Some(Enters::Stray),
            Body::Message {
                kind: packet::ECHOED,
                rest,
            } => packet::echo(rest)
                .filter(|(number, ..)| answers(Which::Echo(*number)))
                .map(|_| Enters::Known),
            Body::Message {
                kind: 1..=4, rest, ..
            } => {
                let about = packet::quoted(rest)
                    .filter(|about| about.from == device && about.to == host)?;
                let is_matters = matches!(
                    about.which,
                    Which::Datagram(from, _) if self.is_matters(device, from)
                );
                let answers = answers(about.which);
                (answers || is_matters).then(|| known(answers))
            }
            Body::Message { .. } => None,
        }
    }

    /// Whether `port` of `device`'s is where it is spoken to over Matter.
    fn is_matters(&self, device: Ipv6Addr, port: u16) -> bool {
        port == MATTER || (port != 0 && self.ports.contains(&(device, port)))
    }

    /// Passes a packet to a device, if there is room for it on the radio.
    fn enters(&mut self, from: Ipv6Addr, packet: Vec<u8>, now: Instant) {
        if !self.inward.uses(from, cost(&packet), now) {
            return refuse(&mut self.passed.refused.too_many);
        }
        self.passed.inward += 1;
        self.sending.push_back(Passing::Thread(packet));
    }

    /// A packet came from the Thread network.
    pub fn from_thread(&mut self, packet: &[u8], now: Instant) {
        let Some(around) = &self.around else {
            return;
        };
        let Some(header) = packet::header(packet) else {
            return refuse(&mut self.passed.refused.broken);
        };
        // The network's own chatter, all of which its routers hear.
        if header.to.is_multicast() || Prefix::of(header.to) == around.range {
            return;
        }
        if !around.is_device(header.from) {
            return refuse(&mut self.passed.refused.elsewhere);
        }
        let here = around.teller(self.translator.mapped());
        let is_error =
            header.next == packet::ICMP && packet.get(40).is_none_or(|kind| *kind < packet::ECHO);
        let tell = |gate: &mut Gate, why| {
            if !is_error
                && gate.told.1.uses(1, now)
                && let Some(error) = packet::error(here, header.from, why, packet)
            {
                gate.sending.push_back(Passing::Thread(error));
            }
        };
        let host = self.translator.mapped().host(header.to);
        let to = host.map_or(IpAddr::V6(header.to), IpAddr::V4);
        if around.is_own(to) {
            refuse(&mut self.passed.refused.here);
            return tell(self, Undelivered::Prohibited);
        }
        let is_near = match to {
            IpAddr::V4(host) => around.is_neighbour_v4(host),
            IpAddr::V6(host) => around.is_neighbour(host),
        };
        if !is_near {
            refuse(&mut self.passed.refused.elsewhere);
            return tell(self, Undelivered::NoWay);
        }
        if header.next != packet::UDP && header.next != packet::ICMP {
            refuse(&mut self.passed.refused.not_matter);
            return tell(self, Undelivered::Prohibited);
        }
        let passing = (header.size <= PACKET_MAX)
            .then(|| packet::passed_on(&header, packet))
            .flatten();
        let Some(passing) = passing else {
            return refuse(&mut self.passed.refused.broken);
        };
        let Some((_, body)) = packet::body(&passing) else {
            return refuse(&mut self.passed.refused.broken);
        };
        if header.hop_limit <= 1 {
            refuse(&mut self.passed.refused.elsewhere);
            return tell(self, Undelivered::TooFar);
        }
        let which = match body {
            Body::Datagram { from, to, .. } if from != 0 && to != 0 => {
                Some(Which::Datagram(from, to))
            }
            Body::Message {
                kind: packet::ECHO,
                rest,
            } => packet::echo(rest).map(|(number, ..)| Which::Echo(number)),
            _ => None,
        };
        let may = match (which, body) {
            (Some(Which::Datagram(_, to)), _) => !is_service(to),
            (Some(Which::Echo(_)), _) => true,
            // To a host with no IPv6, a device only asks.
            (None, _) if host.is_some() => false,
            (
                None,
                Body::Message {
                    kind: packet::ECHOED,
                    ..
                },
            ) => true,
            (
                None,
                Body::Message {
                    kind: 1..=4, rest, ..
                },
            ) => packet::quoted(rest)
                .is_some_and(|about| about.from == header.to && about.to == header.from),
            _ => false,
        };
        if !may {
            refuse(&mut self.passed.refused.not_matter);
            return tell(self, Undelivered::Prohibited);
        }
        if !self.outward.uses(header.from, cost(&passing), now) {
            return refuse(&mut self.passed.refused.too_many);
        }
        if let (Some(host), Some(which)) = (host, which) {
            let outward = Outward {
                device: header.from,
                host,
                which,
                packet,
            };
            return self.leaves_v4(&outward, &body, now);
        }
        if let Some(which) = which {
            self.began(
                Exchange {
                    device: header.from,
                    host: header.to,
                    which,
                },
                now,
            );
        }
        self.passed.outward += 1;
        self.sending.push_back(Passing::Home(passing));
    }

    /// Passes a packet to a host with no IPv6, in a session.
    fn leaves_v4(&mut self, outward: &Outward<'_>, body: &Body<'_>, now: Instant) {
        if !self.translator.is_in_one(outward) && !self.begun.uses(outward.device, 1, now) {
            return refuse(&mut self.passed.refused.too_many);
        }
        let InSession {
            number,
            begins,
            ends,
        } = self.translator.enter(outward, now);
        self.sending.extend(ends.map(Passing::Ends));
        self.sending
            .extend(begins.map(|far| Passing::Begins(number, far)));
        let says = match *body {
            Body::Datagram { data, .. } => data.to_vec(),
            Body::Message { rest, .. } => match packet::echo(rest) {
                Some((_, turn, data)) => packet::echo_v4(nat64::ping(number), turn, data),
                None => return,
            },
        };
        self.passed.outward += 1;
        self.sending.push_back(Passing::Says(number, says));
    }

    /// Remembers an exchange a device began, or went on with, so that it is
    /// answered.
    fn began(&mut self, exchange: Exchange, now: Instant) {
        // A host may write to Matter's ports whoever began.
        if let Which::Datagram(from, _) = exchange.which
            && self.is_matters(exchange.device, from)
        {
            return;
        }
        if !self.exchanges.contains_key(&exchange) {
            self.exchanges.retain(|_, last| now < *last + ANSWERED);
            let count = |device: Ipv6Addr| {
                let its = self.exchanges.keys().filter(|one| one.device == device);
                its.count()
            };
            let of = if count(exchange.device) >= EXCHANGES_EACH {
                Some(exchange.device)
            } else if self.exchanges.len() >= EXCHANGES {
                nat64::busiest(self.exchanges.iter().map(|(one, last)| (one.device, *last)))
            } else {
                None
            };
            let its = self.exchanges.iter();
            let its = its.filter(|(one, _)| Some(one.device) == of);
            let goes = its.min_by_key(|(_, last)| **last).map(|(one, _)| *one);
            if let Some(goes) = goes {
                self.exchanges.remove(&goes);
            }
        }
        self.exchanges.insert(exchange, now);
    }

    /// The host of the session `number` sent this in it: a datagram's bytes,
    /// or a whole IPv4 packet where it is one of pings.
    pub fn from_session(&mut self, number: u32, data: &[u8], now: Instant) {
        let Some(far) = self.translator.far(number) else {
            return;
        };
        let answer = match far {
            Far::Datagrams(_) => self.translator.datagram(number, data),
            Far::Pings(_) => match self.translator.echoed(number, data) {
                // The host's own business with another program here.
                None => return,
                answer => answer,
            },
        };
        match answer {
            // Of one sender, however many hosts it is.
            Some(packet) => {
                let from = self.translator.mapped().address(Ipv4Addr::UNSPECIFIED);
                self.enters(from, packet, now);
            }
            None => refuse(&mut self.passed.refused.broken),
        }
    }

    /// One of the packets that were to go to the Thread network is lost:
    /// too many wait already.
    pub fn lost(&mut self) {
        self.passed.inward = self.passed.inward.saturating_sub(1);
        refuse(&mut self.passed.refused.too_many);
    }

    /// One of the packets that were to go to a host on the home's network
    /// was for this machine after all, as the system has it.
    pub fn was_here(&mut self) {
        self.passed.outward = self.passed.outward.saturating_sub(1);
        refuse(&mut self.passed.refused.here);
    }

    /// Nothing more can be sent in the session `number`, for `why`.
    pub fn session_failed(&mut self, number: u32, why: Undelivered, now: Instant) {
        let told = self.translator.failed(number, why);
        self.sending.push_back(Passing::Ends(number));
        if let Some(error) = told
            && self.told.1.uses(1, now)
        {
            self.sending.push_back(Passing::Thread(error));
        }
    }
}

fn refuse(count: &mut u64) {
    *count = count.saturating_add(1);
}
