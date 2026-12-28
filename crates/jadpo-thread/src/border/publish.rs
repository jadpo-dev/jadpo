//! The advertising proxy (chunk MT18): what a Thread network's devices
//! registered with Jadpo, said over mDNS on the home's network, where phones
//! and other controllers look for them
//! (draft-ietf-dnssd-advertising-proxy).
//!
//! A [`Publisher`] is one link's, with no socket and no clock of its own: it
//! is told which devices there are ([`Publisher::devices`]) and what was
//! [heard](Publisher::heard), and [`Publisher::poll`] gives what is to be
//! sent by then.
//!
//! - **What is said is little.** Matter's two services alone, each by the
//!   names Matter makes of digits, at the addresses in the Thread network's
//!   own range. So no device can say it is a printer, or this machine.
//! - **A name is asked for before it is said** (RFC 6762, section 8), and one
//!   that anything on the link answers to is left to it. A Matter name is
//!   made of who the device is, so another would find nobody: Jadpo never
//!   takes one in its place.
//! - **The newest word on a device wins.** Another border router that asks
//!   for a name Jadpo says has the device now, so Jadpo falls silent, and
//!   asks for the name again only once the device registers with it again, or
//!   nobody answers to it any more. The draft has border routers say how old
//!   their word is, in an option that has no number yet.
//! - **Nothing outlasts its lease**, nor by [`TTL`] a Jadpo that is killed.
//! - **It is no amplifier.** Answers go to the link's group, each at most
//!   once a second. Only a resolver that isn't mDNS's is answered by itself,
//!   on the link. All of it together is held to a few packets a second,
//!   whatever is asked and however the devices change.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::hash::{BuildHasher as _, RandomState};
use std::net::{Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};

use domain::base::iana::Rtype;
use domain::rdata::Txt;

use super::announce::LOST;
use super::mdns::{self, Data, Heard, Key, Name, Question, Record, Said};
use super::nd::Prefix;
use crate::srp::{ADDRESSES_MAX, Kind, Registered, TEXT_MAX};

/// How many seconds what is said lasts, unless it is said again or its
/// lease ends sooner: what mDNS gives a host's own records, here for all of
/// them, so that a device goes as soon as its border router does.
pub const TTL: u32 = 120;

/// As long as a resolver that isn't mDNS's may keep it (section 6.7).
pub const LEGACY_TTL: u32 = 10;

/// The most services published. A home's hundred devices, on five apps'
/// fabrics each, are as many.
pub const SERVICES: usize = 512;

/// The most packets to the link's group, and of answers to one asker: so
/// many at once, and then one each [`EVERY`].
pub const AT_ONCE: u32 = 40;
pub const REPLIES_AT_ONCE: u32 = 10;
pub const EVERY: Duration = Duration::from_millis(100);

/// The least time between two of the same record to the group (section 6).
const APART: Duration = Duration::from_secs(1);

/// How a name is asked for: so many times, so far apart, the first at
/// random within that (section 8.1).
const PROBES: u8 = 3;
const PROBING: Duration = Duration::from_millis(250);

/// How long one that asks for the same name at the same time waits, when the
/// other's word comes first (section 8.2).
const DEFERS: Duration = Duration::from_secs(1);

/// How many times something new is said.
const TIMES: u8 = 2;

/// How many times something gone is.
const GOODBYES: u8 = 2;
const LEAVING_MAX: usize = 4 * SERVICES;

/// The most messages that take back everything at the end.
const GOODBYES_MOST: usize = 64;

/// How long an answer others may give too waits, at random (section 6), and
/// one to an asker that says more of what it knows (section 7.2).
const SHARED: (Duration, Duration) = (Duration::from_millis(20), Duration::from_millis(120));
const MORE: (Duration, Duration) = (Duration::from_millis(400), Duration::from_millis(500));

/// How long after a name was lost it is looked at whether anyone answers to
/// it still: this at first, and twice as long each time one does.
const LOOKS: Duration = Duration::from_secs(60);
const LOOKS_MOST: Duration = Duration::from_secs(3600);
/// How often that is asked, and how long after the last time silence is
/// taken for none.
const ASKS: u8 = 2;
const SILENCE: Duration = Duration::from_secs(2);

/// How long after one conflict over a name another loses it.
const UPSET: Duration = Duration::from_secs(60);

/// How often one device's changes are taken: so many at once, and then one
/// each ten seconds.
const CHANGES: u32 = 6;
const CHANGING: Duration = Duration::from_secs(10);

/// The least time between two looks at what is registered.
pub const SETTLING: Duration = Duration::from_millis(200);

/// How long a message sent is known for its own, which the machine gives
/// every program on it that listens.
const ECHOES: Duration = Duration::from_secs(5);
const ECHOES_MAX: usize = 256;

/// The most answers to one asker waiting to be sent.
const REPLIES: usize = 8;

/// Where a message came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// This machine: Jadpo itself, or another program on it.
    Here,
    /// Another on the link.
    Link,
    /// An address that is none of the link's.
    Beyond,
}

/// Whom a message is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// Everyone on the link: mDNS's group.
    Everyone,
    One(SocketAddr),
}

/// What is to be sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sending {
    pub to: To,
    pub message: Vec<u8>,
}

/// How many devices are published.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub devices: usize,
    /// Those with a name something else on the link answers to.
    pub elsewhere: usize,
}

/// So many at once, and then one each `every`.
#[derive(Clone, Copy, Debug)]
struct Room {
    most: u32,
    every: Duration,
    /// When it would be full again.
    full: Instant,
}

impl Room {
    fn new(most: u32, every: Duration, now: Instant) -> Room {
        Room {
            most,
            every,
            full: now,
        }
    }

    /// When there is room for the next.
    fn next(&self) -> Instant {
        let all_but_one = self.every * self.most.saturating_sub(1);
        self.full.checked_sub(all_but_one).unwrap_or(self.full)
    }

