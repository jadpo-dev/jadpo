//! What Jadpo announces on the home's network as a Thread network's border
//! router, and when (chunk MT17): RFC 4861's rules for a router, and those
//! border routers share a link by (draft-ietf-snac-simple, which
//! OpenThread's own keep to).
//!
//! An [`Announcer`] is one link's, with no socket and no clock of its own:
//! it is told what was [heard](Announcer::heard) and what the Thread
//! [network](Announcer::network) is, and [`Announcer::poll`] gives what is
//! to be sent by then.
//!
//! - **A route** to the Thread network, of low preference, so one another
//!   border router announces is used first.
//! - **An address range** for the link, when no router gives it one that
//!   works, since a host with none can't be answered. One another router
//!   gives is left to it: Jadpo takes its own back, but where two border
//!   routers gave one each, when the lower stays.
//! - **Nothing else.** Jadpo is never a way to the rest of the internet
//!   ([`nd::advertisement`] can't say it is), and where another program on
//!   this machine is one, it says nothing at all: hosts know a router by
//!   its address, so they would take the last one's word for both.
//!
//! While another border router gives the Thread network its range, there is
//! nothing to announce, and [`Announcer::leads_to`] says whether a router
//! here leads to that range: the Thread network's word alone, which any of
//! its devices can give, isn't enough to have hosts write there.
//!
//! All of it lasts [`LIFETIME`] and is said again in a tenth of that, so
//! what a killed server leaves is gone in half an hour. What is heard is
//! anyone's word: a bounded part is kept, and Jadpo speaks at most once in
//! [`SPACING`] whatever is asked of it.

use std::net::{IpAddr, Ipv6Addr};
use std::time::{Duration, Instant};

use sha2::{Digest as _, Sha256};

use super::nd::{self, Advertisement, Message, Prefix, Range};

/// How many seconds what Jadpo announces lasts: the least other border
/// routers count as a range that works.
pub const LIFETIME: u32 = 1800;

/// The least time between two advertisements.
pub const SPACING: Duration = Duration::from_secs(3);

/// The most routers remembered: those with a range that works, or a way to
/// somewhere else.
pub const ROUTERS: usize = 16;

/// How long after one advertisement the next is, at random between these.
const BETWEEN: (Duration, Duration) = (Duration::from_secs(154), Duration::from_secs(206));

/// How many are sent sooner after a change, and how soon.
const EARLY: u8 = 3;
const SOONER: Duration = Duration::from_secs(16);

/// How long after a host asks it is answered, at most.
const ANSWERING: Duration = Duration::from_millis(500);

/// How routers are asked what they are: how often, how far apart, how soon
/// the first is, at most, and how long after the last they have to answer.
const ASKS: u8 = 3;
const ASKING: Duration = Duration::from_secs(4);
const FIRST_ASK: Duration = Duration::from_secs(1);
const LAST_ANSWER: Duration = Duration::from_secs(1);

/// How long a router whose range is used may be silent before it is asked
/// whether it is still there.
const SILENT: Duration = Duration::from_secs(600);

/// How long another range beside Jadpo's, of a router that doesn't say it
/// is a border router, has to be taken back as a border router would.
const YIELDING: Duration = Duration::from_secs(600);

/// The longest a router may wait before it says again what it is (RFC 4861,
/// 6.2.1), so the longest this machine is believed to be one by one message,
/// which a neighbour can send in its name.
const AGAIN: Duration = Duration::from_secs(1800);

/// How long the radio may be lost before what was announced is taken back:
/// one plugged in again changes nothing.
pub(crate) const LOST: Duration = Duration::from_secs(60);

/// The longest anything heard is believed without being heard again.
const LONGEST: u32 = 7 * 24 * 60 * 60;

/// The two address ranges of a Thread network's border router.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ranges {
    /// The Thread network's own, which Jadpo routes to.
    pub route: Prefix,
    /// The one the home's network is given when it has none.
    pub range: Prefix,
}

impl Ranges {
    /// Those of the network whose extended PAN ID this is: the same each
    /// time, and for each border router of it. The ID is no secret, since
    /// every router on the network and every border router says it.
    ///
    /// The home's is made as OpenThread's border routers make it, so one of
    /// those on the same Thread network gives the same.
    pub fn of(extended_pan_id: [u8; 8]) -> Ranges {
        let [a, b, c, d, e, _, g, h] = extended_pan_id;
        let mut hash = Sha256::new();
        hash.update(b"jadpo thread network");
        hash.update(extended_pan_id);
        let [i, j, k, l, m, ..] = <[u8; 32]>::from(hash.finalize());
        Ranges {
            route: Prefix::new([0xFD, i, j, k, l, m, 0, 1]),
            range: Prefix::new([0xFD, a, b, c, d, e, g, h]),
        }
    }
}

/// What is to be sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sending {
    pub to: Ipv6Addr,
    pub message: Vec<u8>,
    /// The ranges it gives or takes back, which this machine, not hearing
    /// itself, takes an address in as its neighbours do.
    pub ranges: Vec<Range>,
}

/// What Jadpo does on the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// There is no Thread network to announce.
    Idle,
    /// Asking what routers there are.
    Looking,
    /// Announcing a route to the network, and the range if it gives one.
    Announcing {
        route: Prefix,
        range: Option<Prefix>,
    },
    /// Another program on this machine is a router of the link.
    Elsewhere { route: Prefix },
}

