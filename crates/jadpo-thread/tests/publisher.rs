//! What Thread devices registered, said over mDNS on the home's network
//! (area 11, "Jadpo as a border router"; chunk MT18): RFC 6762's rules, on a
//! clock of the tests' own.

use std::net::{Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};

use domain::base::iana::{Class, Rtype};
use domain::base::{Message, Name as Dns, ParsedName, UnknownRecordData};
use domain::rdata::{Aaaa, Nsec, Ptr, Srv, Txt};
use jadpo_thread::border::mdns::{self, Data, MESSAGE_MAX, Name, Record};
use jadpo_thread::border::nd::Prefix;
use jadpo_thread::border::publish::{
    AT_ONCE, Count, EVERY, LEGACY_TTL, Place, Publisher, REPLIES_AT_ONCE, SERVICES, Sending, TTL,
    To,
};
use jadpo_thread::srp::{Kind, Registered};

const PLUG: &str = "0A1B2C3D4E5F6071-0000000000000005";
const HOST: &str = "1234567890ABCDEF";
const LAMP: &str = "00112233AABBCCDD";
const LAMPS: &str = "FEDCBA0987654321";
const RANGE: [u8; 8] = [0xFD, 0x11, 0, 0, 0, 0, 0, 1];
const MACHINE: &str = "home-server.lan";

fn range() -> Prefix {
    Prefix::new(RANGE)
}

fn address(last: u64) -> Ipv6Addr {
    range().address(last)
}

fn ms(count: u64) -> Duration {
    Duration::from_millis(count)
}

fn secs(count: u64) -> Duration {
    Duration::from_secs(count)
}

pub(crate) fn plug(until: Instant) -> Registered {
    Registered {
        instance: PLUG.to_string(),
        kind: Kind::Operational,
        host: Some(HOST.to_string()),
        port: 5540,
        addresses: vec![address(5)],
        text: b"\x08SII=5000".to_vec(),
        subtypes: vec!["_I0A1B2C3D4E5F6071".to_string()],
        until,
    }
}

fn lamp(until: Instant) -> Registered {
    Registered {
        instance: LAMP.to_string(),
        kind: Kind::Commissionable,
        host: Some(LAMPS.to_string()),
        port: 5541,
        addresses: vec![address(6)],
        text: b"\x06D=3840\x04CM=1".to_vec(),
        subtypes: vec!["_L3840".to_string(), "_CM".to_string()],
        until,
    }
}

fn neighbour(last: u16) -> SocketAddr {
    let address = Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, last);
    (address, mdns::PORT).into()
}

/// A record as a test names it: its owner, what it says, and for how long.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Line {
    pub(crate) owner: String,
    pub(crate) says: String,
    pub(crate) ttl: u32,
    flush: bool,
}

/// A message, read by nothing of Jadpo's.
#[derive(Clone, Debug, Default)]
pub(crate) struct Page {
    pub(crate) id: u16,
    pub(crate) answer: bool,
    pub(crate) questions: Vec<String>,
    pub(crate) answers: Vec<Line>,
    pub(crate) authority: Vec<Line>,
    pub(crate) beside: Vec<Line>,
}

impl Page {
    pub(crate) fn read(message: &[u8]) -> Page {
        assert!(message.len() <= MESSAGE_MAX, "{} bytes", message.len());
        let read = Message::from_slice(message).unwrap();
        let (questions, answers, authority, beside) = read.sections().unwrap();
        let lines = |section: domain::base::message::RecordSection<'_, [u8]>| {
            section.map(|record| line(&record.unwrap())).collect()
        };
        Page {
            id: read.header().id(),
            answer: read.header().qr(),
            questions: questions
                .map(|question| {
                    let question = question.unwrap();
                    assert_eq!(question.qclass(), Class::IN, "asked of one alone");
                    format!("{} {}", question.qname(), question.qtype())
                })
                .collect(),
            answers: lines(answers),
            authority: lines(authority),
            beside: lines(beside),
        }
    }

    /// What it says, however it is said.
    pub(crate) fn all(&self) -> Vec<String> {
        let all = self.answers.iter().chain(&self.beside);
        all.map(|line| format!("{} {}", line.owner, line.says))
            .collect()
    }
}

fn line(record: &domain::base::ParsedRecord<'_, [u8]>) -> Line {
    type Within<'a> = ParsedName<&'a [u8]>;
    let says = match record.rtype() {
        Rtype::PTR => {
            let read = record.to_record::<Ptr<Within<'_>>>().unwrap().unwrap();
            format!("PTR {}", read.data().ptrdname())
        }
        Rtype::SRV => {
            let read = record.to_record::<Srv<Within<'_>>>().unwrap().unwrap();
            format!("SRV {} {}", read.data().port(), read.data().target())
        }
        Rtype::TXT => {
            let read = record.to_record::<Txt<_>>().unwrap().unwrap();
            let text: Vec<u8> = read.data().iter().flatten().copied().collect();
            format!("TXT {}", String::from_utf8(text).unwrap())
        }
        Rtype::AAAA => {
            let read = record.to_record::<Aaaa>().unwrap().unwrap();
            format!("AAAA {}", read.data().addr())
        }
        Rtype::NSEC => {
            let read = record.to_record::<Nsec<_, Within<'_>>>().unwrap().unwrap();
            assert_eq!(read.data().next_name(), &record.owner());
            let kinds: Vec<String> = read.data().types().iter().map(|k| k.to_string()).collect();
            format!("NSEC {}", kinds.join(" "))
        }
        other => {
            let read = record.to_record::<UnknownRecordData<_>>().unwrap().unwrap();
            format!("{other} {:?}", read.data().data())
        }
    };
    Line {
        owner: record.owner().to_string(),
        says,
        ttl: record.ttl().as_secs(),
        flush: record.class().to_int() & 0x8000 != 0,
    }
}

