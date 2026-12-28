//! What anything on a home's network may send a Thread border router of
//! Jadpo's that says which Matter devices are on its Thread network (area
//! 11, "Jadpo as a border router"): mDNS messages, over any stretch of time
//! in which devices come, change and go, after which Jadpo has said nothing
//! it may not, no more often than it may, and nothing of a device whose
//! lease is over. And what a device of the Thread network's may say its
//! range is, another border router's, which it is only where a router on the
//! home's network leads there.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr, SocketAddr, SocketAddrV6};
use std::time::{Duration, Instant};

use jadpo_thread::border::announce::Announcer;
use jadpo_thread::border::mdns::{self, Heard, Key, MESSAGE_MAX, PORT, Said};
use jadpo_thread::border::nd::{self, Prefix};
use jadpo_thread::border::publish::{
    AT_ONCE, EVERY, LEGACY_TTL, Place, Publisher, REPLIES_AT_ONCE, SETTLING, TTL, To,
};
use jadpo_thread::srp::{Kind, Registered};

const MACHINE: &str = "0011223344556677";

/// The Thread network's own.
fn range() -> Prefix {
    RANGES[0]
}

/// What its range may be said to be: Jadpo's, two that another border router
/// may have, the home's own, one of a network the machine is on besides, and
/// one of the internet's. A device registers an address in each.
const RANGES: [Prefix; 6] = [
    Prefix::new([0xFD, 0, 0, 0, 0, 0, 0, 1]),
    Prefix::new([0xFD, 0x44, 0, 0, 0, 0, 0, 4]),
    Prefix::new([0xFC, 0x55, 0, 0, 0, 0, 0, 5]),
    Prefix::new([0xFD, 0x22, 0, 0, 0, 0, 0, 2]),
    Prefix::new([0xFD, 0x33, 0, 0, 0, 0, 0, 3]),
    Prefix::new([0x20, 0x01, 0x0D, 0xB8, 0, 0, 0, 6]),
];

/// Jadpo's own on the Thread network, which a device may say is its.
fn own() -> Ipv6Addr {
    range().address(0xAA)
}

/// The machine's addresses, one of them on the home's network.
fn addresses() -> [(IpAddr, u8, bool); 3] {
    let at = |range: usize| RANGES[range].address(0x99).into();
    [
        (at(3), 64, true),
        (at(4), 64, false),
        (own().into(), 128, false),
    ]
}

/// The routers there are to say where they lead.
const ROUTERS: u8 = 3;

/// The most steps one input is read as.
const STEPS: usize = 128;

/// How many devices there are to come and go. The last is named as the
/// machine is, so it is never published.
const DEVICES: u8 = 8;

/// The kinds of record there are, by number.
const PTR: u16 = 12;
const TXT: u16 = 16;
const AAAA: u16 = 28;
const SRV: u16 = 33;
const NSEC: u16 = 47;
const ANY: u16 = 255;

/// Holds Jadpo to that for `data`: steps, each a byte for how long nothing
/// came before it, one for what it is, and what it holds, its length in two
/// bytes before it.
pub fn run(data: &[u8]) {
    let start = Instant::now();
    let mut link = Link {
        start,
        now: start,
        publisher: Publisher::new(MACHINE, 1, start),
        announcer: Announcer::new(Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 1), 1),
        range: range(),
        leads: HashMap::new(),
        registered: Vec::new(),
        told: None,
        may: None,
        might: None,
        last: Vec::new(),
        said: HashMap::new(),
        sent: 0,
        replied: 0,
        asked: 0,
    };
    let mut rest = data;
    for _ in 0..STEPS {
        let Some((&[wait, step, high, low], after)) = rest.split_first_chunk::<4>() else {
            break;
        };
        let length = usize::from(u16::from_be_bytes([high, low])).min(after.len());
        let (held, after) = after.split_at(length);
        rest = after;
        link.passes(waited(wait));
        link.takes(step, held);
    }
    if data.len().is_multiple_of(2) {
        // Its app stops, and all of it is taken back.
        for message in link.publisher.stop() {
            assert!(message.len() <= MESSAGE_MAX);
            let Some(Said::Answers(gone)) = mdns::read(&message) else {
                panic!("not what mDNS reads");
            };
            assert!(
                gone.iter()
                    .all(|record| record.ttl == 0 && is_known(record))
            );
        }
    } else {
        // Each lease ends, with no word from its device, and its changes
        // are forgotten.
        link.passes(Duration::from_secs(2 * 255));
        assert_eq!(link.publisher.count().devices, 0, "past its lease");
    }
    assert!(link.publisher.is_idle(), "it has something to say still");
    assert_eq!(link.publisher.next(), None);
}