/// One link's.
#[derive(Debug)]
pub struct Announcer {
    /// This machine's address on the link.
    own: Ipv6Addr,
    network: Option<Ranges>,
    /// The Thread network's range, where another border router gives it.
    other: Option<Prefix>,
    /// When a lost network is given up.
    lost: Option<Instant>,
    asking: Option<Asking>,
    /// Whether routers have had time to answer since the network came.
    settled: bool,
    routers: Vec<Router>,
    /// Until when another program on this machine is a router here.
    elsewhere: Option<Instant>,
    /// Whether Jadpo gives the link its range.
    gives: bool,
    /// The range hosts were last told to use, and until when they may.
    given: Option<(Prefix, Instant)>,
    /// Those they were told to stop using, until they are gone.
    ending: Vec<(Prefix, Instant)>,
    /// The route they were last told of.
    routed: Option<Prefix>,
    /// Those taken back, and how many times more that is said.
    retracted: Vec<(Prefix, u8)>,
    /// The last advertisement, and when it was.
    said: Option<(Instant, Vec<u8>)>,
    /// When the next is due, and how many are early.
    due: Option<Instant>,
    early: u8,
    random: u64,
}

#[derive(Debug)]
struct Asking {
    since: Instant,
    sent: u8,
    next: Instant,
}

/// Another router, as it last said it was.
#[derive(Debug)]
struct Router {
    address: Ipv6Addr,
    heard: Instant,
    /// Until when it is a way to the rest of the internet.
    default_until: Option<Instant>,
    managed: bool,
    other: bool,
    border_router: bool,
    ranges: Vec<Held>,
    /// What is on the link by its word, and what it leads to, each until
    /// when.
    near: Vec<(Prefix, Instant)>,
    routes: Vec<(Prefix, Instant)>,
}

impl Router {
    fn leads_to(&self, range: Prefix) -> bool {
        self.routes.iter().any(|(to, _)| *to == range)
    }

    /// Whether nothing it said lasts still.
    fn is_over(&self) -> bool {
        self.default_until.is_none()
            && self.ranges.is_empty()
            && self.near.is_empty()
            && self.routes.is_empty()
    }
}

/// Takes what a router says `now` of ranges into what it said before, no
/// more than are kept of one message.
fn noted(known: &mut Vec<(Prefix, Instant)>, said: &[(Prefix, u32)], now: Instant) {
    for (range, seconds) in said {
        known.retain(|(one, until)| one != range && *until > now);
        if *seconds > 0 && known.len() < nd::RANGES {
            known.push((*range, lasting(*seconds, now)));
        }
    }
}

/// Until when something heard `now` is believed.
fn lasting(seconds: u32, now: Instant) -> Instant {
    now + Duration::from_secs(u64::from(seconds.min(LONGEST)))
}

/// A range that works, until `until` unless it is said again.
#[derive(Debug)]
struct Held {
    prefix: Prefix,
    first: Instant,
    until: Instant,
}

impl Announcer {
    /// For the link this machine's address on which is `own`; `seed` is
    /// random, so no two machines keep step.
    pub fn new(own: Ipv6Addr, seed: u64) -> Announcer {
        Announcer {
            own,
            network: None,
            other: None,
            lost: None,
            asking: None,
            settled: false,
            routers: Vec::new(),
            elsewhere: None,
            gives: false,
            given: None,
            ending: Vec::new(),
            routed: None,
            retracted: Vec::new(),
            said: None,
            due: None,
            early: 0,
            random: seed,
        }
    }

    /// The Thread network Jadpo is the border router of is `network`, or
    /// there is none: what was announced of another is taken back.
    pub fn network(&mut self, network: Option<Ranges>, now: Instant) {
        self.lost = None;
        if network == self.network {
            return;
        }
        if self.network.is_some() {
            self.retracted
                .extend(self.routed.take().map(|route| (route, EARLY)));
            self.retract();
            self.hurry(now);
        }
        self.network = network;
        self.settled = false;
        self.asking = None;
        if network.is_some() {
            self.ask(now);
        }
    }

    /// Another border router gives the Thread network the range `other`, or
    /// none does: the routers here are asked which of them leads there.
    pub fn anothers(&mut self, other: Option<Prefix>, now: Instant) {
        if other == self.other {
            return;
        }
        self.other = other;
        let is_known = |to| self.routers.iter().any(|one| one.leads_to(to));
        if self.asking.is_none() && other.is_some_and(|to| !is_known(to)) {
            self.ask(now);
        }
    }

    /// Whether hosts here reach devices in `range`, which another border
    /// router gives the Thread network by the network's own word: a router
    /// has said it leads there, and it is a site's own range, and no
    /// router's nor any of this machine's `addresses` has it on the link.
    /// Otherwise what a device says could have hosts write to an address of
    /// the internet's, or of a neighbour's.
    pub fn leads_to(&self, range: Prefix, addresses: &[(IpAddr, u8, bool)], now: Instant) -> bool {
        let lasts = |all: &[(Prefix, Instant)]| {
            all.iter().any(|(one, until)| *one == range && *until > now)
        };
        let is_near = |(address, ..): &(IpAddr, u8, bool)| matches!(address, IpAddr::V6(address) if Prefix::of(*address) == range);
        range.is_a_sites()
            && self.routers.iter().any(|one| lasts(&one.routes))
            && !self.routers.iter().any(|one| lasts(&one.near))
            && !addresses.iter().any(is_near)
    }

    /// The radio is lost, and its network with it unless it is back soon.
    pub fn lost(&mut self, now: Instant) {
        if self.network.is_some() {
            self.lost.get_or_insert(now + LOST);
        }
    }