/// A link with one border router of Jadpo's on it.
struct Link {
    start: Instant,
    now: Instant,
    own: Publisher,
}

impl Link {
    fn new() -> Link {
        let now = Instant::now();
        Link {
            start: now,
            now,
            own: Publisher::new(MACHINE, 7, now),
        }
    }

    fn with(registered: &[Registered]) -> Link {
        let mut link = Link::new();
        link.registers(registered);
        link
    }

    /// One that has said what there is to say of `registered`.
    fn settled(registered: &[Registered]) -> Link {
        let mut link = Link::with(registered);
        link.runs(secs(4));
        link
    }

    fn registers(&mut self, registered: &[Registered]) {
        self.own
            .devices((range(), Some(address(0xAA))), registered, self.now);
    }

    /// Lets `time` pass: each message sent in it, how long after the start.
    fn runs(&mut self, time: Duration) -> Vec<(Duration, Page)> {
        let sent = self.sends(time);
        let page = |(at, sending): (Duration, Sending)| {
            assert_eq!(sending.to, To::Everyone);
            (at, Page::read(&sending.message))
        };
        sent.into_iter().map(page).collect()
    }

    fn sends(&mut self, time: Duration) -> Vec<(Duration, Sending)> {
        let end = self.now + time;
        let mut sent = Vec::new();
        loop {
            while let Some(sending) = self.own.poll(self.now) {
                // The machine gives what goes to the group to every program
                // on it.
                if sending.to == To::Everyone {
                    self.own
                        .heard(neighbour(1), Place::Here, &sending.message, self.now);
                }
                sent.push((self.now - self.start, sending));
            }
            match self.own.next() {
                Some(next) if next < end => {
                    assert!(next > self.now, "it never gets on");
                    self.now = next;
                }
                _ => break,
            }
        }
        self.now = end;
        sent
    }

    fn hears(&mut self, from: SocketAddr, message: &[u8]) {
        self.own.heard(from, Place::Link, message, self.now);
    }

    /// What everyone is told when a neighbour asks for `name`.
    fn asks(&mut self, name: &str, kind: Rtype) -> Vec<String> {
        // None of it was said a moment ago.
        self.now += secs(2);
        self.hears(neighbour(9), &question(&[(name, kind)], &[], false));
        let mut said: Vec<String> = self
            .runs(secs(1))
            .iter()
            .flat_map(|(_, page)| {
                assert!(page.answer && page.questions.is_empty() && page.authority.is_empty());
                page.answers
                    .iter()
                    .map(|line| format!("{} {}", line.owner, line.says))
            })
            .collect();
        said.sort();
        said
    }

    fn count(&self) -> (usize, usize) {
        let Count { devices, elsewhere } = self.own.count();
        (devices, elsewhere)
    }
}

pub(crate) fn name(text: &str) -> Name {
    Dns::vec_from_str(text).unwrap()
}

/// A record of a neighbour's, with how long it lasts.
pub(crate) type Theirs = (Record, u32);

pub(crate) fn theirs(owner: &str, data: Data, ttl: u32) -> Theirs {
    let owner = name(owner);
    (Record { owner, data }, ttl)
}

/// A neighbour's question, saying what it knows.
pub(crate) fn question(asked: &[(&str, Rtype)], known: &[Theirs], more: bool) -> Vec<u8> {
    message(asked, known, &[], if more { [2, 0] } else { [0, 0] })
}

/// A neighbour's, about to say `claims`.
fn claim(claims: &[Theirs]) -> Vec<u8> {
    let names: Vec<String> = claims
        .iter()
        .map(|(one, _)| one.owner.to_string())
        .collect();
    let asked: Vec<_> = names
        .iter()
        .map(|name| (name.as_str(), Rtype::ANY))
        .collect();
    message(&asked, &[], claims, [0, 0])
}

pub(crate) fn answer(said: &[Theirs]) -> Vec<u8> {
    message(&[], said, &[], [0x84, 0])
}

/// A message written here, with nothing compressed.
fn message(
    asked: &[(&str, Rtype)],
    answers: &[Theirs],
    authority: &[Theirs],
    flags: [u8; 2],
) -> Vec<u8> {
    let count = |count: usize| u16::try_from(count).unwrap().to_be_bytes();
    let mut out = vec![0, 0];
    out.extend(flags);
    out.extend(count(asked.len()));
    out.extend(count(answers.len()));
    out.extend(count(authority.len()));
    out.extend([0, 0]);
    for (asked, kind) in asked {
        out.extend(name(asked).as_slice());
        out.extend(kind.to_int().to_be_bytes());
        // An answer to the asker alone will do, it says.
        out.extend([0x80, 1]);
    }
    for (record, ttl) in answers.iter().chain(authority) {
        out.extend(record.owner.as_slice());
        out.extend(record.data.kind().to_int().to_be_bytes());
        out.extend([0, 1]);
        out.extend(ttl.to_be_bytes());
        out.extend(count(record.data.bytes().len()));
        out.extend(record.data.bytes());
    }
    out
}

pub(crate) const INSTANCE: &str = "0A1B2C3D4E5F6071-0000000000000005._matter._tcp.local";
const PLACE: &str =
    "0A1B2C3D4E5F6071-0000000000000005._matter._tcp.local SRV 5540 1234567890ABCDEF.local";
