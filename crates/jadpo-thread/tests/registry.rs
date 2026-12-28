//! The service registration server (area 11, "Through a radio of Jadpo's
//! own"; chunk MT13): updates as a Thread device signs them, and those
//! nobody should send.

use std::net::Ipv6Addr;
use std::time::{Duration, Instant};

use jadpo_thread::srp::{
    HOSTS_MAX, Kind, NAMES_MAX, Registry, SERVICES_MAX, SUBTYPES_MAX, TEXT_MAX,
};
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};

const DEVICE: &str = "0A1B2C3D4E5F6071-0000000000000005._matter._tcp";
const TYPE: &str = "_matter._tcp";

const OK: u8 = 0;
const FORMERR: u8 = 1;
const SERVFAIL: u8 = 2;
const REFUSED: u8 = 5;
const YXDOMAIN: u8 = 6;
const NOTAUTH: u8 = 9;

const A: u16 = 1;
const PTR: u16 = 12;
const TXT: u16 = 16;
const KEY: u16 = 25;
const AAAA: u16 = 28;
const SRV: u16 = 33;
const ANY: u16 = 255;
const IN: u16 = 1;
const NONE: u16 = 254;

fn key() -> SigningKey {
    loop {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).unwrap();
        if let Ok(key) = SigningKey::from_slice(&bytes) {
            return key;
        }
    }
}

/// `text`, in the zone.
fn name(text: &str) -> Vec<u8> {
    let whole = format!("{text}.default.service.arpa");
    let mut out = Vec::new();
    for label in whole.split('.').filter(|label| !label.is_empty()) {
        out.push(u8::try_from(label.len()).unwrap());
        out.extend(label.as_bytes());
    }
    out.push(0);
    out
}

/// The same, its zone said where the message says it first.
fn compressed(text: &str) -> Vec<u8> {
    let zone = name("").len();
    let mut out = name(text);
    out.truncate(out.len() - zone);
    out.extend([0xC0, 12]);
    out
}

fn record(owner: &str, kind: u16, class: u16, data: &[u8]) -> Vec<u8> {
    let mut out = name(owner);
    out.extend(kind.to_be_bytes());
    out.extend(class.to_be_bytes());
    out.extend(if class == IN { 7200_u32 } else { 0 }.to_be_bytes());
    out.extend(u16::try_from(data.len()).unwrap().to_be_bytes());
    out.extend(data);
    out
}

/// An address on the network, as `on_network` below has it.
fn address(last: u16) -> Ipv6Addr {
    Ipv6Addr::new(0xFD11, 0, 0, 0, 0, 0, 0, last)
}

fn on_network(address: &Ipv6Addr) -> bool {
    address.segments()[0] == 0xFD11
}

/// An update being written, before it is signed.
struct Update {
    zone: Vec<u8>,
    records: Vec<Vec<u8>>,
    lease: Vec<u8>,
}

impl Update {
    fn empty() -> Update {
        let mut zone = name("");
        zone.extend([0, 6, 0, 1]);
        Update {
            zone,
            records: Vec::new(),
            lease: Vec::new(),
        }
        .leased(7200, 86400)
    }

    /// `host`'s registration at `address`, with no services yet.
    fn of(host: &str, by: &SigningKey, address: Ipv6Addr) -> Update {
        Update::empty()
            .with(record(host, ANY, ANY, &[]))
            .with(record(host, AAAA, IN, &address.octets()))
            .with(record(host, KEY, IN, &key_data(by)))
    }

    fn with(mut self, record: Vec<u8>) -> Update {
        self.records.push(record);
        self
    }

    fn service(self, host: &str, instance: &str, of: &str, port: u16) -> Update {
        self.service_with(host, instance, of, port, b"\x08SII=5000")
    }

    fn service_with(self, host: &str, instance: &str, of: &str, port: u16, text: &[u8]) -> Update {
        let mut place = vec![0; 4];
        place.extend(port.to_be_bytes());
        place.extend(name(host));
        self.with(record(of, PTR, IN, &name(instance)))
            .with(record(instance, ANY, ANY, &[]))
            .with(record(instance, SRV, IN, &place))
            .with(record(instance, TXT, IN, text))
    }