    /// What came from `from`, a neighbour if its hop limit says so.
    pub fn heard(&mut self, from: Ipv6Addr, hop_limit: u8, message: &[u8], now: Instant) {
        match nd::read(from, hop_limit, message) {
            Some(Message::Solicitation) if from != self.own => {
                let soon = now + self.jitter(ANSWERING);
                // Nothing is due while there is nothing to say.
                self.due = self.due.map(|due| due.min(soon));
            }
            Some(Message::Advertisement(said)) if !self.is_echo(from, message) => {
                self.advertised(from, &said, now);
            }
            _ => {}
        }
    }

    /// Whether a message is Jadpo's own last one, which the machine gives
    /// every program on it that listens. The kernel put its sum in.
    fn is_echo(&self, from: Ipv6Addr, message: &[u8]) -> bool {
        let same =
            |said: &[u8]| said.get(..2) == message.get(..2) && said.get(4..) == message.get(4..);
        from == self.own && self.said.as_ref().is_some_and(|(_, said)| same(said))
    }

    fn advertised(&mut self, from: Ipv6Addr, said: &Advertisement, now: Instant) {
        let until = |seconds: u32| lasting(seconds, now);
        let default_until = (said.default_for > 0).then(|| until(said.default_for.into()));
        if from == self.own {
            if self.elsewhere.is_some() && default_until.is_none() {
                self.hurry(now);
            }
            self.elsewhere = default_until.map(|until| until.min(now + AGAIN));
        }
        let known = self.routers.iter().position(|one| one.address == from);
        let (mut ranges, mut near, mut routes) = known
            .map(|at| self.routers.swap_remove(at))
            .map(|one| (one.ranges, one.near, one.routes))
            .unwrap_or_default();
        noted(&mut near, &said.near, now);
        noted(&mut routes, &said.routes, now);
        for range in &said.ranges {
            let until = until(range.preferred);
            let room = ranges.len() < nd::RANGES;
            match ranges.iter_mut().find(|held| held.prefix == range.prefix) {
                Some(held) => held.until = until,
                None if room => ranges.push(Held {
                    prefix: range.prefix,
                    first: now,
                    until,
                }),
                None => {}
            }
        }
        ranges.retain(|held| held.until > now);
        // Another took back the range Jadpo gives too, as it stopped.
        let ours = self.network.filter(|_| self.gives).map(|own| own.range);
        let ended = |range: &Range| Some(range.prefix) == ours && range.preferred == 0;
        if said.ranges.iter().any(ended) {
            self.hurry(now);
        }
        let router = Router {
            address: from,
            heard: now,
            default_until,
            managed: said.managed,
            other: said.other,
            border_router: said.border_router,
            ranges,
            near,
            routes,
        };
        if router.is_over() {
            return;
        }
        self.routers.push(router);
        if self.routers.len() > ROUTERS {
            // One with no range is worth least, then the longest silent.
            let worth = |one: &Router| (!one.ranges.is_empty(), one.heard);
            let least = (0..self.routers.len()).min_by_key(|at| self.routers.get(*at).map(worth));
            if let Some(least) = least {
                self.routers.swap_remove(least);
            }
        }
    }

    /// What is to be sent by `now`, one message each time it is asked.
    pub fn poll(&mut self, now: Instant) -> Option<Sending> {
        self.forget(now);
        if let Some(asked) = self.asks(now) {
            return Some(asked);
        }
        self.decide(now);
        let spaced = self.said.as_ref().map_or(now, |(last, _)| *last + SPACING);
        if self.due? > now || spaced > now || self.elsewhere.is_some() {
            return None;
        }
        let (ranges, routes) = self.saying(now);
        if ranges.is_empty() && routes.is_empty() {
            self.due = None;
            return None;
        }
        let (managed, other) = self.settings(now);
        let message = nd::advertisement(managed, other, &ranges, &routes);
        self.said = Some((now, message.clone()));
        self.routed = routes
            .iter()
            .find(|(_, lifetime)| *lifetime > 0)
            .map(|(route, _)| *route);
        for range in ranges.iter().filter(|range| range.preferred > 0) {
            self.given = Some((range.prefix, now + Duration::from_secs(range.valid.into())));
        }
        for (_, left) in &mut self.retracted {
            *left = left.saturating_sub(1);
        }
        self.retracted.retain(|(_, left)| *left > 0);
        self.early = self.early.saturating_sub(1);
        let next = if self.early > 0 {
            SOONER
        } else {
            BETWEEN.0 + self.jitter(BETWEEN.1.saturating_sub(BETWEEN.0))
        };
        self.due = Some(now + next);
        Some(Sending {
            to: nd::HOSTS,
            message,
            ranges,
        })
    }

    /// When there may be something to send, unless something is heard or
    /// runs out before.
    pub fn next(&self) -> Option<Instant> {
        let spaced = |due: Instant| match &self.said {
            Some((last, _)) => due.max(*last + SPACING),
            None => due,
        };
        let due = self.due.filter(|_| self.elsewhere.is_none()).map(spaced);
        let asks = self.network.is_some() || self.other.is_some();
        let asking = self.asking.as_ref().filter(|_| asks);
        let asking = asking.map(|asking| asking.next);
        due.into_iter().chain(asking).min()
    }