    fn take(&mut self, now: Instant) -> bool {
        let is_room = self.next() <= now;
        if is_room {
            self.full = self.full.max(now) + self.every;
        }
        is_room
    }
}

/// A name on the link, and whether Jadpo may say anything of it.
#[derive(Clone, Copy, Debug)]
struct Claim {
    state: State,
    /// When something last said otherwise of it.
    upset: Option<Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// It is being asked for, and was so many times.
    Probing { sent: u8, next: Instant },
    /// It is Jadpo's to say.
    Won,
    /// Something else answers to it, or is about to: whether it does still
    /// is asked at `next`, and was so many times.
    Lost {
        asked: u8,
        next: Instant,
        wait: Duration,
    },
}

impl Claim {
    fn new(begins: Instant) -> Claim {
        Claim {
            state: State::Probing {
                sent: 0,
                next: begins,
            },
            upset: None,
        }
    }

    fn is_won(&self) -> bool {
        self.state == State::Won
    }

    fn is_lost(&self) -> bool {
        matches!(self.state, State::Lost { .. })
    }

    fn again(&mut self, begins: Instant) {
        self.state = Claim::new(begins).state;
    }

    fn lose(&mut self, now: Instant) {
        self.state = State::Lost {
            asked: 0,
            next: now + LOOKS,
            wait: LOOKS,
        };
    }

    fn next(&self) -> Option<Instant> {
        match self.state {
            State::Probing { next, .. } | State::Lost { next, .. } => Some(next),
            State::Won => None,
        }
    }
}

/// A device of the Thread network's, by its host's name.
#[derive(Debug)]
struct Device {
    name: Name,
    /// None once it has nothing registered.
    addresses: Vec<Ipv6Addr>,
    until: Instant,
    claim: Claim,
    services: Vec<Service>,
    changes: Room,
}

#[derive(Debug)]
struct Service {
    name: Name,
    is: Is,
    until: Instant,
    claim: Claim,
}

/// What a service is, but for how long.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Is {
    kind: Kind,
    port: u16,
    text: Vec<u8>,
    subtypes: Vec<String>,
}

/// A device as it is to be.
struct Wanted {
    name: Name,
    addresses: Vec<Ipv6Addr>,
    services: Vec<(Name, Is, Instant)>,
}

impl Device {
    /// Whether it is as it is to be, but for how long.
    fn is(&self, to_be: &Wanted) -> bool {
        let same = |(name, is, _): &(Name, Is, Instant)| {
            let known = self.services.iter().find(|known| known.name == *name);
            known.is_some_and(|known| known.is == *is)
        };
        self.addresses == to_be.addresses && to_be.services.iter().all(same)
    }

    fn changed(&mut self, to_be: Wanted, begins: Instant) {
        if self.services.is_empty() {
            self.claim.again(begins);
        }
        self.addresses = to_be.addresses;
        for (name, is, until) in to_be.services {
            let mut known = self.services.iter_mut();
            if let Some(known) = known.find(|known| known.name == name) {
                (known.is, known.until) = (is, until);
            } else {
                self.services.push(Service {
                    claim: Claim::new(begins),
                    name,
                    is,
                    until,
                });
            }
        }
        self.lasts();
    }

    /// Notes how long it is registered for now, and whether that is longer.
    fn lasts_longer(&mut self, to_be: &Wanted) -> bool {
        let mut lasts_longer = false;
        for service in &mut self.services {
            let mut there = to_be.services.iter();
            if let Some((.., until)) = there.find(|(name, ..)| *name == service.name) {
                lasts_longer |= *until > service.until;
                service.until = *until;
            }
        }
        self.lasts();
        lasts_longer
    }

    /// Asks again for the names that were lost.
    fn returns(&mut self, begins: Instant) {
        let services = self.services.iter_mut().map(|service| &mut service.claim);
        for claim in services.chain([&mut self.claim]) {
            if claim.is_lost() {
                claim.again(begins);
            }
        }
    }

    fn is_lost(&self) -> bool {
        let mut services = self.services.iter();
        self.claim.is_lost() || services.any(|service| service.claim.is_lost())
    }

    fn lasts(&mut self) {
        let last = self.services.iter().map(|service| service.until).max();
        self.until = last.unwrap_or(self.until);
    }
}

/// Records said together: those of one name and kind, which only Jadpo says,
/// or one of a name others say things of too.
#[derive(Debug)]
struct Set {
    records: Vec<Record>,
    /// The device or service it is of, none for the types there are.
    of: Option<Name>,
    until: Instant,
    /// When it is said next, for whom alone if anyone, and how many times
    /// more it is said by itself.
    due: Option<Instant>,
    alone: Option<SocketAddr>,
    announced: u8,
    said: Option<Instant>,
}

impl Set {
    fn owner(&self) -> Option<&Name> {
        self.records.first().map(|record| &record.owner)
    }

    fn kind(&self) -> Option<Rtype> {
        self.records.first().map(|record| record.data.kind())
    }

    fn is_shared(&self) -> bool {
        self.kind() == Some(Rtype::PTR)
    }

    /// Whether `other` takes its place.
    fn is_same(&self, other: &Set) -> bool {
        self.owner() == other.owner()
            && self.kind() == other.kind()
            && (!self.is_shared() || self.records == other.records)
    }

    fn ttl(&self, now: Instant) -> u32 {
        ttl(self.until, now)
    }

    /// Has it said at `at`, or as soon after as it may be.
    fn say(&mut self, at: Instant, alone: Option<SocketAddr>) {
        let at = self.said.map_or(at, |said| at.max(said + APART));
        self.alone = match self.due {
            // One that knows it already doesn't speak for another.
            Some(_) if self.alone != alone => None,
            _ => alone,
        };
        self.due = Some(self.due.map_or(at, |due| due.min(at)));
    }

    /// Notes that everyone was told.
    fn told(&mut self, now: Instant) {
        self.said = Some(now);
        self.alone = None;
        self.announced = self.announced.saturating_sub(1);
        self.due = (self.announced > 0).then(|| now + APART);
    }