const TEXT: &str = "0A1B2C3D4E5F6071-0000000000000005._matter._tcp.local TXT SII=5000";
const AT: &str = "1234567890ABCDEF.local AAAA fd11:0:0:1::5";

/// Where another says the plug is.
fn elsewhere(port: u16) -> Vec<Theirs> {
    let place = Data::Place {
        port,
        host: name("1234567890ABCDEF.local"),
    };
    vec![
        theirs(INSTANCE, place, 120),
        theirs(INSTANCE, Data::Text(vec![0]), 4500),
    ]
}

#[test]
fn a_device_is_asked_for_three_times_and_then_said_twice() {
    let mut link = Link::new();
    link.registers(&[plug(link.now + secs(7200))]);
    let sent = link.runs(secs(60));
    assert_eq!(sent.len(), 5, "{sent:#?}");
    let (probes, said) = sent.split_at(3);
    assert!(probes[0].0 <= ms(250));
    for pair in probes.windows(2) {
        assert_eq!(pair[1].0 - pair[0].0, ms(250));
    }
    for (_, page) in probes {
        assert!(!page.answer && page.answers.is_empty() && page.beside.is_empty());
        let mut asked = page.questions.clone();
        asked.sort();
        let of = |name: &str| format!("{name} ANY");
        assert_eq!(asked, [of(INSTANCE), of("1234567890ABCDEF.local")]);
        let mut claimed: Vec<String> = page
            .authority
            .iter()
            .map(|line| {
                assert!(!line.flush, "{line:?}");
                format!("{} {}", line.owner, line.says)
            })
            .collect();
        claimed.sort();
        assert_eq!(claimed, [PLACE, TEXT, AT]);
    }
    assert_eq!(said[0].0 - probes[2].0, ms(250));
    assert_eq!(said[1].0 - said[0].0, secs(1));
    for (_, page) in said {
        assert!(page.answer && page.id == 0 && page.authority.is_empty());
        let mut all = page.all();
        all.sort();
        let mut expected = vec![
            PLACE.to_string(),
            TEXT.to_string(),
            AT.to_string(),
            format!("{INSTANCE} NSEC TXT SRV"),
            "1234567890ABCDEF.local NSEC AAAA".to_string(),
            format!("_matter._tcp.local PTR {INSTANCE}"),
            format!("_I0A1B2C3D4E5F6071._sub._matter._tcp.local PTR {INSTANCE}"),
        ];
        expected.sort();
        assert_eq!(all, expected);
        for line in page.answers.iter().chain(&page.beside) {
            assert_eq!(line.ttl, TTL);
            // A type is everyone's.
            assert_eq!(line.flush, !line.says.starts_with("PTR"), "{line:?}");
        }
    }
    assert_eq!(link.count(), (1, 0));
}

#[test]
fn nothing_is_answered_of_a_name_before_it_is_jadpos() {
    let mut link = Link::with(&[plug(Instant::now() + secs(7200))]);
    link.runs(ms(600));
    link.hears(
        neighbour(9),
        &question(&[(INSTANCE, Rtype::ANY)], &[], false),
    );
    link.hears(
        neighbour(9),
        &question(&[("_matter._tcp.local", Rtype::PTR)], &[], false),
    );
    let sent = link.runs(ms(100));
    assert!(sent.iter().all(|(_, page)| !page.answer), "{sent:?}");
}

#[test]
fn a_question_is_answered_with_what_was_registered() {
    let later = Instant::now() + secs(7200);
    let mut link = Link::settled(&[plug(later), lamp(later)]);
    let lamp = format!("{LAMP}._matterc._udp.local");
    for (asked, kind, expected) in [
        (
            "_matter._tcp.local",
            Rtype::PTR,
            vec![format!("_matter._tcp.local PTR {INSTANCE}")],
        ),
        // In any case.
        (
            "_MATTERC._udp.Local",
            Rtype::PTR,
            vec![format!("_matterc._udp.local PTR {lamp}")],
        ),
        (
            "_L3840._sub._matterc._udp.local",
            Rtype::ANY,
            vec![format!("_L3840._sub._matterc._udp.local PTR {lamp}")],
        ),
        (
            "_services._dns-sd._udp.local",
            Rtype::PTR,
            vec![
                "_services._dns-sd._udp.local PTR _matter._tcp.local".to_string(),
                "_services._dns-sd._udp.local PTR _matterc._udp.local".to_string(),
            ],
        ),
        (INSTANCE, Rtype::SRV, vec![PLACE.to_string()]),
        (INSTANCE, Rtype::TXT, vec![TEXT.to_string()]),
        (
            INSTANCE,
            Rtype::ANY,
            vec![PLACE.to_string(), TEXT.to_string()],
        ),
        ("1234567890abcdef.local", Rtype::AAAA, vec![AT.to_string()]),
        // What there is none of is said to be none.
        (
            "1234567890ABCDEF.local",
            Rtype::A,
            vec!["1234567890ABCDEF.local NSEC AAAA".to_string()],
        ),
        (
            INSTANCE,
            Rtype::AAAA,
            vec![format!("{INSTANCE} NSEC TXT SRV")],
        ),
        // And of what isn't Jadpo's, nothing.
        ("_L1._sub._matterc._udp.local", Rtype::PTR, vec![]),
        ("_hap._udp.local", Rtype::PTR, vec![]),
        ("home-server.local", Rtype::ANY, vec![]),
        ("_matter._tcp.example", Rtype::PTR, vec![]),
        ("_matter._tcp.local", Rtype::TXT, vec![]),
    ] {
        assert_eq!(link.asks(asked, kind), expected, "{asked} {kind}");
    }

    // One answer says all the asker would ask for next.
    link.now += secs(2);
    let asked = question(&[("_matter._tcp.local", Rtype::PTR)], &[], false);
    link.hears(neighbour(9), &asked);
    let asked_at = link.now - link.start;
    let sent = link.runs(secs(1));
    assert_eq!(sent.len(), 1);
    let (at, page) = &sent[0];
    // Others may answer this too, so it waits a little.
    let waited = *at - asked_at;
    assert!(waited >= ms(20) && waited <= ms(120), "{waited:?}");
    for beside in [PLACE, TEXT, AT] {
        assert!(page.all().contains(&beside.to_string()), "{page:?}");
    }
    // What only Jadpo can say doesn't.
    link.now += secs(2);
    let asked = question(&[(INSTANCE, Rtype::SRV)], &[], false);
    link.hears(neighbour(9), &asked);
    assert_eq!(link.runs(ms(1)).len(), 1);
}