    fn leased(mut self, secs: u32, key_secs: u32) -> Update {
        self.lease = [secs.to_be_bytes(), key_secs.to_be_bytes()].concat();
        self
    }

    fn signed(&self, by: &SigningKey) -> Vec<u8> {
        self.signed_as(by, "signer")
    }

    fn signed_as(&self, by: &SigningKey, signer: &str) -> Vec<u8> {
        let count = u16::try_from(self.records.len()).unwrap().to_be_bytes();
        let mut message = vec![0x12, 0x34, 5 << 3, 0, 0, 1, 0, 0, count[0], count[1], 0, 1];
        message.extend(&self.zone);
        message.extend(self.records.concat());
        let length = u16::try_from(self.lease.len()).unwrap();
        message.extend([0, 0, 41, 4, 208, 0, 0, 0, 0]);
        message.extend((length + 4).to_be_bytes());
        message.extend([0, 2]);
        message.extend(length.to_be_bytes());
        message.extend(&self.lease);

        let mut fields = vec![0, 0, 13, 0];
        fields.extend([0; 14]);
        fields.extend(name(signer));
        let signature: Signature = by.sign(&[&fields[..], &message].concat());
        fields.extend(signature.to_bytes());
        message[11] = 2;
        message.extend([0, 0, 24, 0, 255, 0, 0, 0, 0]);
        message.extend(u16::try_from(fields.len()).unwrap().to_be_bytes());
        message.extend(fields);
        message
    }
}

fn key_data(by: &SigningKey) -> Vec<u8> {
    let point = by.verifying_key().to_sec1_point(false);
    let mut data = vec![2, 0, 3, 13];
    data.extend(&point.as_bytes()[1..]);
    data
}

/// The answer's code, once the rest of it is as it should be.
fn code(answer: Option<Vec<u8>>) -> u8 {
    let answer = answer.unwrap();
    assert_eq!(answer[..3], [0x12, 0x34, 0x80 | 5 << 3]);
    if answer[3] != OK {
        assert_eq!(answer.len(), 12);
    }
    answer[3]
}

fn plug(by: &SigningKey) -> Update {
    Update::of("plug", by, address(1)).service("plug", DEVICE, TYPE, 5540)
}

#[test]
fn a_device_registers_where_it_is_and_takes_it_back() {
    let (mut registry, now, own) = (Registry::default(), Instant::now(), key());
    let answer = registry.update(&plug(&own).signed(&own), now, on_network);
    let answer = answer.unwrap();
    // The lease it asked for, granted in the form it was asked in.
    let lease = [
        &[0, 2, 0, 8][..],
        &7200_u32.to_be_bytes(),
        &86400_u32.to_be_bytes(),
    ]
    .concat();
    assert!(answer.ends_with(&lease), "{answer:?}");
    assert_eq!(answer[4..12], [0, 0, 0, 0, 0, 0, 0, 1]);
    let found = registry.matter(now);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].instance, "0A1B2C3D4E5F6071-0000000000000005");
    assert_eq!(found[0].kind, Kind::Operational);
    assert_eq!(found[0].port, 5540);
    assert_eq!(found[0].addresses, [address(1)]);
    assert_eq!(found[0].text, b"\x08SII=5000");

    // Said again elsewhere, it is where it says last.
    let moved = Update::of("plug", &own, address(2)).service("plug", DEVICE, TYPE, 5541);
    assert_eq!(
        code(registry.update(&moved.signed(&own), now, on_network)),
        OK
    );
    let found = registry.matter(now);
    assert_eq!(
        (found[0].port, &found[0].addresses[..]),
        (5541, &[address(2)][..])
    );

    // One service taken back, by its type's record in class NONE.
    let gone = Update::of("plug", &own, address(2))
        .with(record(TYPE, PTR, NONE, &name(DEVICE)))
        .with(record(DEVICE, ANY, ANY, &[]));
    assert_eq!(
        code(registry.update(&gone.signed(&own), now, on_network)),
        OK
    );
    assert!(registry.matter(now).is_empty());

    // And all of it, with a lease of nothing.
    assert_eq!(
        code(registry.update(&plug(&own).signed(&own), now, on_network)),
        OK
    );
    let leaving = plug(&own).leased(0, 0);
    assert_eq!(
        code(registry.update(&leaving.signed(&own), now, on_network)),
        OK
    );
    assert!(registry.matter(now).is_empty());
    assert_eq!(registry.ends(), None);
}