    /// Notes that everyone was told, beside something else: which answers
    /// whoever asked, but announces nothing (section 8.3).
    fn said_beside(&mut self, now: Instant) {
        self.said = Some(now);
        if self.announced > 0 {
            self.due = self.due.map(|due| due.max(now + APART));
        } else {
            (self.due, self.alone) = (None, None);
        }
    }
}

fn ttl(until: Instant, now: Instant) -> u32 {
    let left = until.saturating_duration_since(now).as_secs();
    u32::try_from(left).unwrap_or(TTL).clamp(1, TTL)
}

/// A record that is gone, until everyone was told.
#[derive(Debug)]
struct Leaving {
    record: Record,
    told: u8,
    next: Instant,
}

/// One link's.
#[derive(Debug)]
pub struct Publisher {
    /// This machine's own name, which is no device's.
    machine: String,
    /// The Thread network's range, while there is one, and the services
    /// registered.
    range: Option<Prefix>,
    /// Jadpo's own address there.
    own: Option<Ipv6Addr>,
    /// When the radio is taken for gone, while it is lost.
    gone: Option<Instant>,
    registered: Vec<Registered>,
    devices: Vec<Device>,
    /// Where each name claimed is among them: a device, and which service of
    /// its when it isn't the host's own.
    names: HashMap<Name, (usize, Option<usize>)>,
    /// When what is registered was last looked at, and is next, if it is to
    /// be.
    settled: Option<Instant>,
    settles: Option<Instant>,
    sets: Vec<Set>,
    /// Where each name's are among them.
    index: HashMap<Name, Vec<usize>>,
    /// And each record.
    records: HashMap<Key, usize>,
    leaving: Vec<Leaving>,
    /// When each record was said to everyone, for as long as it can't be
    /// again.
    said: HashMap<Key, Instant>,
    replies: VecDeque<Sending>,
    room: Room,
    reply_room: Room,
    echoes: VecDeque<(Instant, u64)>,
    hashes: RandomState,
    random: u64,
}

impl Publisher {
    /// For a link of the machine named `machine`; `seed` is random, so no
    /// two machines keep step.
    pub fn new(machine: &str, seed: u64, now: Instant) -> Publisher {
        let own = machine.split('.').next().unwrap_or_default();
        Publisher {
            machine: own.to_string(),
            range: None,
            own: None,
            gone: None,
            registered: Vec::new(),
            devices: Vec::new(),
            names: HashMap::new(),
            settled: None,
            settles: None,
            sets: Vec::new(),
            index: HashMap::new(),
            records: HashMap::new(),
            leaving: Vec::new(),
            said: HashMap::new(),
            replies: VecDeque::new(),
            room: Room::new(AT_ONCE, EVERY, now),
            reply_room: Room::new(REPLIES_AT_ONCE, EVERY, now),
            echoes: VecDeque::new(),
            hashes: RandomState::new(),
            random: seed,
        }
    }

    /// The services registered are `registered`, and those at an address in
    /// `range`, the Thread network's, are published, but at `own`, which is
    /// Jadpo's there.
    pub fn devices(
        &mut self,
        (range, own): (Prefix, Option<Ipv6Addr>),
        registered: &[Registered],
        now: Instant,
    ) {
        (self.range, self.own, self.gone) = (Some(range), own, None);
        // Each device's first service comes before any's second, so one
        // with many leaves room for the rest.
        let mut turns: HashMap<Option<&str>, usize> = HashMap::new();
        let all = registered.iter();
        let all = all.filter(|one| is_matters(one, &self.machine));
        let mut shared: Vec<(usize, &Registered)> = all
            .map(|one| {
                let turn = turns.entry(one.host.as_deref()).or_default();
                *turn += 1;
                (*turn, one)
            })
            .collect();
        shared.sort_by_key(|(turn, _)| *turn);
        shared.truncate(SERVICES);
        self.registered = shared.into_iter().map(|(_, one)| one.clone()).collect();
        let soonest = self.settled.map_or(now, |last| now.max(last + SETTLING));
        self.settles = Some(soonest);
    }

    /// The radio is on no network. What is published stays for a while, as
    /// what is announced of the network does, since it may be back.
    pub fn lost(&mut self, now: Instant) {
        if self.range.is_some() {
            self.gone.get_or_insert(now + LOST);
        }
    }

    /// Whether nothing is said, nor to be said.
    pub fn is_idle(&self) -> bool {
        self.devices.is_empty() && self.leaving.is_empty() && self.settles.is_none()
    }

    /// How many devices are published now.
    pub fn count(&self) -> Count {
        let mut count = Count::default();
        for device in &self.devices {
            let won = |service: &Service| device.claim.is_won() && service.claim.is_won();
            let lost = |service: &Service| device.claim.is_lost() || service.claim.is_lost();
            count.devices += usize::from(device.services.iter().any(won));
            count.elsewhere += usize::from(device.services.iter().any(lost));
        }
        count
    }

    /// What came to the link's group from `from`, which is at `place`.
    pub fn heard(&mut self, from: SocketAddr, place: Place, message: &[u8], now: Instant) {
        if place == Place::Here && self.is_echo(message) {
            return;
        }
        match mdns::read(message) {
            // Anything else that sends is no mDNS (section 6).
            Some(Said::Answers(answers)) if from.port() == mdns::PORT => {
                self.answered(&answers, now);
            }
            Some(Said::Asks {
                id,
                questions,
                known,
                more,
                claims,
            }) => {
                if from.port() != mdns::PORT {
                    if place != Place::Beyond {
                        self.reply(from, id, &questions, now);
                    }
                    return;
                }
                self.claimed(&claims, now);
                let known = self.known(&known, now);
                if questions.is_empty() {
                    self.knows(from, &known);
                } else {
                    self.asked(from, &questions, &known, more, now);
                }
            }
            _ => {}
        }
    }