    /// What Jadpo says as it stops, if it said anything: its route is gone,
    /// and no new connection is to use its range, unless another border
    /// router of the same Thread network gives that too.
    pub fn stop(&mut self, now: Instant) -> Option<Vec<u8>> {
        self.forget(now);
        if self.said.is_none() || self.elsewhere.is_some() {
            self.network = None;
            return None;
        }
        self.retracted
            .extend(self.routed.take().map(|route| (route, EARLY)));
        self.retract();
        self.network = None;
        let (ranges, routes) = self.saying(now);
        let (managed, other) = self.settings(now);
        let nothing = ranges.is_empty() && routes.is_empty();
        (!nothing).then(|| nd::advertisement(managed, other, &ranges, &routes))
    }

    pub fn standing(&self) -> Standing {
        match self.network {
            None => Standing::Idle,
            Some(_) if !self.settled => Standing::Looking,
            Some(Ranges { route, .. }) if self.elsewhere.is_some() => Standing::Elsewhere { route },
            Some(Ranges { route, range }) => Standing::Announcing {
                route,
                range: self.gives.then_some(range),
            },
        }
    }

    /// Lets go of all that has run out.
    fn forget(&mut self, now: Instant) {
        if self.lost.is_some_and(|at| at <= now) {
            self.network(None, now);
        }
        if self.elsewhere.is_some_and(|until| until <= now) {
            self.elsewhere = None;
            self.hurry(now);
        }
        for router in &mut self.routers {
            router.ranges.retain(|held| held.until > now);
            router.near.retain(|(_, until)| *until > now);
            router.routes.retain(|(_, until)| *until > now);
            router.default_until = router.default_until.filter(|until| *until > now);
        }
        self.routers.retain(|one| !one.is_over());
        // Until the next one would find it gone.
        self.ending.retain(|(_, until)| *until > now + BETWEEN.1);
    }

    /// Starts asking what routers there are.
    fn ask(&mut self, now: Instant) {
        self.asking = Some(Asking {
            since: now,
            sent: 0,
            next: now + self.jitter(FIRST_ASK),
        });
    }

    /// Asks again if it is time to, and once all have had time to answer,
    /// forgets each router that didn't, of those whose word is used.
    fn asks(&mut self, now: Instant) -> Option<Sending> {
        if self.network.is_none() && self.other.is_none() {
            return None;
        }
        let other = self.other;
        let is_used =
            |one: &Router| !one.ranges.is_empty() || other.is_some_and(|other| one.leads_to(other));
        let silent = |one: &Router| is_used(one) && now >= one.heard + SILENT;
        if self.asking.is_none() && self.routers.iter().any(silent) {
            self.ask(now);
        }
        let asking = self.asking.as_mut().filter(|asking| asking.next <= now)?;
        if asking.sent < ASKS {
            asking.sent += 1;
            asking.next = now
                + if asking.sent < ASKS {
                    ASKING
                } else {
                    LAST_ANSWER
                };
            return Some(Sending {
                to: nd::ROUTERS,
                message: nd::solicitation(),
                ranges: Vec::new(),
            });
        }
        let since = asking.since;
        self.asking = None;
        self.routers
            .retain(|one| one.heard >= since || !is_used(one));
        if self.network.is_some() && !self.settled {
            self.settled = true;
            self.hurry(now);
        }
        None
    }

    /// Whether the link needs Jadpo's range.
    fn decide(&mut self, now: Instant) {
        let Some(own) = self.network.filter(|_| self.settled) else {
            return;
        };
        let others = |keep: &dyn Fn(&Router, &Held) -> bool| {
            let each = self.routers.iter();
            each.flat_map(|one| one.ranges.iter().map(move |held| (one, held)))
                .filter(|(_, held)| held.prefix != own.range)
                .any(|(one, held)| keep(one, held))
        };
        if !self.gives {
            if !others(&|_, _| true) {
                self.gives = true;
                self.ending.retain(|(prefix, _)| *prefix != own.range);
                self.hurry(now);
            }
        // Of two border routers' ranges the lower stays, and each knows
        // which that is.
        } else if others(&|one, held| {
            let follows =
                one.border_router || one.default_until.is_none() && now < held.first + YIELDING;
            held.prefix < own.range || !follows
        }) {
            self.retract();
            self.hurry(now);
        }
    }

    /// Has hosts stop using the range Jadpo gave.
    fn retract(&mut self) {
        self.gives = false;
        self.ending.extend(self.given.take());
    }

    /// The ranges and routes to say.
    fn saying(&self, now: Instant) -> (Vec<Range>, Vec<(Prefix, u32)>) {
        let by_another = |prefix: Prefix| {
            let mut ranges = self.routers.iter().flat_map(|one| &one.ranges);
            ranges.any(|held| held.prefix == prefix)
        };
        let mut ranges = Vec::new();
        let mut routes = Vec::new();
        if let Some(own) = self.network.filter(|_| self.settled) {
            if self.gives {
                ranges.push(Range {
                    prefix: own.range,
                    preferred: LIFETIME,
                    valid: LIFETIME,
                });
            }
            // One that is the link's own isn't Thread's to route to.
            if !by_another(own.route) {
                routes.push((own.route, LIFETIME));
            } else if self.routed.is_some() {
                routes.push((own.route, 0));
            }
        }
        for (prefix, until) in &self.ending {
            let left = until.saturating_duration_since(now).as_secs();
            let valid = u32::try_from(left).unwrap_or(LIFETIME).min(LIFETIME);
            if valid > 0 && !by_another(*prefix) {
                ranges.push(Range {
                    prefix: *prefix,
                    preferred: 0,
                    valid,
                });
            }
        }
        for (prefix, _) in &self.retracted {
            if routes.iter().all(|(route, _)| route != prefix) {
                routes.push((*prefix, 0));
            }
        }
        (ranges, routes)
    }