/// How long a byte says: hundredths of a second at first, then up to half an
/// hour.
fn waited(byte: u8) -> Duration {
    match u64::from(byte) {
        hundredths @ 0..=149 => Duration::from_millis(hundredths * 10),
        more => Duration::from_secs((more - 149) * (more - 149) / 6),
    }
}

struct Link {
    start: Instant,
    now: Instant,
    publisher: Publisher,
    /// What hears the routers.
    announcer: Announcer,
    /// The Thread network's, as it is said to be.
    range: Prefix,
    /// Until when each router leads to each range, or has it on the link.
    leads: HashMap<(u8, Prefix, Leads), Instant>,
    registered: Vec<Registered>,
    /// What the publisher was last told: the range, and whether of any.
    told: Option<(Prefix, bool)>,
    /// The range devices may be said to be in, and the one they might until
    /// a moment ago, since what changes is taken together.
    may: Option<Prefix>,
    might: Option<(Prefix, Instant)>,
    /// The last message Jadpo sent.
    last: Vec<u8>,
    /// When each record was last said to everyone, and to last.
    said: HashMap<Key, Instant>,
    sent: u32,
    replied: u32,
    /// Questions of resolvers that aren't mDNS's.
    asked: u32,
}

/// What a router says of a range.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Leads {
    There,
    OnLink,
}

impl Link {
    /// Whether the devices may be found now, going by what was said and not
    /// by what Jadpo makes of it.
    fn may(&self, range: Prefix) -> bool {
        let says = |what: Leads| {
            let mut all = self.leads.iter();
            all.any(|((_, to, how), until)| (*to, *how) == (range, what) && *until > self.now)
        };
        let is_private = range.address(0).octets()[0] & 0xFE == 0xFC;
        let is_machines = [RANGES[3], RANGES[4]].contains(&range);
        let is_led_to = is_private && !is_machines && says(Leads::There) && !says(Leads::OnLink);
        range == RANGES[0] || is_led_to
    }

    /// Tells the publisher of the devices, as the border router does: of
    /// none, where no router leads to the range they are in.
    fn tells(&mut self, is_changed: bool) {
        let may = Some(self.range).filter(|range| self.may(*range));
        if may != self.may {
            if let Some(before) = std::mem::replace(&mut self.may, may) {
                self.might = Some((before, self.now + SETTLING));
            }
        }
        let is_ours = self.range == RANGES[0];
        let other = Some(self.range).filter(|_| !is_ours);
        self.announcer.anothers(other, self.now);
        while self.announcer.poll(self.now).is_some() {
            self.answers();
        }
        let leads = |range| self.announcer.leads_to(range, &addresses(), self.now);
        let is_there = is_ours || leads(self.range);
        if is_changed || self.told != Some((self.range, is_there)) {
            self.told = Some((self.range, is_there));
            let all: &[Registered] = if is_there { &self.registered } else { &[] };
            let own = is_ours.then(own);
            self.publisher.devices((self.range, own), all, self.now);
        }
    }

    /// A router says what it leads to and what is on the link: a range, how,
    /// and for how many seconds, by number, in threes.
    fn router(&mut self, held: &[u8]) {
        let Some((&number, says)) = held.split_first() else {
            return;
        };
        let mut said: Vec<(Prefix, Leads, u32)> = Vec::new();
        for &[to, how, lasts] in says.as_chunks::<3>().0 {
            let to = RANGES[usize::from(to) % RANGES.len()];
            let what = [Leads::There, Leads::OnLink][usize::from(how) % 2];
            // It says each once.
            if said.iter().all(|(one, how, _)| (*one, *how) != (to, what)) {
                said.push((to, what, u32::from(lasts) * 8));
            }
        }
        self.says(number % ROUTERS, &said);
    }