    fn is_echo(&self, message: &[u8]) -> bool {
        let hash = self.hashes.hash_one(message);
        self.echoes.iter().any(|(_, own)| *own == hash)
    }

    /// Something else is about to say `claims`: a name that is Jadpo's goes
    /// to it, and of one both ask for, the one that says the later thing
    /// goes on, as do two that say the same (section 8.2).
    fn claimed(&mut self, claims: &[Heard], now: Instant) {
        let mut theirs: HashMap<&Name, Vec<(u16, &[u8])>> = HashMap::new();
        for heard in claims {
            if self.names.contains_key(&heard.owner) {
                let said = (heard.kind.to_int(), &heard.data[..]);
                theirs.entry(&heard.owner).or_default().push(said);
            }
        }
        let mut lost = false;
        for (name, mut theirs) in theirs {
            theirs.sort_unstable();
            let ours = self.proposed(name);
            let Some(claim) = self.claim(name) else {
                continue;
            };
            match claim.state {
                State::Won => {
                    claim.lose(now);
                    lost = true;
                }
                State::Probing { .. } => {
                    let mut ours: Vec<(u16, Vec<u8>)> = ours
                        .iter()
                        .map(|data| (data.kind().to_int(), data.bytes()))
                        .collect();
                    ours.sort_unstable();
                    let ours = ours.iter().map(|(kind, data)| (*kind, &data[..]));
                    if ours.lt(theirs) {
                        claim.again(now + DEFERS);
                    }
                }
                State::Lost { .. } => {}
            }
        }
        if lost {
            self.show(now);
        }
    }

    /// Something else said `answers`.
    fn answered(&mut self, answers: &[Heard], now: Instant) {
        // One message is one word on a name, however many records it has.
        let mut upset: Vec<&Name> = Vec::new();
        for heard in answers {
            let own = self.records.get(&heard.key()).copied();
            // Said to be going, or soon gone, what stays is said again
            // (sections 6.6 and 10.1).
            if let Some(set) = own.and_then(|at| self.sets.get_mut(at))
                && heard.ttl < set.ttl(now) / 2
            {
                set.announced = set.announced.max(1);
                set.say(now, None);
            }
            if !self.names.contains_key(&heard.owner) || upset.contains(&&heard.owner) {
                continue;
            }
            // It is no other word if it is the same, or of a kind that Jadpo
            // says nothing of; but of a name that isn't Jadpo's yet, any is.
            let is_won = self.claim(&heard.owner).is_some_and(|claim| claim.is_won());
            let agrees = is_won && (own.is_some() || !self.says_a(&heard.owner, heard.kind));
            let gone = heard.ttl == 0;
            let Some(claim) = self.claim(&heard.owner) else {
                continue;
            };
            match &mut claim.state {
                // What was said before it is asked for is no answer.
                State::Probing { sent: 0, .. } => {}
                // Nor may the first be, but on its way already from whoever
                // gives the name up; and two that say the same name may be
                // on two links that were then joined (section 9). So it is
                // asked for again, once.
                state @ (State::Probing { .. } | State::Won) if !gone && !agrees => {
                    let wait = if *state == State::Won {
                        Duration::ZERO
                    } else {
                        DEFERS
                    };
                    let before = claim.upset.replace(now);
                    if before.is_none_or(|upset| now >= upset + UPSET) {
                        claim.again(now + wait);
                    } else {
                        claim.lose(now);
                    }
                    upset.push(&heard.owner);
                }
                // What it was lost to is there still, or going.
                State::Lost { asked, next, wait } => {
                    if gone {
                        (*asked, *next) = (0, now + APART);
                    } else if *asked > 0 {
                        *wait = (*wait * 2).min(LOOKS_MOST);
                        (*asked, *next) = (0, now + *wait);
                    }
                }
                _ => {}
            }
        }
        if !upset.is_empty() {
            self.show(now);
        }
    }

    /// Whether Jadpo says anything of this kind of `name`.
    fn says_a(&self, name: &Name, kind: Rtype) -> bool {
        let sets = self.index.get(name).into_iter().flatten();
        let mut kinds = sets.filter_map(|at| self.sets.get(*at)?.kind());
        kind != Rtype::NSEC && kinds.any(|own| own == kind)
    }

    fn claim(&mut self, name: &Name) -> Option<&mut Claim> {
        let (device, service) = *self.names.get(name)?;
        let device = self.devices.get_mut(device)?;
        match service {
            None => Some(&mut device.claim),
            Some(service) => Some(&mut device.services.get_mut(service)?.claim),
        }
    }

    /// Whether a name that is claimed may be something else's now, as those
    /// of one device go together.
    fn is_anothers(&self, name: &Name) -> bool {
        let Some((at, service)) = self.names.get(name) else {
            return false;
        };
        self.devices.get(*at).is_some_and(|device| {
            let services = &device.services;
            let own = service.map_or(Some(&device.claim), |at| {
                services.get(at).map(|service| &service.claim)
            });
            own.is_some_and(|own| !own.is_won()) || device.is_lost()
        })
    }

    /// What is to be said of a name that is claimed.
    fn proposed(&self, name: &Name) -> Vec<Data> {
        let at = self.names.get(name);
        let Some((device, service)) =
            at.and_then(|(device, service)| Some((self.devices.get(*device)?, service)))
        else {
            return Vec::new();
        };
        match service {
            None => {
                let addresses = device.addresses.iter();
                addresses.copied().map(Data::Address).collect()
            }
            Some(service) => device.services.get(*service).map_or(Vec::new(), |one| {
                vec![one.is.place(&device.name), Data::Text(one.is.text.clone())]
            }),
        }
    }

    /// Every name claimed: a host's while it has services.
    fn claims(&self) -> impl Iterator<Item = (&Name, &Claim)> {
        self.devices.iter().flat_map(|device| {
            let own = (!device.services.is_empty()).then_some((&device.name, &device.claim));
            let services = device.services.iter();
            own.into_iter()
                .chain(services.map(|service| (&service.name, &service.claim)))
        })
    }