#[test]
fn what_the_asker_knows_isnt_said() {
    let mut link = Link::settled(&[plug(Instant::now() + secs(7200))]);
    let asked = [("_matter._tcp.local", Rtype::PTR)];
    let knows = |ttl| {
        let known = Data::Named(name(&INSTANCE.to_ascii_lowercase()));
        [theirs("_matter._tcp.local", known, ttl)]
    };
    link.now += secs(2);
    link.hears(neighbour(9), &question(&asked, &knows(TTL / 2), false));
    assert!(link.runs(secs(1)).is_empty());
    // For less than half as long, it is about to forget it.
    link.hears(neighbour(9), &question(&asked, &knows(TTL / 2 - 1), false));
    assert_eq!(link.runs(secs(1)).len(), 1);
    // One that says it knows more is waited for.
    link.now += secs(2);
    let asks = |link: &mut Link| {
        link.hears(neighbour(9), &question(&asked, &[], true));
        assert!(link.runs(ms(390)).is_empty());
    };
    asks(&mut link);
    link.hears(neighbour(9), &question(&[], &knows(TTL), false));
    assert!(link.runs(secs(1)).is_empty());
    // What another knows is no answer for this one, and it has one in time.
    asks(&mut link);
    link.hears(neighbour(8), &question(&[], &knows(TTL), false));
    assert_eq!(link.runs(ms(110)).len(), 1);
}

#[test]
fn a_device_that_goes_is_taken_back_however_it_goes() {
    let gone = |sent: &[(Duration, Page)]| {
        assert!(!sent.is_empty());
        for (_, page) in sent {
            assert!(page.answer);
            for line in &page.answers {
                assert_eq!((line.ttl, line.flush), (0, false), "{line:?}");
            }
            let all = page.all();
            for own in [PLACE, TEXT, AT] {
                assert!(all.contains(&own.to_string()), "{own}: {all:?}");
            }
            assert!(all.contains(&format!("_matter._tcp.local PTR {INSTANCE}")));
        }
    };
    let later = Instant::now() + secs(7200);

    // It took it back, or the server stopped being the network's.
    let mut link = Link::settled(&[plug(later)]);
    link.registers(&[]);
    let sent = link.runs(secs(30));
    assert_eq!(sent.len(), 2);
    gone(&sent);
    assert_eq!(link.count(), (0, 0));
    assert!(link.asks(INSTANCE, Rtype::ANY).is_empty());

    // Its lease ended, with no word from the radio's thread.
    let mut link = Link::settled(&[plug(Instant::now() + secs(100))]);
    assert_eq!(link.asks(INSTANCE, Rtype::TXT), [TEXT]);
    let sent = link.runs(secs(110));
    assert_eq!(sent.len(), 2);
    assert!(sent[0].0 >= secs(99) && sent[0].0 <= secs(101), "{sent:?}");
    gone(&sent);
    assert!(link.asks(INSTANCE, Rtype::ANY).is_empty());

    // The radio is on no network for a minute: a shorter while is nothing.
    let mut link = Link::settled(&[plug(later)]);
    link.own.lost(link.now);
    assert!(link.runs(secs(50)).is_empty());
    link.registers(&[plug(later)]);
    assert!(link.runs(secs(50)).is_empty());
    link.own.lost(link.now);
    let lost = link.now - link.start;
    let sent = link.runs(secs(90));
    assert_eq!(sent[0].0 - lost, secs(60));
    gone(&sent);
    assert!(link.own.is_idle());

    // The network's addresses are others now, or the app stops.
    let mut link = Link::settled(&[plug(later)]);
    let other = Prefix::new([0xFD, 0x22, 0, 0, 0, 0, 0, 1]);
    link.own.devices((other, None), &[plug(later)], link.now);
    gone(&link.runs(secs(30)));
    let mut link = Link::settled(&[plug(later)]);
    let messages = link.own.stop();
    let pages: Vec<_> = messages.iter().map(|message| Page::read(message)).collect();
    gone(
        &pages
            .into_iter()
            .map(|page| (secs(0), page))
            .collect::<Vec<_>>(),
    );
    assert!(link.runs(secs(600)).is_empty());
    assert!(link.own.stop().is_empty());

    // Nothing is said for longer than it is there.
    let mut link = Link::settled(&[plug(Instant::now() + secs(60))]);
    link.now += secs(10);
    link.hears(
        neighbour(9),
        &question(&[(INSTANCE, Rtype::SRV)], &[], false),
    );
    let (_, page) = &link.runs(secs(1))[0];
    assert!((44..=46).contains(&page.answers[0].ttl), "{page:?}");
}