    fn says(&mut self, number: u8, said: &[(Prefix, Leads, u32)]) {
        let (mut near, mut routes) = (Vec::new(), Vec::new());
        for &(prefix, what, valid) in said {
            match what {
                Leads::There => routes.push((prefix, valid)),
                Leads::OnLink => near.push(nd::Range {
                    prefix,
                    preferred: valid,
                    valid,
                }),
            }
            let until = self.now + Duration::from_secs(valid.into());
            self.leads.insert((number, prefix, what), until);
        }
        let from = Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 0x100 + u16::from(number));
        let message = nd::advertisement(false, false, &near, &routes);
        self.announcer.heard(from, 255, &message, self.now);
    }

    /// Asked, each router says what it still has to say: one that doesn't
    /// is forgotten.
    fn answers(&mut self) {
        for number in 0..ROUTERS {
            let its = self.leads.iter().filter(|((by, ..), _)| *by == number);
            let its = its.filter(|(_, until)| **until > self.now);
            let its: Vec<_> = its
                .map(|((_, to, what), until)| {
                    let left = (*until - self.now).as_secs() + 1;
                    (*to, *what, u32::try_from(left).expect("an hour at most"))
                })
                .collect();
            if !its.is_empty() {
                self.says(number, &its);
            }
        }
    }

    fn takes(&mut self, step: u8, held: &[u8]) {
        let from = |port: u16| -> SocketAddr {
            let own = Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 9);
            SocketAddrV6::new(own, port, 0, 2).into()
        };
        let (from, place) = match step % 10 {
            0 | 1 => (from(PORT), Place::Link),
            2 => (from(PORT), Place::Here),
            3 => (from(40_000), Place::Link),
            4 => (from(40_000), Place::Beyond),
            // Jadpo's own last message, as another on the link says it, with
            // some of its bytes changed.
            5 => {
                let mut message = std::mem::take(&mut self.last);
                for &[high, low, changed] in held.as_chunks::<3>().0 {
                    let at = usize::from(u16::from_be_bytes([high, low]));
                    if let Some(byte) = message.get_mut(at) {
                        *byte = changed;
                    }
                }
                self.publisher
                    .heard(from(PORT), Place::Link, &message, self.now);
                return;
            }
            6 => {
                self.registered.clear();
                for &[number, how, secs] in held.as_chunks::<3>().0 {
                    let until = self.now + Duration::from_secs(secs.into());
                    self.registered.push(device(number, how, until));
                }
                self.tells(true);
                return;
            }
            7 => return self.publisher.lost(self.now),
            8 => {
                self.router(held);
                return self.tells(false);
            }
            _ => {
                let number = usize::from(held.first().copied().unwrap_or_default());
                self.range = RANGES[number % RANGES.len()];
                return self.tells(false);
            }
        };
        self.asked += u32::from(place == Place::Link && from.port() != PORT);
        self.publisher.heard(from, place, held, self.now);
    }

    /// Lets time pass, sending what is due as it is.
    fn passes(&mut self, time: Duration) {
        let end = self.now + time;
        loop {
            self.tells(false);
            while let Some(sending) = self.publisher.poll(self.now) {
                self.checked(sending.to, &sending.message);
                self.last = sending.message;
            }
            let next = [self.publisher.next(), self.announcer.next()];
            match next.into_iter().flatten().min() {
                Some(next) if next < end => {
                    assert!(next > self.now, "it never gets on");
                    self.now = next;
                }
                _ => break,
            }
        }
        self.now = end;
    }

    /// Checks a message of Jadpo's, read back.
    fn checked(&mut self, to: To, message: &[u8]) {
        assert!(message.len() <= MESSAGE_MAX, "it wouldn't fit any link");
        let since = self.now - self.start;
        let room = u32::try_from(since.as_millis() / EVERY.as_millis()).unwrap();
        let said = mdns::read(message).expect("it is mDNS's");
        let most = match to {
            To::Everyone => {
                self.sent += 1;
                assert!(self.sent <= AT_ONCE + room, "too many");
                TTL
            }
            To::One(asker) => {
                self.replied += 1;
                assert_eq!(asker.port(), 40_000, "mDNS's are answered together");
                assert!(self.replied <= REPLIES_AT_ONCE + room, "too many");
                assert!(self.replied <= self.asked, "unasked");
                LEGACY_TTL
            }
        };
        let (records, answer) = match said {
            Said::Answers(records) => (records, true),
            Said::Asks {
                questions,
                known,
                claims,
                ..
            } => {
                assert!(to == To::Everyone && known.is_empty());
                for question in &questions {
                    assert!(is_name(&question.name.to_string()), "{question:?}");
                }
                (claims, false)
            }
        };
        assert!(!answer || !records.is_empty(), "it says nothing");
        for record in &records {
            assert!(is_known(record), "{record:?}");
            assert!(record.ttl <= most);
            if record.kind.to_int() == AAAA && record.ttl > 0 {
                let at = Prefix::of(address(record).expect("an address"));
                let might = self
                    .might
                    .is_some_and(|(one, until)| one == at && self.now <= until);
                assert!(
                    self.may == Some(at) || might,
                    "one in {at} is said to be there"
                );
            }
            if to == To::Everyone && answer && record.kind.to_int() != NSEC {
                let last = match record.ttl {
                    0 => self.said.remove(&record.key()),
                    _ => self.said.insert(record.key(), self.now),
                };
                let apart = last.map(|last| self.now - last);
                assert!(
                    record.ttl == 0 || apart.is_none_or(|apart| apart >= Duration::from_secs(1)),
                    "{record:?} again after {apart:?}"
                );
            }
        }
    }
}