#[test]
fn a_device_to_be_paired_is_found_by_its_subtypes_type() {
    let (mut registry, now, own) = (Registry::default(), Instant::now(), key());
    let instance = "0011223344556677._matterc._udp";
    let update = Update::of("bulb", &own, address(3))
        .service("bulb", instance, "_matterc._udp", 5540)
        .with(record(
            "_L3840._sub._matterc._udp",
            PTR,
            IN,
            &name(instance),
        ))
        // An IPv4 address is of no use here, and refuses nothing.
        .with(record("bulb", A, IN, &[192, 0, 2, 1]));
    assert_eq!(
        code(registry.update(&update.signed(&own), now, on_network)),
        OK
    );
    let found = registry.matter(now);
    assert_eq!(found[0].kind, Kind::Commissionable);
    assert_eq!(found[0].instance, "0011223344556677");
    // Another type's service is kept, and isn't Matter's.
    let other =
        Update::of("bulb", &own, address(3)).service("bulb", "a._coap._udp", "_coap._udp", 1);
    assert_eq!(
        code(registry.update(&other.signed(&own), now, on_network)),
        OK
    );
    assert_eq!(registry.matter(now).len(), 1);
}

/// What the home's network is told of a device (chunk MT18).
#[test]
fn a_device_is_kept_with_its_own_name_its_subtypes_and_how_long() {
    let (mut registry, now, own) = (Registry::default(), Instant::now(), key());
    // Short, so that an update has room for more subtypes than are kept.
    let instance = "0A._matterc._udp";
    let points = |update: Update, subtypes: &[String]| {
        subtypes.iter().fold(update, |update, of| {
            let mut point = compressed(&format!("{of}._sub._matterc._udp"));
            let found = compressed(instance);
            point.extend([0, 12, 0, 1, 0, 0, 0, 60, 0]);
            point.push(u8::try_from(found.len()).unwrap());
            update.with([point, found].concat())
        })
    };
    let own_names =
        |names: &[&str]| -> Vec<String> { names.iter().map(|name| (*name).to_string()).collect() };
    let paired = |host: &str| {
        let update = Update::of(host, &own, address(1));
        update.service(host, instance, "_matterc._udp", 5540)
    };
    let mut kept = |update: &Update| {
        let answer = registry.update(&update.signed(&own), now, on_network);
        assert_eq!(code(answer), OK);
        let mut found = registry.matter(now);
        assert_eq!(found.len(), 1);
        found.remove(0)
    };
    let device = "02A1B2FFFE3C4D5E";
    let one = kept(&points(paired(device), &own_names(&["_L3840", "_S15"])));
    assert_eq!(one.host.as_deref(), Some(device));
    assert_eq!(one.subtypes, ["_L3840", "_S15"]);
    assert_eq!(one.until, now + Duration::from_secs(7200));

    // Said again with others, those are all it has, for as long as it said.
    let again = points(paired(device), &own_names(&["_CM"])).leased(600, 86400);
    let one = kept(&again);
    assert_eq!(one.subtypes, ["_CM"]);
    assert_eq!(one.until, now + Duration::from_secs(600));

    // As many as a Matter device has, of letters and digits, each once.
    let many: Vec<String> = (0..=SUBTYPES_MAX).map(|at| format!("_L{at}")).collect();
    let one = kept(&points(paired(device), &many));
    assert_eq!(one.subtypes, many[..SUBTYPES_MAX]);
    let long = format!("_{}", "x".repeat(40));
    let odd = own_names(&["_l3840", "_L3840", "printer", "_", "_a b", &long]);
    let one = kept(&points(paired(device), &odd));
    assert_eq!(one.subtypes, ["_l3840"]);
}