    fn claims_mut(&mut self) -> impl Iterator<Item = (&Name, &mut Claim)> {
        self.devices.iter_mut().flat_map(|device| {
            let is_there = !device.services.is_empty();
            let own = is_there.then_some((&device.name, &mut device.claim));
            let services = device.services.iter_mut();
            own.into_iter()
                .chain(services.map(|service| (&service.name, &mut service.claim)))
        })
    }

    /// The sets that answer `question`.
    fn answers(&self, question: &Question) -> Vec<usize> {
        let of = |kind: Option<Rtype>| {
            let sets = self.index.get(&question.name).into_iter().flatten();
            let is_kind = move |at: &&usize| {
                let own = self.sets.get(**at).and_then(Set::kind);
                own.is_some_and(|own| match kind {
                    Some(kind) => own == kind,
                    None => own != Rtype::NSEC,
                })
            };
            sets.filter(is_kind).copied().collect::<Vec<usize>>()
        };
        let found = match question.kind {
            Rtype::ANY => of(None),
            kind => of(Some(kind)),
        };
        // That a name of Jadpo's has none of the kind is said too, or it
        // would be asked for again and again (section 6.1).
        if found.is_empty() {
            of(Some(Rtype::NSEC))
        } else {
            found
        }
    }

    fn asked(
        &mut self,
        from: SocketAddr,
        questions: &[Question],
        known: &HashSet<usize>,
        more: bool,
        now: Instant,
    ) {
        let (shared, later) = (self.between(SHARED), self.between(MORE));
        for question in questions {
            for at in self.answers(question) {
                if known.contains(&at) {
                    continue;
                }
                let Some(set) = self.sets.get_mut(at) else {
                    continue;
                };
                let wait = match (more, set.is_shared()) {
                    (true, _) => later,
                    (false, true) => shared,
                    (false, false) => Duration::ZERO,
                };
                set.say(now + wait, Some(from));
            }
        }
    }

    /// The sets that an asker who knows `known` has all of, for long enough
    /// yet (section 7.1).
    fn known(&self, known: &[Heard], now: Instant) -> HashSet<usize> {
        let mut have: HashMap<usize, HashSet<Key>> = HashMap::new();
        for heard in known {
            let key = heard.key();
            if let Some(at) = self.records.get(&key)
                && let Some(set) = self.sets.get(*at)
                && heard.ttl >= set.ttl(now) / 2
            {
                have.entry(*at).or_default().insert(key);
            }
        }
        have.retain(|at, have| {
            let set = self.sets.get(*at);
            set.is_some_and(|set| set.records.len() == have.len())
        });
        have.into_keys().collect()
    }

    /// The rest of what `from` knows, so that it isn't told.
    fn knows(&mut self, from: SocketAddr, known: &HashSet<usize>) {
        for at in known {
            if let Some(set) = self.sets.get_mut(*at)
                && set.alone == Some(from)
                && set.announced == 0
            {
                (set.due, set.alone) = (None, None);
            }
        }
    }

    /// Answers a resolver that isn't mDNS's.
    fn reply(&mut self, to: SocketAddr, id: u16, questions: &[Question], now: Instant) {
        // Looked at first, so that a flood costs nothing but its reading.
        if self.replies.len() >= REPLIES || self.reply_room.next() > now {
            return;
        }
        let mut found: Vec<usize> = Vec::new();
        for question in questions {
            for at in self.answers(question) {
                if !found.contains(&at) {
                    found.push(at);
                }
            }
        }
        if found.is_empty() || !self.reply_room.take(now) {
            return;
        }
        let beside = self.beside(&found, now, false);
        let ttl = |set: &Set| set.ttl(now).min(LEGACY_TTL);
        let groups = |all: &[usize]| -> Vec<(&[Record], u32)> {
            let sets = all.iter().filter_map(|at| self.sets.get(*at));
            sets.map(|set| (&set.records[..], ttl(set))).collect()
        };
        let message = mdns::reply(id, questions, &groups(&found), &groups(&beside));
        if let Some(message) = message {
            let to = To::One(to);
            self.replies.push_back(Sending { to, message });
        }
    }

    /// What whoever is told `sets` asks next: a service's place, text and
    /// host, and a host's addresses. With `apart`, but for what everyone was
    /// told a moment ago.
    fn beside(&self, sets: &[usize], now: Instant, apart: bool) -> Vec<usize> {
        let mut all = sets.to_vec();
        // What is added is looked at in its turn: no further than from a
        // service to its host.
        let mut at = 0;
        while let Some(set) = all.get(at).and_then(|at| self.sets.get(*at)) {
            at += 1;
            let name = match set.records.first().map(|record| &record.data) {
                Some(Data::Named(name)) => name,
                Some(Data::Place { host, .. }) => host,
                _ => continue,
            };
            for next in self.index.get(name).into_iter().flatten() {
                let is_new = !all.contains(next);
                let may = self.sets.get(*next).is_some_and(|set| {
                    !set.is_shared() && (!apart || set.said.is_none_or(|said| now >= said + APART))
                });
                if is_new && may {
                    all.push(*next);
                }
            }
            // A packet holds no more.
            if all.len() > sets.len() + 64 {
                break;
            }
        }
        all.split_off(sets.len().min(all.len()))
    }

    /// What is to be sent by `now`, one message each time it is asked.
    pub fn poll(&mut self, now: Instant) -> Option<Sending> {
        self.echoes.retain(|(sent, _)| now < *sent + ECHOES);
        if self.gone.is_some_and(|gone| now >= gone) {
            (self.range, self.gone) = (None, None);
            self.settles = Some(now);
        }
        if self.settles.is_some_and(|settles| now >= settles) {
            self.settle(now);
        }
        self.win(now);
        if let Some(reply) = self.replies.pop_front() {
            return Some(reply);
        }
        if self.room.next() > now {
            return None;
        }
        let message = self
            .probes(now)
            .or_else(|| self.looks(now))
            .or_else(|| self.goodbyes(now))
            .or_else(|| self.says(now))?;
        self.room.take(now);
        if self.echoes.len() >= ECHOES_MAX {
            self.echoes.pop_front();
        }
        self.echoes
            .push_back((now, self.hashes.hash_one(&message[..])));
        Some(Sending {
            to: To::Everyone,
            message,
        })
    }