#[test]
fn a_change_is_said_in_place_of_what_was_and_a_renewal_isnt_said() {
    let start = Instant::now();
    let mut link = Link::settled(&[plug(start + secs(7200))]);
    link.registers(&[plug(start + secs(7300))]);
    assert!(link.runs(secs(60)).is_empty());
    let mut moved = plug(start + secs(7400));
    moved.addresses = vec![address(8), address(7)];
    moved.subtypes.clear();
    link.registers(&[moved]);
    let sent = link.runs(secs(60));
    // Its name is its own still, so it isn't asked for.
    assert!(sent.iter().all(|(_, page)| page.answer), "{sent:?}");
    let now: Vec<&Line> = sent
        .iter()
        .flat_map(|(_, page)| &page.answers)
        .filter(|line| line.says.starts_with("AAAA"))
        .collect();
    // Both at once, or the second would have the first forgotten.
    assert_eq!(now.len(), 4, "{sent:#?}");
    assert!(now.iter().all(|line| line.flush && line.ttl == TTL));
    let sub = format!("_I0A1B2C3D4E5F6071._sub._matter._tcp.local PTR {INSTANCE}");
    let taken = sent.iter().flat_map(|(_, page)| &page.answers);
    let taken: Vec<_> = taken.filter(|line| line.ttl == 0).collect();
    assert_eq!(taken.len(), 2);
    let said = format!("{} {}", taken[0].owner, taken[0].says);
    assert_eq!(said, sub);
    assert_eq!(link.asks("1234567890ABCDEF.local", Rtype::AAAA).len(), 2);
}

/// A link where another answers each time the plug's name is asked for: twice,
/// as the first may have been on its way before.
fn lost() -> Link {
    let mut link = Link::with(&[plug(Instant::now() + secs(90_000))]);
    // What it says before it is asked is no answer.
    link.hears(neighbour(2), &answer(&elsewhere(9)));
    link.runs(ms(300));
    link.hears(neighbour(2), &answer(&elsewhere(9)));
    assert_eq!(link.count(), (0, 0));
    assert_eq!(link.runs(ms(900)).len(), 2, "the host's own name");
    assert_eq!(link.runs(ms(200)).len(), 1, "both");
    link.hears(neighbour(2), &answer(&elsewhere(9)));
    assert_eq!(link.count(), (0, 1));
    link
}

/// What another device or machine is called on the link is its own, whoever
/// registers it, and Jadpo looks now and then whether it is still.
#[test]
fn a_name_something_answers_to_is_left_to_it() {
    let mut link = lost();
    assert!(link.runs(secs(30)).iter().all(|(_, page)| !page.answer));
    assert_eq!(link.count(), (0, 1));
    assert!(link.asks(INSTANCE, Rtype::ANY).is_empty());
    // It is asked for, claiming nothing, ever less as long as it answers.
    let mut asked = Vec::new();
    while link.now < link.start + secs(20_000) {
        for (at, page) in link.runs(secs(1)) {
            assert!(!page.answer && page.authority.is_empty(), "{page:?}");
            assert_eq!(page.questions, [format!("{INSTANCE} ANY")]);
            asked.push(at);
            link.hears(neighbour(2), &answer(&elsewhere(9)));
        }
    }
    assert!((8..=12).contains(&asked.len()), "{asked:?}");
    // Gone without a word, it is Jadpo's to say.
    let sent = link.runs(secs(3700));
    let claims = sent.iter().filter(|(_, page)| !page.authority.is_empty());
    assert_eq!(claims.count(), 3);
    assert_eq!(link.asks(INSTANCE, Rtype::SRV), [PLACE]);
    assert_eq!(link.count(), (1, 0));
}

#[test]
fn a_name_that_is_given_up_is_taken_at_once() {
    let mut link = lost();
    link.runs(secs(10));
    let mut gone = elsewhere(9);
    gone.iter_mut().for_each(|(_, ttl)| *ttl = 0);
    link.hears(neighbour(2), &answer(&gone));
    link.runs(secs(6));
    assert_eq!(link.asks(INSTANCE, Rtype::SRV), [PLACE]);
}

/// Another border router that asks for a device's name has it now.
#[test]
fn a_name_another_claims_goes_to_it_and_comes_back_with_the_device() {
    let start = Instant::now();
    let mut link = Link::settled(&[plug(start + secs(7200))]);
    for claims in [elsewhere(9), {
        // The very same, too.
        let place = Data::Place {
            port: 5540,
            host: name("1234567890ABCDEF.local"),
        };
        vec![
            theirs(INSTANCE, place, 120),
            theirs(INSTANCE, Data::Text(b"\x08SII=5000".to_vec()), 120),
        ]
    }] {
        assert_eq!(link.count(), (1, 0));
        link.now += secs(5);
        link.hears(neighbour(2), &claim(&claims));
        assert_eq!(link.count(), (0, 1));
        // Nothing is said in its way: no answer, and nothing taken back.
        let sent = link.runs(secs(59));
        assert!(sent.is_empty(), "{sent:?}");
        // The device is back, as it says itself.
        let renewed = plug(link.now + secs(7200));
        link.registers(&[renewed]);
        let sent = link.runs(secs(5));
        let claims = sent.iter().filter(|(_, page)| !page.authority.is_empty());
        assert_eq!(claims.count(), 3, "{sent:?}");
        assert_eq!(link.count(), (1, 0));
    }
    // A question for the name isn't a claim to it.
    link.hears(
        neighbour(2),
        &question(&[(INSTANCE, Rtype::ANY)], &[], false),
    );
    assert_eq!(link.count(), (1, 0));
}