/// Another name is nobody's on the home's network.
#[test]
fn a_host_not_named_as_matter_names_one_is_kept_without_its_name() {
    for (host, is_kept) in [
        ("02a1b2fffe3c4d5e", true),
        ("02A1B23C4D5E", true),
        ("printer", false),
        ("02A1B2FFFE3C4D5", false),
        ("02A1B2FFFE3C4D5G", false),
    ] {
        let (mut registry, now, own) = (Registry::default(), Instant::now(), key());
        let update = Update::of(host, &own, address(1)).service(host, DEVICE, TYPE, 5540);
        let answer = registry.update(&update.signed(&own), now, on_network);
        assert_eq!(code(answer), OK);
        let found = registry.matter(now);
        assert_eq!(found[0].host.as_deref(), is_kept.then_some(host));
    }
}

#[test]
fn a_name_is_its_first_keys_until_its_key_lease_ends() {
    let (mut registry, now) = (Registry::default(), Instant::now());
    let (own, other) = (key(), key());
    let short = plug(&own).leased(60, 600);
    assert_eq!(
        code(registry.update(&short.signed(&own), now, on_network)),
        OK
    );
    let host = Update::of("plug", &other, address(9));
    let service = Update::of("thief", &other, address(9)).service("thief", DEVICE, TYPE, 1);
    // Names are the same in any case.
    let shouted = Update::of("PLUG", &other, address(9));
    let leaving = plug(&other).leased(0, 0);
    let after = now + Duration::from_secs(61);
    for at in [now, after] {
        for theirs in [&host, &service, &shouted, &leaving] {
            let answer = registry.update(&theirs.signed(&other), at, on_network);
            assert_eq!(code(answer), YXDOMAIN);
        }
    }
    // The lease over, it is found no more, though its name is still held.
    assert!(registry.matter(after).is_empty());
    let free = now + Duration::from_secs(601);
    assert_eq!(
        code(registry.update(&service.signed(&other), free, on_network)),
        OK
    );
    assert_eq!(registry.matter(free)[0].addresses, [address(9)]);
}

/// A device's address is its own while it is registered there: another key
/// says nothing of it, however it names itself, and so opens nothing to the
/// home at it. One that was reset, and has a new key, waits for its own old
/// lease at most, not for as long as its name is held.
#[test]
fn an_address_is_its_first_keys_until_its_lease_ends() {
    let (mut registry, now) = (Registry::default(), Instant::now());
    let (first, second) = (key(), key());
    let update = plug(&first).leased(3600, 86400).signed(&first);
    assert_eq!(code(registry.update(&update, now, on_network)), OK);
    let instance = "0A1B2C3D4E5F6071-0000000000000666._matter._tcp";
    let of = |own: &SigningKey| {
        Update::of("other", own, address(1)).service("other", instance, TYPE, 7000)
    };
    let theirs = of(&second).signed(&second);
    let there = |registry: &Registry, at: Instant| -> Vec<(u16, Vec<Ipv6Addr>)> {
        let found = registry.matter(at).into_iter();
        found.map(|one| (one.port, one.addresses)).collect()
    };
    let soon = now + Duration::from_secs(3599);
    for at in [now, soon] {
        let answer = registry.update(&theirs, at, on_network);
        assert_eq!(code(answer), REFUSED);
        assert_eq!(there(&registry, at), [(5540, vec![address(1)])]);
    }
    // At an address of its own beside it, it is there alone.
    let both = of(&second).with(record("other", AAAA, IN, &address(2).octets()));
    let answer = registry.update(&both.signed(&second), now, on_network);
    assert_eq!(code(answer), OK);
    let expected = [(5540, vec![address(1)]), (7000, vec![address(2)])];
    assert_eq!(there(&registry, now), expected);
    // The lease ends, though the first's name is held for a day.
    let later = now + Duration::from_secs(3601);
    assert_eq!(code(registry.update(&theirs, later, on_network)), OK);
    assert_eq!(there(&registry, later), [(7000, vec![address(1)])]);
    let update = plug(&first).signed(&first);
    assert_eq!(code(registry.update(&update, later, on_network)), REFUSED);
    // And it is anybody's as soon as it is taken back.
    let gone = of(&second).leased(0, 86400).signed(&second);
    assert_eq!(code(registry.update(&gone, later, on_network)), OK);
    assert_eq!(code(registry.update(&update, later, on_network)), OK);
}