    /// When there is something to be sent or done next, if nothing is heard.
    pub fn next(&self) -> Option<Instant> {
        let claims = self.claims().filter_map(|(_, claim)| claim.next());
        // One asked for as often as it is needs no room to be won.
        let won = self.claims().filter_map(|(_, claim)| match claim.state {
            State::Probing { sent: PROBES, next } => Some(next),
            _ => None,
        });
        let sets = self.sets.iter().filter_map(|set| set.due);
        let leaving = self.leaving.iter().map(|one| one.next);
        let sent = claims.chain(sets).chain(leaving).min();
        let sent = sent.map(|sent| sent.max(self.room.next()));
        let settles = self.settles.into_iter().chain(self.gone);
        sent.into_iter().chain(won).chain(settles).min()
    }

    /// Brings the devices up to what is registered, as far as each may
    /// change again already. What is gone goes at once.
    fn settle(&mut self, now: Instant) {
        self.settled = Some(now);
        let mut wanted = self.wanted(now);
        // Together, so they fit fewer packets.
        let begins = now + self.jitter(PROBING);
        let mut wakes: Vec<Instant> = Vec::new();
        for device in &mut self.devices {
            let Some(to_be) = wanted.remove(&device.name) else {
                device.services.clear();
                continue;
            };
            device.services.retain(|known| {
                let mut there = to_be.services.iter();
                there.any(|(name, ..)| *name == known.name)
            });
            let changes = !device.is(&to_be);
            // One that says again that it is here says so after whoever has
            // its names.
            let returns = (device.lasts_longer(&to_be) || changes) && device.is_lost();
            if !changes && !returns {
                continue;
            }
            if !device.changes.take(now) {
                wakes.extend(changes.then(|| device.changes.next()));
                continue;
            }
            if returns {
                device.returns(begins);
            }
            if changes {
                device.changed(to_be, begins);
            }
        }
        for new in wanted.into_values() {
            let mut device = Device {
                name: new.name.clone(),
                addresses: Vec::new(),
                until: now,
                claim: Claim::new(begins),
                services: Vec::new(),
                changes: Room::new(CHANGES, CHANGING, now),
            };
            device.changes.take(now);
            device.changed(new, begins);
            self.devices.push(device);
        }
        // One that is gone is remembered while it could change too soon.
        self.devices.retain(|device| {
            let forgets = Some(device.changes.full).filter(|full| *full > now);
            let is_gone = device.services.is_empty();
            wakes.extend(forgets.filter(|_| is_gone));
            !is_gone || forgets.is_some()
        });
        let services = self.devices.iter().flat_map(|device| &device.services);
        wakes.extend(services.map(|service| service.until));
        // None is left whose lease is over.
        self.settles = wakes.into_iter().min();
        self.names.clear();
        for (at, device) in self.devices.iter().enumerate() {
            if !device.services.is_empty() {
                self.names.insert(device.name.clone(), (at, None));
            }
            for (service, one) in device.services.iter().enumerate() {
                self.names.insert(one.name.clone(), (at, Some(service)));
            }
        }
        self.show(now);
    }

    /// The devices to be published, by their names.
    fn wanted(&self, now: Instant) -> BTreeMap<Name, Wanted> {
        let mut wanted: BTreeMap<Name, Wanted> = BTreeMap::new();
        let Some(range) = self.range else {
            return wanted;
        };
        for one in self.registered.iter().filter(|one| one.until > now) {
            let mut addresses: Vec<Ipv6Addr> = one.addresses.clone();
            addresses.retain(|address| Prefix::of(*address) == range && Some(*address) != self.own);
            addresses.truncate(ADDRESSES_MAX);
            addresses.sort_unstable();
            addresses.dedup();
            let host = one.host.as_deref().and_then(|host| name(&[host]));
            let [kind, over] = one.kind.labels();
            let instance = name(&[&one.instance, kind, over]);
            let (Some(host), Some(instance), false) = (host, instance, addresses.is_empty()) else {
                continue;
            };
            let device = wanted.entry(host.clone()).or_insert_with(|| Wanted {
                name: host,
                addresses,
                services: Vec::new(),
            });
            if device.services.iter().any(|(known, ..)| *known == instance) {
                continue;
            }
            let is = Is {
                kind: one.kind,
                port: one.port,
                // Nothing said is said as one empty string.
                text: if one.text.is_empty() {
                    vec![0]
                } else {
                    one.text.clone()
                },
                subtypes: one.subtypes.clone(),
            };
            device.services.push((instance, is, one.until));
        }
        wanted
    }

    /// Takes the names nobody else answered to.
    fn win(&mut self, now: Instant) {
        let mut won = false;
        for (_, claim) in self.claims_mut() {
            if let State::Probing { sent: PROBES, next } = claim.state
                && next <= now
            {
                claim.state = State::Won;
                won = true;
            }
        }
        if won {
            self.show(now);
        }
    }