/// What the one that has the name answered a moment before it gave it up is
/// heard after.
#[test]
fn an_answer_on_its_way_costs_a_returning_device_a_second_and_no_more() {
    let mut link = Link::settled(&[plug(Instant::now() + secs(7200))]);
    link.hears(neighbour(2), &claim(&elsewhere(9)));
    link.runs(secs(10));
    link.registers(&[plug(link.now + secs(7200))]);
    link.hears(neighbour(2), &answer(&elsewhere(9)));
    assert!(!link.runs(ms(260)).is_empty());
    link.hears(neighbour(2), &answer(&elsewhere(9)));
    link.runs(secs(2));
    assert_eq!(link.count(), (1, 0));
}

#[test]
fn of_two_that_ask_at_once_the_later_word_goes_on() {
    for (port, waits) in [(5539, false), (5540, false), (5541, true)] {
        let mut link = Link::with(&[plug(Instant::now() + secs(7200))]);
        let before = link.runs(ms(300)).len();
        assert!(before > 0);
        let text = Data::Text(b"\x08SII=5000".to_vec());
        let place = Data::Place {
            port,
            host: name("1234567890ABCDEF.local"),
        };
        // In any order.
        link.hears(
            neighbour(2),
            &claim(&[theirs(INSTANCE, place, 120), theirs(INSTANCE, text, 120)]),
        );
        let sent = link.runs(ms(900));
        let asks = |page: &Page| page.questions.contains(&format!("{INSTANCE} ANY"));
        let asked = sent.iter().any(|(_, page)| asks(page));
        assert_eq!(asked, !waits, "{port}: {sent:?}");
        // Nobody answers, so it is Jadpo's in the end.
        link.runs(secs(4));
        assert_eq!(link.count(), (1, 0));
    }
}

#[test]
fn what_another_says_wrongly_of_a_name_has_it_asked_for_again() {
    let mut link = Link::settled(&[plug(Instant::now() + secs(7200))]);
    // The same word, in any case, or of another kind, is no conflict.
    let same = Data::Place {
        port: 5540,
        host: name("1234567890abcdef.LOCAL"),
    };
    link.hears(neighbour(2), &answer(&[theirs(INSTANCE, same, 120)]));
    let other = Data::Address(address(1));
    link.hears(neighbour(2), &answer(&[theirs(INSTANCE, other, 120)]));
    assert!(link.runs(secs(5)).is_empty());
    // One once: it is asked for again, and nobody has it.
    link.hears(neighbour(2), &answer(&elsewhere(9)));
    assert_eq!(link.count(), (0, 0));
    let sent = link.runs(secs(5));
    let asked = sent.iter().filter(|(_, page)| !page.answer).count();
    assert_eq!((asked, link.count()), (3, (1, 0)));
    // Twice, somebody means it.
    link.hears(neighbour(2), &answer(&elsewhere(9)));
    assert_eq!(link.count(), (0, 1));
    assert!(link.runs(secs(30)).is_empty());
}

/// As another border router does that had the device before.
#[test]
fn what_another_takes_back_is_said_again() {
    let mut link = Link::settled(&[plug(Instant::now() + secs(7200))]);
    let place = Data::Place {
        port: 5540,
        host: name("1234567890ABCDEF.local"),
    };
    link.hears(neighbour(2), &answer(&[theirs(INSTANCE, place, 0)]));
    let sent = link.runs(secs(1));
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1.answers[0].ttl, TTL);
    assert!(sent[0].1.all().contains(&PLACE.to_string()));
    assert!(link.runs(secs(60)).is_empty());
}

/// Two of Jadpo's border routers told of one device, on one link for a day:
/// one says it at any time, and they don't take it from each other but when
/// the device moves.
#[test]
fn two_border_routers_dont_fight_over_a_device() {
    let start = Instant::now();
    let mut now = start;
    let mut both = [1, 2].map(|seed| Publisher::new(MACHINE, seed, start));
    let day = secs(86_400);
    let lasts = start + day * 2;
    both[0].devices((range(), None), &[plug(lasts)], now);
    let mut packets = 0;
    let mut told = false;
    let mut handovers = 0;
    let mut has = [false; 2];
    while now < start + day {
        // The device goes to the second, which says it elsewhere.
        if !told && now >= start + secs(600) {
            told = true;
            let mut moved = plug(lasts);
            moved.port = 6000;
            both[1].devices((range(), None), &[moved], now);
        }
        for own in 0..2 {
            while let Some(sending) = both[own].poll(now) {
                packets += 1;
                both[1 - own].heard(neighbour(2), Place::Link, &sending.message, now);
            }
        }
        let count = [0, 1].map(|own: usize| both[own].count().devices == 1);
        assert!(count != [true, true], "both say it, {:?} in", now - start);
        if count != has && count != [false, false] {
            handovers += 1;
            has = count;
        }
        let next = both.iter().filter_map(Publisher::next).min();
        let next = next.unwrap_or(start + day).max(now + ms(1));
        now = if told {
            next
        } else {
            next.min(start + secs(600)).max(now + ms(1))
        };
    }
    assert_eq!(has, [false, true]);
    assert_eq!(handovers, 2);
    assert!(packets < 120, "{packets}");
}