/// One device at one address doesn't take the room there is for all.
#[test]
fn an_address_has_few_names() {
    let (mut registry, now, own) = (Registry::default(), Instant::now(), key());
    let mut named = |name: &str, by: &SigningKey, at: Ipv6Addr| {
        let update = Update::of(name, by, at).leased(97_200, 97_200);
        code(registry.update(&update.signed(by), now, on_network))
    };
    for number in 0..HOSTS_MAX {
        let expected = if number < NAMES_MAX { OK } else { REFUSED };
        let name = format!("host{number}");
        assert_eq!(named(&name, &own, address(1)), expected, "{number}");
        assert_ne!(named(&name, &key(), address(1)), OK, "{number}");
    }
    // Those it has are heard still, and so is anybody else.
    assert_eq!(named("host0", &own, address(1)), OK);
    let other = key();
    assert_eq!(named("plug", &other, address(2)), OK);
}

#[test]
fn nothing_unsigned_or_signed_by_another_is_kept() {
    let (mut registry, now) = (Registry::default(), Instant::now());
    let (own, other) = (key(), key());
    let whole = plug(&own).signed(&own);
    let by_another = plug(&own).signed(&other);
    assert_eq!(code(registry.update(&by_another, now, on_network)), REFUSED);
    // Any bit changed after it was signed, the count of records signed
    // among them, is refused or isn't an update at all.
    // The class and time to live of the signature's own record say nothing,
    // and aren't signed.
    let unsigned = whole.len() - (18 + name("signer").len() + 64) - 2 - 6;
    for at in (2..whole.len()).filter(|at| !(unsigned..unsigned + 6).contains(at)) {
        for bit in 0..8 {
            let mut changed = whole.clone();
            changed[at] ^= 1 << bit;
            if let Some(answer) = registry.update(&changed, now, on_network) {
                assert_ne!(answer[3], OK, "byte {at}, bit {bit}");
            }
        }
    }
    for length in 0..whole.len() {
        if let Some(answer) = registry.update(&whole[..length], now, on_network) {
            assert_ne!(answer[3], OK, "{length} bytes");
        }
    }
    let longer = [&whole[..], &[0]].concat();
    assert_eq!(code(registry.update(&longer, now, on_network)), FORMERR);
    assert!(registry.matter(now).is_empty());
    assert_eq!(registry.ends(), None);
    // A signer's name of any kind is signed with the rest.
    let named = plug(&own).signed_as(&own, "plug");
    assert_eq!(code(registry.update(&named, now, on_network)), OK);
}