/// Whether a name is one Jadpo may ask for or speak of.
fn is_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.trim_end_matches('.');
    let types = ["_matter._tcp.local", "_matterc._udp.local"];
    let of = |number: u8| {
        let one = device(number, 0, Instant::now());
        let host = format!("{}.local", one.host.unwrap_or_default());
        let kind = types[usize::from(one.kind == Kind::Commissionable)];
        name == host.to_ascii_lowercase()
            || name == format!("{}.{kind}", one.instance).to_ascii_lowercase()
    };
    let subtype = |kind: &&str| name.ends_with(&format!("._sub.{kind}")) && name.starts_with('_');
    name == "_services._dns-sd._udp.local"
        || types.contains(&name)
        || types.iter().any(subtype)
        || (0..DEVICES - 1).any(of)
}

fn address(record: &Heard) -> Option<Ipv6Addr> {
    let octets: [u8; 16] = record.data.as_slice().try_into().ok()?;
    Some(octets.into())
}

/// Whether a record is one Jadpo may ever say: of one of those names, and an
/// address of a device's in a range that may be the Thread network's.
fn is_known(record: &Heard) -> bool {
    let of = match record.kind.to_int() {
        PTR | TXT | SRV | NSEC => true,
        AAAA => {
            address(record).is_some_and(|at| RANGES[..3].contains(&Prefix::of(at)) && at != own())
        }
        _ => false,
    };
    of && is_name(&record.owner.to_string())
}

/// Device `number`, one of [`DEVICES`], as it is after a change that `how`
/// tells: its port, addresses, text and what else it is found by.
fn device(number: u8, how: u8, until: Instant) -> Registered {
    let number = number % DEVICES;
    let kind = match number % 3 {
        2 => Kind::Commissionable,
        _ => Kind::Operational,
    };
    let instance = match kind {
        Kind::Operational => format!("0A1B2C3D4E5F6071-000000000000000{number}"),
        Kind::Commissionable => format!("00112233445566{number}{number}"),
    };
    let host = match number {
        last if last == DEVICES - 1 => MACHINE.to_string(),
        // Two are on one host.
        0 | 1 => "1234567890ABCDEF".to_string(),
        _ => format!("1234567890ABCDE{number}"),
    };
    let mut addresses = vec![Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, number.into())];
    for one in 0..how % 3 {
        let at = u64::from(number) << 8 | u64::from(one);
        addresses.extend(RANGES.map(|range| range.address(at)));
    }
    // It says that it is where Jadpo is.
    if how % 7 == 6 {
        addresses.push(own());
    }
    Registered {
        instance,
        kind,
        host: (how % 16 != 15).then_some(host),
        port: u16::from(how / 16),
        addresses,
        text: match how % 5 {
            0 => Vec::new(),
            // No sequence of strings.
            1 => vec![9, b'x'],
            _ => b"\x08SII=5000".to_vec(),
        },
        subtypes: match how % 4 {
            0 => Vec::new(),
            some => vec![format!("_S{some}"), "_CM".to_string()],
        },
        until,
    }
}

fn name(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for label in text.split('.') {
        out.push(u8::try_from(label.len()).expect("a short label"));
        out.extend(label.as_bytes());
    }
    out.push(0);
    out
}

/// A message of a neighbour's: what it asks, says, and is about to.
fn message(
    flags: [u8; 2],
    asked: &[(&str, u16)],
    says: &[(&str, u16, u32, Vec<u8>)],
    claims: &[(&str, u16, u32, Vec<u8>)],
) -> Vec<u8> {
    let count = |count: usize| u16::try_from(count).expect("a few").to_be_bytes();
    let mut out = vec![0, 0];
    out.extend(flags);
    for of in [asked.len(), says.len(), claims.len(), 0] {
        out.extend(count(of));
    }
    for (asked, kind) in asked {
        out.extend(name(asked));
        out.extend(kind.to_be_bytes());
        out.extend([0, 1]);
    }
    for (owner, kind, ttl, data) in says.iter().chain(claims) {
        out.extend(name(owner));
        out.extend(kind.to_be_bytes());
        out.extend([0, 1]);
        out.extend(ttl.to_be_bytes());
        out.extend(count(data.len()));
        out.extend(data);
    }
    out
}