    /// What is said now: of each service won, on a host that is.
    fn to_show(&self) -> Vec<Set> {
        let set = |records: Vec<Record>, of: &Name, until: Instant| Set {
            records,
            of: Some(of.clone()),
            until,
            due: None,
            alone: None,
            announced: 0,
            said: None,
        };
        let one = |owner: &Name, data: Data| {
            vec![Record {
                owner: owner.clone(),
                data,
            }]
        };
        let mut sets: Vec<Set> = Vec::new();
        let mut kinds: Vec<(Kind, Instant)> = Vec::new();
        for device in self.devices.iter().filter(|device| device.claim.is_won()) {
            let mut any = false;
            for service in device.services.iter().filter(|one| one.claim.is_won()) {
                let (name, is, until) = (&service.name, &service.is, service.until);
                any = true;
                match kinds.iter_mut().find(|(kind, _)| *kind == is.kind) {
                    Some((_, last)) => *last = until.max(*last),
                    None => kinds.push((is.kind, until)),
                }
                let named = || Data::Named(name.clone());
                let of = is.types().into_iter();
                sets.extend(of.map(|of| set(one(&of, named()), name, until)));
                sets.push(set(one(name, is.place(&device.name)), name, until));
                sets.push(set(one(name, Data::Text(is.text.clone())), name, until));
                let only = Data::Only(vec![Rtype::TXT, Rtype::SRV]);
                sets.push(set(one(name, only), name, until));
            }
            if any {
                let (name, until) = (&device.name, device.until);
                let addresses = device.addresses.iter();
                let addresses = addresses.flat_map(|at| one(name, Data::Address(*at)));
                sets.push(set(addresses.collect(), name, until));
                let only = Data::Only(vec![Rtype::AAAA]);
                sets.push(set(one(name, only), name, until));
            }
        }
        // The types there are (RFC 6763, section 9).
        for (kind, until) in kinds {
            let [kind, over] = kind.labels();
            if let (Some(types), Some(of)) =
                (name(&["_services", "_dns-sd", "_udp"]), name(&[kind, over]))
            {
                let mut types = set(one(&types, Data::Named(of)), &types, until);
                types.of = None;
                sets.push(types);
            }
        }
        sets
    }

    /// Has what is said now be what it should, each set that is new or
    /// changed to be announced, and each that is gone taken back.
    fn show(&mut self, now: Instant) {
        let mut before = std::mem::take(&mut self.sets);
        let key = |set: &Set| {
            let owner = set.owner().cloned().zip(set.kind());
            owner.map(|(owner, kind)| (owner, kind, set.of.clone()))
        };
        let mut places: HashMap<_, Vec<usize>> = HashMap::new();
        for (at, set) in before.iter().enumerate() {
            places.entry(key(set)).or_default().push(at);
        }
        let mut kept = vec![false; before.len()];
        let mut sets = self.to_show();
        for set in &mut sets {
            let known = places.get(&key(set)).into_iter().flatten();
            let known = known
                .copied()
                .find(|at| before.get(*at).is_some_and(|old| old.is_same(set)));
            let old = known.and_then(|at| {
                if let Some(kept) = kept.get_mut(at) {
                    *kept = true;
                }
                before.get(at)
            });
            match old {
                Some(old) if old.records == set.records => {
                    (set.due, set.alone) = (old.due, old.alone);
                    (set.announced, set.said) = (old.announced, old.said);
                }
                // The types there are aren't one device's news.
                _ if set.of.is_none() => {}
                _ => {
                    // Some of it may have been said a moment ago, before
                    // it changed or was given up.
                    let said = set.records.iter();
                    let said = said.filter_map(|record| self.said.get(&record.key()));
                    set.said = said.max().copied();
                    set.announced = TIMES;
                    set.say(now, None);
                    self.leaving
                        .retain(|gone| !set.records.contains(&gone.record));
                }
            }
        }
        let mut kept = kept.into_iter();
        before.retain(|_| !kept.next().unwrap_or(true));
        for gone in before {
            // Another device may be of the type, and whoever has the name of
            // one now says what is true of it.
            let Some(of) = gone.of.as_ref() else {
                continue;
            };
            if self.is_anothers(of) || gone.kind() == Some(Rtype::NSEC) {
                continue;
            }
            for record in gone.records {
                if self.leaving.len() < LEAVING_MAX {
                    self.leaving.push(Leaving {
                        record,
                        told: 0,
                        next: now,
                    });
                }
            }
        }
        self.index.clear();
        self.records.clear();
        for (at, set) in sets.iter().enumerate() {
            let records = set.records.iter();
            self.records
                .extend(records.map(|record| (record.key(), at)));
            if let Some(owner) = set.owner() {
                self.index.entry(owner.clone()).or_default().push(at);
            }
        }
        self.sets = sets;
    }

    /// Asks for the names to be asked for now, as many as fit.
    fn probes(&mut self, now: Instant) -> Option<Vec<u8>> {
        let is_due = |claim: &Claim| match claim.state {
            State::Probing { sent, next } => sent < PROBES && next <= now,
            _ => false,
        };
        // More than a packet holds.
        let due = self.claims().filter(|(_, claim)| is_due(claim)).take(16);
        let mut due: Vec<(Name, Vec<Record>)> = due
            .map(|(name, _)| {
                let record = |data| Record {
                    owner: name.clone(),
                    data,
                };
                let all = self.proposed(name).into_iter().map(record);
                (name.clone(), all.collect())
            })
            .collect();
        let message = loop {
            if due.is_empty() {
                return None;
            }
            if let Some(message) = mdns::probe(&due, TTL) {
                break message;
            }
            due.pop();
        };
        for (name, _) in &due {
            if let Some(claim) = self.claim(name)
                && let State::Probing { sent, next } = &mut claim.state
            {
                (*sent, *next) = (*sent + 1, now + PROBING);
            }
        }
        Some(message)
    }

    /// Asks whether anyone answers still to the names that were lost, and
    /// asks for those nobody did.
    fn looks(&mut self, now: Instant) -> Option<Vec<u8>> {
        let mut asking: Vec<Name> = Vec::new();
        for (name, claim) in self.claims_mut() {
            if let State::Lost { asked, next, .. } = claim.state
                && next <= now
            {
                if asked < ASKS {
                    asking.push(name.clone());
                } else {
                    claim.again(now);
                }
            }
        }
        if asking.is_empty() {
            return self.probes(now);
        }
        let (message, count) = mdns::question(asking.iter());
        for name in asking.iter().take(count) {
            if let Some(claim) = self.claim(name)
                && let State::Lost { asked, next, .. } = &mut claim.state
            {
                *asked += 1;
                *next = now + if *asked < ASKS { APART } else { SILENCE };
            }
        }
        (count > 0).then_some(message)
    }