#[test]
fn an_update_that_is_more_or_less_than_one_host_is_refused() {
    let own = key();
    let mut elsewhere = plug(&own);
    elsewhere.zone = [&name("")[..], &[0, 6, 0, 3]].concat();
    let host = || Update::of("plug", &own, address(1));
    let place = [&[0, 0, 0, 0, 0, 1][..], &name("plug")].concat();
    let cases = [
        ("another class", elsewhere, NOTAUTH),
        ("no host", Update::empty(), REFUSED),
        (
            "an address off the network",
            Update::of("plug", &own, "2001:db8::1".parse().unwrap()),
            REFUSED,
        ),
        (
            "another host's address",
            host().with(record("other", AAAA, IN, &address(2).octets())),
            REFUSED,
        ),
        (
            "two hosts",
            host().with(record("other", KEY, IN, &key_data(&own))),
            REFUSED,
        ),
        (
            "two keys",
            host().with(record("plug", KEY, IN, &key_data(&key()))),
            REFUSED,
        ),
        (
            "a service of another host",
            host().service("other", DEVICE, TYPE, 1),
            REFUSED,
        ),
        (
            "a service twice",
            host()
                .service("plug", DEVICE, TYPE, 1)
                .service("plug", DEVICE, TYPE, 2),
            REFUSED,
        ),
        (
            "a service of another type",
            host().service("plug", DEVICE, "_matterc._udp", 1),
            REFUSED,
        ),
        (
            "a service without its type",
            host()
                .with(record(DEVICE, ANY, ANY, &[]))
                .with(record(DEVICE, SRV, IN, &place))
                .with(record(DEVICE, TXT, IN, &[0])),
            REFUSED,
        ),
        (
            "a subtype of no service",
            host().with(record(
                "_L1._sub._matterc._udp",
                PTR,
                IN,
                &name("1._matterc._udp"),
            )),
            REFUSED,
        ),
        (
            "a service half said",
            host()
                .with(record(TYPE, PTR, IN, &name(DEVICE)))
                .with(record(DEVICE, ANY, ANY, &[]))
                .with(record(DEVICE, SRV, IN, &place)),
            REFUSED,
        ),
        (
            "text that isn't strings",
            host().service_with("plug", DEVICE, TYPE, 1, &[9, b'a']),
            FORMERR,
        ),
        (
            "too much text",
            host().service_with("plug", DEVICE, TYPE, 1, &[0; TEXT_MAX + 1]),
            REFUSED,
        ),
        (
            "a record of no use",
            host().with(record("plug", 13, IN, &[0, 0])),
            REFUSED,
        ),
    ];
    for (what, update, expected) in cases {
        let mut registry = Registry::default();
        let answer = registry.update(&update.signed(&own), Instant::now(), on_network);
        assert_eq!(code(answer), expected, "{what}");
        assert_eq!(registry.ends(), None, "{what}");
    }
}

#[test]
fn what_is_kept_and_for_how_long_is_bounded() {
    let (mut registry, now, own) = (Registry::default(), Instant::now(), key());
    // A lease of a second is granted thirty, and one of years 27 hours.
    for (asked, granted) in [
        ((1, 1), (30, 30)),
        ((u32::MAX, u32::MAX), (97_200, 680_400)),
    ] {
        let update = plug(&own).leased(asked.0, asked.1).signed(&own);
        let answer = registry.update(&update, now, on_network).unwrap();
        let (secs, key_secs): (u32, u32) = granted;
        let lease = [secs.to_be_bytes(), key_secs.to_be_bytes()].concat();
        assert!(answer.ends_with(&lease), "{answer:?}");
        assert_eq!(
            registry.ends(),
            Some(now + Duration::from_secs(secs.into()))
        );
    }
    // One host's services, over several updates.
    let mut kept = 1;
    let refused = loop {
        let instance = format!("{kept:X}-1._matter._tcp");
        let update = Update::of("plug", &own, address(1)).service("plug", &instance, TYPE, 1);
        match code(registry.update(&update.signed(&own), now, on_network)) {
            OK => kept += 1,
            code => break code,
        }
    };
    assert_eq!((refused, kept), (SERVFAIL, SERVICES_MAX));
    // Hosts, each with a key of its own.
    for number in 1..=HOSTS_MAX {
        let own = key();
        let at = address(u16::try_from(number).unwrap() + 1);
        let update = Update::of(&format!("host{number}"), &own, at).leased(60, 60);
        let expected = if number < HOSTS_MAX { OK } else { SERVFAIL };
        let answer = registry.update(&update.signed(&own), now, on_network);
        assert_eq!(code(answer), expected, "{number}");
    }
    // Those already here are heard still, and room comes back with time.
    assert_eq!(
        code(registry.update(&plug(&own).signed(&own), now, on_network)),
        OK
    );
    let later = now + Duration::from_secs(61);
    let update = Update::of("late", &own, address(2));
    assert_eq!(
        code(registry.update(&update.signed(&own), later, on_network)),
        OK
    );
}