#[test]
fn only_what_a_matter_device_registers_is_said() {
    let later = Instant::now() + secs(7200);
    let with = |change: &dyn Fn(&mut Registered)| {
        let mut one = plug(later);
        change(&mut one);
        one
    };
    let elsewhere: [&str; 5] = [
        "fe80::5",
        "fd11::5",
        "192.0.2.1",
        "2001:db8::5",
        "fd11:0:0:2::5",
    ];
    let addresses = elsewhere.iter().map(|text| match text.parse().unwrap() {
        std::net::IpAddr::V4(v4) => v4.to_ipv6_mapped(),
        std::net::IpAddr::V6(v6) => v6,
    });
    let addresses: Vec<Ipv6Addr> = addresses.collect();
    for refused in [
        with(&|one| one.host = None),
        // This machine is called so.
        with(&|one| one.host = Some("HOME-server".to_string())),
        with(&|one| one.instance = "0A1B2C3D4E5F6071".to_string()),
        with(&|one| one.instance = "0A1B2C3D4E5F607-00000000000000005".to_string()),
        with(&|one| one.kind = Kind::Commissionable),
        with(&|one| one.port = 0),
        with(&|one| one.addresses = addresses.clone()),
        with(&|one| one.until = Instant::now() - ms(1)),
    ] {
        let refused = [refused];
        let mut link = Link::with(&refused);
        assert!(link.runs(secs(10)).is_empty(), "{refused:?}");
        assert_eq!(link.count(), (0, 0));
    }
    let mut all = addresses;
    all.push(address(5));
    let mut link = Link::settled(&[with(&|one| one.addresses = all.clone())]);
    assert_eq!(link.asks("1234567890ABCDEF.local", Rtype::ANY), [AT]);
}

/// One device with services enough for all that are published leaves the
/// rest theirs, however late they come.
#[test]
fn a_device_with_many_services_leaves_room_for_the_others() {
    let mut link = Link::new();
    let until = link.now + secs(7200);
    let one = |number: usize, host: String| {
        let mut one = plug(until);
        one.instance = format!("0A1B2C3D4E5F6071-{number:016X}");
        one.host = Some(host);
        one
    };
    let mut all: Vec<Registered> = (0..SERVICES)
        .map(|number| one(number, format!("{:016X}", number / 32)))
        .collect();
    all.push(one(0xFFFF, "EEEEEEEEEEEEEEEE".to_string()));
    link.registers(&all);
    link.runs(secs(300));
    for number in [0, 0xFFFF] {
        let name = format!("0A1B2C3D4E5F6071-{number:016X}._matter._tcp.local");
        assert_eq!(link.asks(&name, Rtype::SRV).len(), 1, "{number}");
    }
}

/// What a device says is at Jadpo's own address on the Thread network
/// isn't said.
#[test]
fn jadpos_own_address_is_no_devices() {
    let mut link = Link::new();
    let mut both = plug(link.now + secs(7200));
    both.addresses.push(address(0xAA));
    let mut alone = lamp(link.now + secs(7200));
    alone.addresses = vec![address(0xAA)];
    link.registers(&[both, alone]);
    let sent = link.runs(secs(5));
    let said: Vec<String> = sent.iter().flat_map(|(_, page)| page.all()).collect();
    assert!(said.iter().any(|line| line.ends_with("AAAA fd11:0:0:1::5")));
    let own = |line: &String| line.contains("::aa") || line.contains(LAMP);
    assert!(!said.iter().any(own), "{said:?}");
}

#[test]
fn a_resolver_that_isnt_mdns_is_answered_alone_on_the_link() {
    let mut link = Link::settled(&[plug(Instant::now() + secs(7200))]);
    let from: SocketAddr = (Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 9), 40_000).into();
    let mut asked = question(&[("_matter._tcp.local", Rtype::PTR)], &[], false);
    asked[..2].copy_from_slice(&[0xAB, 0xCD]);
    // As DNS asks.
    let class = asked.len() - 2;
    asked[class] = 0;
    link.own.heard(from, Place::Beyond, &asked, link.now);
    assert!(link.sends(secs(1)).is_empty(), "from off the link");
    link.hears(from, &asked);
    let sent = link.sends(ms(1));
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1.to, To::One(from));
    let page = Page::read(&sent[0].1.message);
    assert_eq!((page.id, page.answer), (0xABCD, true));
    assert_eq!(page.questions, ["_matter._tcp.local PTR"]);
    for line in page.answers.iter().chain(&page.beside) {
        assert!(!line.flush && line.ttl <= LEGACY_TTL, "{line:?}");
    }
    for beside in [PLACE, TEXT, AT] {
        assert!(page.all().contains(&beside.to_string()), "{page:?}");
    }
    // It can say nothing, and names Jadpo doesn't have aren't answered.
    link.hears(from, &answer(&elsewhere(9)));
    assert_eq!(link.count(), (1, 0));
    link.hears(
        from,
        &question(&[("_hap._udp.local", Rtype::PTR)], &[], false),
    );
    assert!(link.sends(secs(5)).is_empty());
    // However fast it asks, for however long.
    let mut answered = 0;
    for _ in 0..10_000 {
        link.hears(from, &asked);
        answered += link.sends(ms(1)).len();
    }
    let most = 10_000 / EVERY.as_millis() as usize + REPLIES_AT_ONCE as usize;
    assert!(answered <= most + 1, "{answered}");
}