/// Devices that come, change and go, and what neighbours ask and say of
/// them meanwhile.
pub fn seeds() -> Vec<Vec<u8>> {
    const INSTANCE: &str = "0A1B2C3D4E5F6071-0000000000000000._matter._tcp.local";
    const HOST: &str = "1234567890ABCDEF.local";
    const TYPE: &str = "_matter._tcp.local";
    let step = |wait: u8, step: u8, held: &[u8]| {
        let length = u16::try_from(held.len())
            .expect("a short one")
            .to_be_bytes();
        [&[wait, step], &length[..], held].concat()
    };
    let place = |port: u16, host: &str| [&[0; 4], &port.to_be_bytes()[..], &name(host)].concat();
    let there = |ttl: u32| {
        vec![
            (INSTANCE, SRV, ttl, place(9, "another.local")),
            (HOST, AAAA, ttl, range().address(9).octets().to_vec()),
        ]
    };
    let comes = step(0, 6, &[0, 0x12, 200, 1, 0x23, 200, 2, 0x12, 60]);
    let asks = message([0, 0], &[(TYPE, PTR), (INSTANCE, ANY)], &[], &[]);
    let knows = message(
        [2, 0],
        &[(TYPE, PTR)],
        &[(TYPE, PTR, 100, name(INSTANCE))],
        &[],
    );
    let says = message([0x84, 0], &[], &there(120), &[]);
    let leaves = message([0x84, 0], &[], &there(0), &[]);
    let probes = message([0, 0], &[(INSTANCE, ANY), (HOST, ANY)], &[], &there(120));
    let all = message([0, 0], &[("_services._dns-sd._udp.local", PTR)], &[], &[]);
    let seeds = [
        // Found, by mDNS and by plain DNS, then changed and gone.
        vec![
            comes.clone(),
            step(160, 0, &asks),
            step(120, 0, &knows),
            step(120, 0, &all),
            step(50, 3, &asks),
            step(50, 4, &asks),
            step(120, 6, &[0, 0x24, 200]),
            step(160, 6, &[]),
        ],
        // Another has the names, when they are asked for or after, and then
        // no more.
        vec![
            comes.clone(),
            step(30, 0, &says),
            step(149, 0, &says),
            step(170, 0, &leaves),
        ],
        vec![comes.clone(), step(160, 0, &says), step(100, 0, &says)],
        // It is about to, at the same time or later, and the device comes
        // back.
        vec![comes.clone(), step(30, 0, &probes)],
        vec![
            comes.clone(),
            step(160, 0, &probes),
            step(180, 6, &[0, 0x12, 250, 1, 0x23, 250]),
        ],
        // Jadpo's own words come back, as they were and changed.
        vec![
            comes.clone(),
            step(30, 5, &[]),
            step(149, 5, &[0, 60, 1, 0, 90, 2]),
        ],
        // The radio is lost for a while, or for good.
        vec![comes.clone(), step(160, 7, &[]), comes.clone()],
        vec![comes.clone(), step(160, 7, &[]), step(200, 2, &says)],
        // One says it is where Jadpo is.
        vec![step(0, 6, &[0, 6, 200, 3, 20, 200]), step(160, 0, &asks)],
        // The range is another border router's: none that a router here leads
        // to, one, one no longer, and one that is on the link besides.
        vec![
            comes.clone(),
            step(160, 9, &[1]),
            step(160, 8, &[0, 1, 0, 200]),
            step(160, 0, &asks),
            step(120, 8, &[0, 1, 0, 0]),
            step(120, 8, &[1, 1, 0, 2, 2, 0, 200]),
            step(200, 9, &[2]),
            step(160, 8, &[2, 2, 1, 200]),
            step(160, 9, &[0]),
        ],
        // Whatever it is said to be, routers lead there.
        vec![
            comes,
            step(
                0,
                8,
                &[0, 1, 0, 255, 2, 0, 255, 3, 0, 255, 4, 0, 255, 5, 0, 255],
            ),
            step(160, 9, &[3]),
            step(160, 9, &[4]),
            step(160, 9, &[5]),
            step(160, 9, &[2]),
        ],
    ];
    let mut out: Vec<Vec<u8>> = seeds.iter().map(|steps| steps.concat()).collect();
    // Whether a run ends with a stop or with the leases is in its length.
    let ended: Vec<Vec<u8>> = out.iter().map(|one| [&one[..], &[0]].concat()).collect();
    out.extend(ended);
    out
}