/// A device takes a new name each time it can be paired, and gives the last
/// one back: its own registration outlasts any number of them.
#[test]
fn names_only_held_make_room_for_a_devices_next() {
    let (mut registry, now) = (Registry::default(), Instant::now());
    let (own, other) = (key(), key());
    let of = "_matterc._udp";
    let pairing = |number: usize| format!("{number:016X}.{of}");
    let taken = |registry: &mut Registry, instance: &str| {
        let thief = Update::of("thief", &other, address(9)).service("thief", instance, of, 1);
        code(registry.update(&thief.signed(&other), now, on_network)) == YXDOMAIN
    };
    let windows = 3 * SERVICES_MAX;
    for number in 0..windows {
        let mut update = plug(&own).service("plug", &pairing(number), of, 5540);
        if let Some(last) = number.checked_sub(1) {
            let last = pairing(last);
            update = update
                .with(record(of, PTR, NONE, &name(&last)))
                .with(record(&last, ANY, ANY, &[]));
        }
        let answer = registry.update(&update.signed(&own), now, on_network);
        assert_eq!(code(answer), OK, "{number}");
        assert_eq!(registry.matter(now).len(), 2, "{number}");
    }
    // The newest are held still, and the oldest are anyone's.
    assert!(taken(&mut registry, &pairing(windows - 2)));
    assert!(taken(&mut registry, &pairing(windows - SERVICES_MAX + 1)));
    assert!(!taken(&mut registry, &pairing(0)));

    // Those whose lease ended go as well, and what is registered never does.
    let (mut registry, own) = (Registry::default(), key());
    let many = |registry: &mut Registry, from: usize, count: usize, at: Instant| {
        let host = Update::of("plug", &own, address(1)).leased(60, 86400);
        let update = (from..from + count).fold(host, |update, number| {
            update.service("plug", &pairing(number), of, 5540)
        });
        code(registry.update(&update.signed(&own), at, on_network))
    };
    for from in (0..SERVICES_MAX).step_by(2) {
        assert_eq!(many(&mut registry, from, 2, now), OK);
    }
    assert_eq!(many(&mut registry, SERVICES_MAX, 1, now), SERVFAIL);
    assert_eq!(registry.matter(now).len(), SERVICES_MAX);
    let later = now + Duration::from_secs(61);
    assert_eq!(many(&mut registry, SERVICES_MAX, 1, later), OK);
    assert_eq!(registry.matter(later).len(), 1);
}

/// The same of devices that are gone, whose names are held for a week.
#[test]
fn hosts_with_nothing_registered_make_room_the_oldest_first() {
    let (mut registry, now) = (Registry::default(), Instant::now());
    let after = |secs: usize| now + Duration::from_secs(secs.try_into().unwrap());
    let host = |number: usize| format!("host{number}");
    // The first stays, and each other leaves a second after the one before.
    let staying = key();
    let update = plug(&staying).signed(&staying);
    assert_eq!(code(registry.update(&update, now, on_network)), OK);
    for number in 1..HOSTS_MAX {
        let own = key();
        let update = Update::of(&host(number), &own, address(3));
        for update in [update.signed(&own), update.leased(0, 86400).signed(&own)] {
            let answer = registry.update(&update, after(number), on_network);
            assert_eq!(code(answer), OK, "{number}");
        }
    }
    let (new, later) = (key(), after(HOSTS_MAX));
    let mut asks = |name: &str| {
        let update = Update::of(name, &new, address(2)).signed(&new);
        code(registry.update(&update, later, on_network))
    };
    assert_eq!(asks(&host(1)), YXDOMAIN);
    assert_eq!(asks("new"), OK);
    // The oldest went for it, and the next goes for the oldest's name.
    assert_eq!(asks(&host(2)), YXDOMAIN);
    assert_eq!(asks(&host(1)), OK);
    assert_eq!(asks(&host(2)), OK);
    assert_eq!(asks(&host(HOSTS_MAX - 1)), YXDOMAIN);
    assert_eq!(registry.matter(later).len(), 1);
}

#[test]
fn what_isnt_an_update_is_not_answered() {
    let (mut registry, now, own) = (Registry::default(), Instant::now(), key());
    let mut message = plug(&own).signed(&own);
    for flags in [0, 0x80 | 5 << 3] {
        message[2] = flags;
        assert_eq!(registry.update(&message, now, on_network), None);
    }
    assert_eq!(registry.update(&[], now, on_network), None);
}