    /// What the link's own router says of DHCPv6: a host may take the last
    /// it heard, from whichever router, as the link's.
    fn settings(&self, now: Instant) -> (bool, bool) {
        let ways = self.routers.iter();
        ways.filter(|one| one.default_until.is_some_and(|until| until > now))
            .max_by_key(|one| one.heard)
            .map_or((false, false), |one| (one.managed, one.other))
    }

    /// Has what changed said now, and twice more soon.
    fn hurry(&mut self, now: Instant) {
        self.early = EARLY;
        self.due = Some(now);
    }

    fn jitter(&mut self, most: Duration) -> Duration {
        jitter(&mut self.random, most)
    }
}

/// Up to `most`, at random (SplitMix64).
pub(super) fn jitter(random: &mut u64, most: Duration) -> Duration {
    *random = random.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut mixed = *random;
    mixed = (mixed ^ mixed >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed = (mixed ^ mixed >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^= mixed >> 31;
    let most = u64::try_from(most.as_millis()).unwrap_or(u64::MAX);
    Duration::from_millis(mixed % most.saturating_add(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: Ipv6Addr = Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 1);
    const JADPO: Ipv6Addr = Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 0xA);
    const SECOND: Ipv6Addr = Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 0xB);

    fn seconds(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    /// Two networks, the first's range the lower.
    fn networks() -> [Ranges; 2] {
        [Ranges::of([1; 8]), Ranges::of([2; 8])]
    }

    fn range(text: &str, preferred: u32) -> Range {
        Range {
            prefix: Prefix::of(text.parse().unwrap()),
            preferred,
            valid: preferred.max(1800),
        }
    }

    /// As a home's own router says it: a way to the internet for
    /// `default_for` seconds, its other settings by DHCPv6.
    fn routers(default_for: u16, ranges: &[Range]) -> Vec<u8> {
        let mut message = nd::advertisement(false, true, ranges, &[]);
        message[5] &= !0x02;
        message[6..8].copy_from_slice(&default_for.to_be_bytes());
        message
    }

    type Said = (Duration, Ipv6Addr, Sending);

    /// A link with some border routers of Jadpo's on it, and a clock of its
    /// own, each hearing the others and itself.
    struct Link {
        start: Instant,
        now: Instant,
        on: Vec<Announcer>,
        /// Whether none hears another.
        apart: bool,
        said: Vec<Said>,
    }

    impl Link {
        fn new(on: &[(Ipv6Addr, Ranges)]) -> Link {
            let now = Instant::now();
            let on = on.iter().zip(1..).map(|((own, network), seed)| {
                let mut one = Announcer::new(*own, seed);
                one.network(Some(*network), now);
                one
            });
            Link {
                start: now,
                now,
                on: on.collect(),
                apart: false,
                said: Vec::new(),
            }
        }

        fn say(&mut self, from: Ipv6Addr, message: &[u8]) {
            for one in &mut self.on {
                if !self.apart || one.own == from {
                    one.heard(from, 255, message, self.now);
                }
            }
        }

        /// Lets `time` pass: what was said in it.
        fn pass(&mut self, time: Duration) -> Vec<Said> {
            let (end, from) = (self.now + time, self.said.len());
            while self.now < end {
                self.now += Duration::from_millis(100);
                for at in 0..self.on.len() {
                    while let Some(sending) = self.on[at].poll(self.now) {
                        let own = self.on[at].own;
                        self.say(own, &sending.message);
                        self.said.push((self.now - self.start, own, sending));
                    }
                }
            }
            self.said[from..].to_vec()
        }
    }

    /// The advertisements of `said`, as a neighbour reads them.
    fn read(said: &[Said]) -> Vec<Advertisement> {
        let read = |(_, from, sending): &Said| match nd::read(*from, 255, &sending.message).unwrap()
        {
            Message::Advertisement(said) => Some(said),
            Message::Solicitation => None,
        };
        said.iter().filter_map(read).collect()
    }

    /// The routes in an advertisement of Jadpo's, each with its lifetime.
    fn routes(message: &[u8]) -> Vec<(Prefix, u32)> {
        let mut rest = &message[16..];
        let mut found = Vec::new();
        while let [kind, words, ..] = *rest {
            let (option, after) = rest.split_at(usize::from(words) * 8);
            if kind == 24 {
                let lifetime = u32::from_be_bytes(option[4..8].try_into().unwrap());
                found.push((Prefix::new(option[8..16].try_into().unwrap()), lifetime));
            }
            rest = after;
        }
        found
    }

    /// The range `one` gives the link.
    fn gives(one: &Announcer) -> Option<Prefix> {
        match one.standing() {
            Standing::Announcing { range, .. } => range,
            other => panic!("{other:?}"),
        }
    }

    /// The same two for a network each time, its home's as OpenThread's
    /// border routers have it.
    #[test]
    fn a_networks_ranges_are_its_own_and_stay_the_same() {
        let network = Ranges::of([0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF]);
        assert_eq!(network.range.to_string(), "fd01:2345:6789:cdef::/64");
        assert_eq!(network.route.to_string(), "fded:1e33:f167:1::/64");
        let others = networks();
        assert_ne!(others[0].route, others[1].route);
        for one in others {
            assert!(one.route.is_for_hosts() && one.range.is_for_hosts());
            assert_ne!(one.route, one.range);
        }
    }

    #[test]
    fn a_link_with_no_range_is_given_one_and_a_route() {
        let own = networks()[0];
        let mut link = Link::new(&[(JADPO, own)]);
        assert_eq!(link.on[0].standing(), Standing::Looking);
        let asked = link.pass(seconds(8));
        assert!(asked.iter().all(|(_, _, one)| one.to == nd::ROUTERS));
        let first = link.pass(seconds(3));
        let first = &first.last().unwrap().2;
        assert_eq!(first.to, nd::HOSTS);
        assert_eq!(routes(&first.message), [(own.route, LIFETIME)]);
        let given = Range {
            prefix: own.range,
            preferred: LIFETIME,
            valid: LIFETIME,
        };
        assert_eq!(first.ranges, [given]);
        assert_eq!(gives(&link.on[0]), Some(own.range));

        link.pass(seconds(3600));
        let (asked, said): (Vec<_>, Vec<_>) = link
            .said
            .iter()
            .partition(|(_, _, one)| one.to == nd::ROUTERS);
        assert_eq!(asked.len(), 3);
        let gaps: Vec<_> = said.windows(2).map(|two| two[1].0 - two[0].0).collect();
        let tick = Duration::from_millis(200);
        assert!(gaps[..2].iter().all(|gap| *gap < SOONER + tick), "{gaps:?}");
        for gap in &gaps[2..] {
            assert!((BETWEEN.0..BETWEEN.1 + tick).contains(gap), "{gaps:?}");
        }
        for one in read(&link.said) {
            assert_eq!((one.default_for, one.ranges), (0, vec![given]));
        }
    }

    /// The home's own range is left alone, and its other settings aren't
    /// contradicted.
    #[test]
    fn a_link_with_a_range_is_given_a_route_alone() {
        // One lower than Jadpo's, one higher, and one that lasts a minute.
        for (home, preferred) in [("2001:db8::", 3600), ("fdff::", 3600), ("fdff::", 60)] {
            let own = networks()[0];
            let mut link = Link::new(&[(JADPO, own)]);
            for _ in 0..90 {
                link.say(HOME, &routers(1800, &[range(home, preferred)]));
                link.pass(seconds(20));
            }
            let said = read(&link.said);
            assert!(said.len() > 5, "{home}");
            for one in said {
                assert_eq!(one.ranges, [], "{home}");
                assert!(one.other && !one.managed && one.default_for == 0);
            }
            let last = &link.said.last().unwrap().2;
            assert_eq!(routes(&last.message), [(own.route, LIFETIME)]);
        }
    }

    /// A router back after a power cut, or replaced: Jadpo's range goes as
    /// its own comes, and is back once the router is gone for good.
    #[test]
    fn a_range_is_taken_back_for_the_homes_own() {
        let own = networks()[0];
        let mut link = Link::new(&[(JADPO, own)]);
        link.pass(seconds(400));
        let home = routers(1800, &[range("fdff::", 604_800)]);
        link.say(HOME, &home);
        let taken = &read(&link.pass(seconds(4)))[0];
        let [taken] = taken.ranges[..] else {
            panic!("{taken:?}");
        };
        assert_eq!((taken.prefix, taken.preferred), (own.range, 0));
        // Hosts have it no longer than they were told they would.
        assert!((1500..=LIFETIME).contains(&taken.valid), "{taken:?}");
        let later = link.pass(seconds(590));
        assert!(later.iter().all(|(_, _, one)| one.to == nd::HOSTS));
        let asked = link.pass(seconds(20));
        let asked = asked.iter().filter(|(_, _, one)| one.to == nd::ROUTERS);
        assert_eq!(asked.count(), 3);
        assert_eq!(gives(&link.on[0]), Some(own.range));

        // One that answers is there still.
        link.say(HOME, &home);
        for _ in 0..3600 {
            for (_, _, one) in link.pass(seconds(1)) {
                if one.to == nd::ROUTERS {
                    link.say(HOME, &home);
                }
            }
        }
        assert_eq!(gives(&link.on[0]), None);
        let last = read(&link.said).pop().unwrap();
        assert_eq!(last.ranges, [], "still said after it ran out");
    }

    /// Two border routers, each with a network of its own: the one that is
    /// there first gives a range, and where both do, since neither heard
    /// the other, the lower stays.
    #[test]
    fn two_border_routers_settle_on_one_range() {
        let [low, high] = networks();
        assert!(low.range < high.range);
        for order in [[low, high], [high, low]] {
            let mut link = Link::new(&[(JADPO, order[0]), (SECOND, order[1])]);
            link.pass(seconds(60));
            assert_eq!(link.on.iter().filter_map(gives).count(), 1);

            let mut link = Link::new(&[(JADPO, order[0]), (SECOND, order[1])]);
            link.apart = true;
            link.pass(seconds(60));
            assert_eq!(link.on.iter().filter_map(gives).count(), 2);
            link.apart = false;
            link.pass(seconds(240));
            let given: Vec<_> = link.on.iter().filter_map(gives).collect();
            assert_eq!(given, [low.range]);
            // It stays so, and each network is routed to.
            for (_, from, one) in link.pass(seconds(7200)) {
                let own = order[usize::from(from == SECOND)];
                if one.to == nd::HOSTS {
                    assert_eq!(routes(&one.message), [(own.route, LIFETIME)]);
                }
            }
            let given: Vec<_> = link.on.iter().filter_map(gives).collect();
            assert_eq!(given, [low.range]);
        }
    }

    /// Two of one Thread network give the same, so either may go.
    #[test]
    fn two_of_one_network_give_one_range_and_either_may_stop() {
        let own = networks()[0];
        let mut link = Link::new(&[(JADPO, own), (SECOND, own)]);
        link.pass(seconds(100));
        for one in read(&link.said) {
            assert!(one.ranges.iter().all(|range| range.prefix == own.range));
        }
        let now = link.now;
        let bye = link.on[0].stop(now).unwrap();
        assert_eq!(routes(&bye), [(own.route, 0)]);
        assert_eq!(bye.len(), 16 + 16, "it takes the range back");
        link.on.remove(0);
        link.say(JADPO, &bye);
        link.pass(seconds(3600));
        let last = read(&link.said).pop().unwrap();
        assert_eq!(last.ranges[0].preferred, LIFETIME);
        // The last to stop takes it back.
        let now = link.now;
        let bye = link.on[0].stop(now).unwrap();
        let Some(Message::Advertisement(said)) = nd::read(SECOND, 255, &bye) else {
            panic!("{bye:?}");
        };
        assert_eq!((said.ranges[0].preferred, said.default_for), (0, 0));
        assert!((1..=LIFETIME).contains(&said.ranges[0].valid));
    }

    /// OpenThread's older border routers don't say what they are, and give
    /// way to a lower range as they do; a home's router with no way to the
    /// internet looks the same, and doesn't.
    #[test]
    fn a_range_that_never_gives_way_is_given_way_to() {
        let [low, high] = networks();
        let mut link = Link::new(&[(JADPO, low)]);
        link.pass(seconds(60));
        for minute in 0..15 {
            link.say(HOME, &routers(0, &[range("fdff::", 1800)]));
            link.pass(seconds(60));
            assert_eq!(gives(&link.on[0]).is_some(), minute < 9, "{minute}");
        }
        // One lower is given way to at once, as OpenThread's expect.
        let mut link = Link::new(&[(JADPO, high)]);
        link.pass(seconds(60));
        let lower = range(&low.range.address(0).to_string(), 1800);
        link.say(HOME, &routers(0, &[lower]));
        link.pass(seconds(4));
        assert_eq!(gives(&link.on[0]), None);
    }

    #[test]
    fn a_radio_lost_for_less_than_a_minute_changes_nothing() {
        let own = networks()[0];
        let mut link = Link::new(&[(JADPO, own)]);
        link.pass(seconds(60));
        let now = link.now;
        link.on[0].lost(now);
        link.pass(seconds(50));
        let now = link.now;
        link.on[0].network(Some(own), now);
        assert!(link.pass(seconds(90)).is_empty());
        let now = link.now;
        link.on[0].lost(now);
        let kept = read(&link.pass(seconds(59)));
        let ranges = kept.iter().flat_map(|one| &one.ranges);
        assert!(ranges.into_iter().all(|range| range.preferred == LIFETIME));
        let gone = link.pass(seconds(40));
        assert_eq!(gone.len(), 3);
        for (_, _, one) in gone {
            assert_eq!(routes(&one.message), [(own.route, 0)]);
            assert_eq!(one.ranges[0].preferred, 0);
        }
        assert_eq!(link.on[0].standing(), Standing::Idle);
        // Said until the last of it is about to run out, then no more.
        link.pass(seconds(1800));
        assert!(link.pass(seconds(1800)).is_empty());
    }

    /// Whatever is asked, and however often.
    #[test]
    fn jadpo_speaks_no_oftener_than_it_may() {
        let mut link = Link::new(&[(JADPO, networks()[0])]);
        link.pass(seconds(60));
        let from = link.said.len();
        for turn in 0..600 {
            link.say(HOME, &nd::solicitation());
            // One that gives a range and takes it back in turn.
            let preferred = if turn % 2 == 0 { 1800 } else { 0 };
            link.say(HOME, &routers(1800, &[range("2001:db8::", preferred)]));
            link.pass(Duration::from_millis(100));
        }
        let said = &link.said[from..];
        assert!(said.windows(2).all(|two| two[1].0 - two[0].0 >= SPACING));
        assert!((15..=21).contains(&said.len()), "{}", said.len());
    }

    #[test]
    fn a_crowd_of_routers_is_kept_to_a_few() {
        let mut link = Link::new(&[(JADPO, networks()[0])]);
        link.say(HOME, &routers(1800, &[range("2001:db8::", 86400)]));
        for number in 0..500 {
            let from = Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 1, number);
            // Each a way to the internet, and none with a range.
            link.say(from, &routers(1800, &[]));
        }
        let one = &link.on[0];
        assert_eq!(one.routers.len(), ROUTERS);
        assert!(one.routers.iter().any(|router| router.address == HOME));
        let many: Vec<_> = (0..200)
            .map(|number| range(&format!("2001:db8:0:{number:x}::"), 1800))
            .collect();
        for some in many.chunks(8) {
            link.say(HOME, &routers(1800, some));
        }
        let home = link.on[0].routers.iter().find(|one| one.address == HOME);
        assert_eq!(home.unwrap().ranges.len(), nd::RANGES);
    }

    /// Whatever the Thread network says its range is, hosts are told of its
    /// devices only where a router here leads there: never at an address of
    /// the internet's, or on the home's own network.
    #[test]
    fn another_border_routers_range_is_one_a_router_here_leads_to() {
        let theirs = Prefix::of("fd77::".parse().unwrap());
        let mut link = Link::new(&[]);
        link.on.push(Announcer::new(JADPO, 1));
        link.on[0].anothers(Some(theirs), link.now);
        let leads = |link: &Link, to: Prefix, machine: &[&str]| {
            let machine = machine.iter();
            let machine: Vec<_> = machine.map(|at| (at.parse().unwrap(), 64, true)).collect();
            link.on[0].leads_to(to, &machine, link.now)
        };
        // The routers are asked, and until one leads there none does.
        let asked = link.pass(seconds(20));
        assert_eq!(asked.len(), usize::from(ASKS));
        assert!(asked.iter().all(|(.., sending)| sending.to == nd::ROUTERS));
        assert!(!leads(&link, theirs, &[]));
        let to = |all: &[(&str, u32)]| -> Vec<(Prefix, u32)> {
            let of = |(at, secs): &(&str, u32)| (Prefix::of(at.parse().unwrap()), *secs);
            all.iter().map(of).collect()
        };
        let says = |ranges: &[Range], routes: &[(&str, u32)]| {
            nd::advertisement(false, false, ranges, &to(routes))
        };
        link.say(
            SECOND,
            &says(&[], &[("fd77:0:0:1::", 1800), ("2001:db8::", 1800)]),
        );
        assert!(!leads(&link, theirs, &[]));
        link.say(SECOND, &says(&[], &[("fd77::", 1800)]));
        assert!(leads(&link, theirs, &["2001:db8::1", "fd22::1"]));
        // One of the internet's could be anybody's.
        let internet = Prefix::of("2001:db8::".parse().unwrap());
        assert!(!leads(&link, internet, &[]));
        // The machine is there, or another router has it on the link, if
        // only for hosts it gives their addresses.
        assert!(!leads(&link, theirs, &["fd77::5"]));
        let mut near = says(&[range("fd77::", 0)], &[]);
        near[19] = 0x80;
        link.say(HOME, &near);
        assert!(!leads(&link, theirs, &[]));
        link.pass(seconds(1801));
        assert!(!leads(&link, theirs, &[]), "it is over");
        // It leads there again, and then stops saying so, or says it doesn't.
        link.say(SECOND, &says(&[], &[("fd77::", 7200)]));
        assert!(leads(&link, theirs, &[]));
        link.pass(SILENT - seconds(1));
        assert!(leads(&link, theirs, &[]));
        assert_eq!(link.pass(seconds(20)).len(), usize::from(ASKS));
        assert!(!leads(&link, theirs, &[]), "it is gone");
        link.say(SECOND, &says(&[], &[("fd77::", 1800)]));
        link.say(SECOND, &says(&[], &[("fd77::", 0)]));
        assert!(!leads(&link, theirs, &[]), "it was taken back");
        // Nothing is asked once no other gives one.
        link.on[0].anothers(None, link.now);
        assert_eq!(link.pass(seconds(3600)), []);
        assert_eq!(link.on[0].next(), None);
    }

    /// Where this machine is the home's router, by another program, hosts
    /// would take Jadpo's word that it is none.
    #[test]
    fn nothing_is_said_over_this_machines_own_router() {
        let own = networks()[0];
        let mut link = Link::new(&[(JADPO, own)]);
        let router = routers(1800, &[range("2001:db8::", 86400)]);
        link.pass(seconds(5));
        link.say(JADPO, &router);
        let later = link.pass(seconds(1700));
        assert!(later.iter().all(|(_, _, one)| one.to == nd::ROUTERS));
        assert_eq!(
            link.on[0].standing(),
            Standing::Elsewhere { route: own.route }
        );
        let now = link.now;
        assert_eq!(link.on[0].stop(now), None);
        assert_eq!(link.on[0].standing(), Standing::Idle);

        // Once that program says it is none, Jadpo speaks.
        let mut link = Link::new(&[(JADPO, own)]);
        link.pass(seconds(60));
        link.say(JADPO, &router);
        assert!(link.pass(seconds(500)).is_empty());
        link.say(JADPO, &routers(0, &[]));
        assert_eq!(read(&link.pass(seconds(4))).len(), 1);

        // A neighbour can say it in this machine's name, which is believed
        // no longer than such a program would wait to say it again.
        link.say(JADPO, &routers(u16::MAX, &[]));
        assert!(read(&link.pass(seconds(1790))).is_empty());
        assert!(!read(&link.pass(seconds(20))).is_empty());
    }

    /// The Thread network's own range on the link would be taken from it.
    #[test]
    fn a_network_that_is_the_links_own_isnt_routed_to() {
        let own = networks()[0];
        let mut link = Link::new(&[(JADPO, own)]);
        link.pass(seconds(100));
        let stolen = range(&own.route.address(0).to_string(), 1800);
        link.say(HOME, &routers(1800, &[stolen]));
        let said = link.pass(seconds(20));
        assert_eq!(routes(&said[0].2.message), [(own.route, 0)]);
        let last = &said.last().unwrap().2;
        assert!(said.len() > 1 && routes(&last.message).is_empty());
    }

    /// The network's extended PAN ID changed: what was said of the old one
    /// is taken back.
    #[test]
    fn another_network_takes_the_place_of_the_last() {
        let [first, second] = networks();
        let mut link = Link::new(&[(JADPO, first)]);
        link.pass(seconds(60));
        let now = link.now;
        link.on[0].network(Some(second), now);
        let said = link.pass(seconds(60));
        assert_eq!(routes(&said[0].2.message), [(first.route, 0)]);
        let last = &said.last().unwrap().2;
        assert_eq!(routes(&last.message)[0], (second.route, LIFETIME));
        let given = last.ranges.iter();
        let given: Vec<_> = given.map(|range| (range.prefix, range.preferred)).collect();
        assert_eq!(given, [(second.range, LIFETIME), (first.range, 0)]);
    }
}