#[test]
fn however_fast_it_is_asked_each_record_is_said_once_a_second() {
    let mut link = Link::settled(&[plug(Instant::now() + secs(7200))]);
    link.now += secs(2);
    let mut said = Vec::new();
    for turn in 0..5_000 {
        let asked = if turn % 2 == 0 {
            question(&[(INSTANCE, Rtype::SRV)], &[], false)
        } else {
            question(&[("_matter._tcp.local", Rtype::PTR)], &[], false)
        };
        link.hears(neighbour(9), &asked);
        said.extend(link.runs(ms(1)));
    }
    for own in [PLACE, TEXT, AT] {
        let own = own.to_string();
        let times = said.iter().filter(|(_, page)| page.all().contains(&own));
        let times: Vec<Duration> = times.map(|(at, _)| *at).collect();
        assert!(times.len() >= 4, "{own}: {times:?}");
        for pair in times.windows(2) {
            assert!(pair[1] - pair[0] >= secs(1), "{own}: {times:?}");
        }
    }
    assert!(said.len() <= 14, "{}", said.len());
}

/// As many devices as there is room for, and one of them that never rests.
/// However it comes to be said again: the fuzz target found both.
#[test]
fn a_change_repeats_nothing_said_within_a_second() {
    let later = Instant::now() + secs(7200);
    let mut two = plug(later);
    two.addresses.push(address(6));
    let mut link = Link::settled(&[two]);
    let is_there = |page: &Page| page.all().contains(&AT.to_string());

    // One of two addresses goes, and a port changes, just after all were
    // said.
    link.hears(
        neighbour(9),
        &question(&[("1234567890ABCDEF.local", Rtype::AAAA)], &[], false),
    );
    let said = link.runs(ms(130)).iter().any(|(_, page)| is_there(page));
    assert!(said, "asked for");
    let mut one = plug(later);
    one.port = 5541;
    link.registers(&[one]);
    let sent = link.runs(ms(700));
    let place = PLACE.replace("5540", "5541");
    assert!(sent.iter().any(|(_, page)| page.all().contains(&place)));
    assert!(!sent.iter().any(|(_, page)| is_there(page)), "{sent:#?}");
    assert!(link.runs(ms(500)).iter().any(|(_, page)| is_there(page)));

    // Given up, and back as soon as may be.
    link.runs(secs(10));
    link.asks("1234567890ABCDEF.local", Rtype::AAAA);
    let before = link.now;
    link.hears(
        neighbour(9),
        &question(&[("1234567890ABCDEF.local", Rtype::AAAA)], &[], false),
    );
    assert!(link.runs(ms(1)).iter().any(|(_, page)| is_there(page)));
    link.hears(neighbour(2), &claim(&elsewhere(9)));
    let mut back = plug(later + secs(9));
    back.port = 5541;
    link.registers(&[back]);
    let sent = link.runs(secs(5));
    let (first, _) = sent.iter().find(|(_, page)| is_there(page)).unwrap();
    assert!(link.start + *first >= before + secs(1));
}

#[test]
fn a_crowd_is_said_in_few_packets_and_one_device_cant_flood_the_link() {
    let later = Instant::now() + secs(7200);
    let device = |at: usize| {
        let mut one = plug(later);
        one.instance = format!("0A1B2C3D4E5F6071-{at:016X}");
        one.host = Some(format!("{:016X}", at / 4));
        one.addresses = vec![address(at as u64 / 4 + 1)];
        one.text = [&[250][..], &[b'x'; 250]].concat();
        one
    };
    let mut all: Vec<Registered> = (0..SERVICES + 50).map(device).collect();
    let mut link = Link::with(&all);
    let sent = link.runs(secs(180));
    // More than there is room for, so some have fewer, and none has none.
    let devices = all.len().div_ceil(4);
    assert_eq!(link.count(), (devices, 0));
    let within = |sent: &[(Duration, Page)], window: Duration| {
        let most = AT_ONCE as usize + (window.as_millis() / EVERY.as_millis()) as usize;
        for (at, (from, _)) in sent.iter().enumerate() {
            let in_window = sent[at..].iter().take_while(|(to, _)| *to - *from < window);
            assert!(in_window.count() <= most + 1);
        }
    };
    within(&sent, secs(1));
    within(&sent, secs(10));
    // Everything there is, asked for at once by everyone.
    link.now += secs(2);
    for asker in 0..50 {
        let asked = question(&[("_matter._tcp.local", Rtype::PTR)], &[], false);
        link.hears(neighbour(20 + asker), &asked);
    }
    let sent = link.runs(secs(5));
    let named: std::collections::BTreeSet<String> = sent
        .iter()
        .flat_map(|(_, page)| page.answers.clone())
        .map(|line| line.says)
        .collect();
    assert_eq!(named.len(), SERVICES);
    assert!(sent.len() < 40, "{}", sent.len());

    // One changes with each message it can send, for half a minute.
    let mut packets = 0;
    for turn in 0..300_u16 {
        all[3].port = 1 + turn % 2;
        all[3].instance = format!("0A1B2C3D4E5F6071-{:016X}", 0xF000 + usize::from(turn));
        link.registers(&all);
        packets += link.runs(ms(100)).len();
    }
    assert!(packets < 100, "{packets}");
    assert_eq!(link.count().0, devices);
}

#[test]
fn nothing_that_is_no_message_is_heard() {
    let mut link = Link::settled(&[plug(Instant::now() + secs(7200))]);
    let whole = answer(&elsewhere(9));
    for length in 0..whole.len() {
        link.hears(neighbour(2), &whole[..length]);
    }
    let mut refused = whole.clone();
    // Another kind of message, and an error.
    for (at, byte) in [(2, 0x84 | 1 << 3), (3, 3)] {
        refused[at] = byte;
        link.hears(neighbour(2), &refused);
        refused[at] = whole[at];
    }
    assert_eq!(link.count(), (1, 0));
    link.hears(neighbour(2), &whole);
    assert_eq!(link.count(), (0, 0));
}