    /// Says what is due.
    fn says(&mut self, now: Instant) -> Option<Vec<u8>> {
        let is_due = |set: &Set| set.due.is_some_and(|due| due <= now);
        let all = self.sets.iter().enumerate();
        // The longest due first, and no more than a packet holds.
        let mut due: Vec<(Option<Instant>, usize)> = all
            .filter_map(|(at, set)| is_due(set).then_some((set.due, at)))
            .collect();
        if due.is_empty() {
            return None;
        }
        due.sort_unstable();
        due.truncate(64);
        let due: Vec<usize> = due.into_iter().map(|(_, at)| at).collect();
        let mut beside = self.beside(&due, now, true);
        beside.retain(|at| self.sets.get(*at).is_some_and(|set| !is_due(set)));
        let groups = |all: &[usize]| -> Vec<(&[Record], u32)> {
            let sets = all.iter().filter_map(|at| self.sets.get(*at));
            sets.map(|set| (&set.records[..], set.ttl(now))).collect()
        };
        let (message, answered, added) = mdns::answer(&groups(&due), &groups(&beside));
        if answered == 0 {
            // No packet holds the first, which is bounded so as to fit one.
            let first = due.first().and_then(|at| self.sets.get_mut(*at));
            if let Some(set) = first {
                (set.due, set.announced) = (None, 0);
            }
            return None;
        }
        self.said.retain(|_, said| now < *said + APART);
        for at in due.iter().take(answered) {
            if let Some(set) = self.sets.get_mut(*at) {
                set.told(now);
                let records = set.records.iter();
                self.said.extend(records.map(|record| (record.key(), now)));
            }
        }
        for at in beside.iter().take(added) {
            if let Some(set) = self.sets.get_mut(*at) {
                set.said_beside(now);
                let records = set.records.iter();
                self.said.extend(records.map(|record| (record.key(), now)));
            }
        }
        Some(message)
    }

    /// Takes back what is gone.
    fn goodbyes(&mut self, now: Instant) -> Option<Vec<u8>> {
        let due: Vec<Record> = self
            .leaving
            .iter()
            .filter(|one| one.next <= now)
            .take(64)
            .map(|one| one.record.clone())
            .collect();
        let (message, mut told) = mdns::goodbye(&due)?;
        self.leaving.retain_mut(|one| {
            if told > 0 && one.next <= now {
                told -= 1;
                one.told += 1;
                one.next = now + APART;
            }
            one.told < GOODBYES
        });
        Some(message)
    }

    /// Says nothing more: the messages that take back all that was said, if
    /// any is.
    pub fn stop(&mut self) -> Vec<Vec<u8>> {
        let sets = std::mem::take(&mut self.sets).into_iter();
        let sets = sets.filter(|set| set.of.is_some());
        let records = sets.flat_map(|set| set.records);
        let leaving = std::mem::take(&mut self.leaving);
        let all = leaving.into_iter().map(|one| one.record).chain(records);
        let mut all: Vec<Record> = all
            .filter(|record| record.data.kind() != Rtype::NSEC)
            .collect();
        // What devices are found by first, should it be more than there is
        // time for.
        all.sort_by_key(|record| record.data.kind() != Rtype::PTR);
        self.devices.clear();
        self.names.clear();
        self.registered.clear();
        self.index.clear();
        self.records.clear();
        self.replies.clear();
        (self.range, self.gone, self.settles) = (None, None, None);
        let mut messages = Vec::new();
        while messages.len() < GOODBYES_MOST
            && let Some((message, count)) = mdns::goodbye(&all)
        {
            all.drain(..count.min(all.len()));
            messages.push(message);
        }
        messages
    }

    fn between(&mut self, (least, most): (Duration, Duration)) -> Duration {
        least + self.jitter(most.saturating_sub(least))
    }

    /// Up to `most`, at random (SplitMix64).
    fn jitter(&mut self, most: Duration) -> Duration {
        super::announce::jitter(&mut self.random, most)
    }
}

/// Whether `one` is what a Matter device registers, whose names are made of
/// digits (Matter's core specification, 4.3), and not of the machine named
/// `machine`.
fn is_matters(one: &Registered, machine: &str) -> bool {
    let digits = |text: &str| text.len() == 16 && text.bytes().all(|b| b.is_ascii_hexdigit());
    let named = match one.kind {
        Kind::Operational => one
            .instance
            .split_once('-')
            .is_some_and(|(fabric, node)| digits(fabric) && digits(node)),
        Kind::Commissionable => digits(&one.instance),
    };
    let host = one.host.as_deref();
    named
        && host.is_some_and(|host| !host.eq_ignore_ascii_case(machine))
        && one.port != 0
        && one.text.len() <= TEXT_MAX
        && (one.text.is_empty() || Txt::from_octets(&one.text[..]).is_ok())
}

impl Is {
    fn place(&self, host: &Name) -> Data {
        Data::Place {
            port: self.port,
            host: host.clone(),
        }
    }

    /// The types it is found by: its own, then those of its subtypes.
    fn types(&self) -> Vec<Name> {
        let [kind, over] = self.kind.labels();
        let subtypes = self.subtypes.iter();
        let subtypes = subtypes.map(|sub| name(&[sub, "_sub", kind, over]));
        [name(&[kind, over])]
            .into_iter()
            .chain(subtypes)
            .flatten()
            .collect()
    }
}

/// The name of these labels on the link.
fn name(labels: &[&str]) -> Option<Name> {
    let mut octets = Vec::new();
    for label in labels.iter().chain(&["local"]) {
        octets.push(u8::try_from(label.len()).ok().filter(|one| *one > 0)?);
        octets.extend(label.as_bytes());
    }
    octets.push(0);
    Name::from_octets(octets).ok()
}
