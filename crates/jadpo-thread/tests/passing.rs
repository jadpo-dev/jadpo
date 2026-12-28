//! What a border router passes on between the home's network and its Thread
//! network, and what it refuses (area 11, "Jadpo as a border router"; chunk
//! MT19), on a clock of the tests' own.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddrV4};
use std::time::{Duration, Instant};

use jadpo_thread::border::gate::{
    ANSWERED, Around, BEGUN_EACH, ERRORS, EXCHANGES, EXCHANGES_EACH, Gate, INWARD, INWARD_EACH,
    LEAST, LOOKED_AT, MATTER, Passing, Refused, STRAYS,
};
use jadpo_thread::border::nat64::{Far, Mapped, QUIET, SESSIONS, SESSIONS_EACH};
use jadpo_thread::border::nd::Prefix;
use jadpo_thread::border::packet::Undelivered;

use crate::publisher::plug;

const UDP: u8 = 17;
const ICMP: u8 = 58;

/// The Thread network's range, one of the home's, and another's.
const THREAD: Prefix = prefix(0xFD11, 1);
const HOME: Prefix = prefix(0xFD22, 2);
const VPN: Prefix = prefix(0xFD33, 3);

const fn prefix(first: u16, last: u8) -> Prefix {
    let [high, low] = first.to_be_bytes();
    Prefix::new([high, low, 0, 0, 0, 0, 0, last])
}

/// The one `publisher::plug` registered with, port 5540, and another.
fn device() -> Ipv6Addr {
    THREAD.address(5)
}

fn other_device() -> Ipv6Addr {
    THREAD.address(6)
}

fn held() -> Ipv6Addr {
    THREAD.address(0xAA)
}

fn host() -> Ipv6Addr {
    HOME.address(0x10)
}

fn machine() -> Ipv6Addr {
    HOME.address(0x99)
}

const MACHINE_V4: Ipv4Addr = Ipv4Addr::new(192, 168, 7, 2);
const HOST_V4: Ipv4Addr = Ipv4Addr::new(192, 168, 7, 40);

fn mapped() -> Mapped {
    Mapped::new([0xFD, 0x64, 0, 0, 0, 0, 0, 0x64, 0, 0, 0, 0])
}

/// The machine's addresses, with their networks' lengths, and whether they
/// are on the home's.
fn addresses() -> Vec<(IpAddr, u8, bool)> {
    vec![
        ("::1".parse().unwrap(), 128, false),
        (Ipv4Addr::LOCALHOST.into(), 8, false),
        ("fe80::99".parse().unwrap(), 64, true),
        (machine().into(), 64, true),
        (VPN.address(1).into(), 64, false),
        (MACHINE_V4.into(), 24, true),
        (Ipv4Addr::new(172, 17, 0, 1).into(), 16, false),
        (held().into(), 128, false),
    ]
}

fn around() -> Around {
    Around::of(THREAD, held(), &addresses())
}

fn secs(count: u64) -> Duration {
    Duration::from_secs(count)
}

/// A sum as RFC 1071 has it, by nothing of Jadpo's.
fn sum(bytes: &[u8]) -> u16 {
    let mut total = 0_u32;
    for pair in bytes.chunks(2) {
        total += u32::from(pair[0]) * 256 + u32::from(*pair.get(1).unwrap_or(&0));
        total = (total & 0xFFFF) + (total >> 16);
    }
    u16::try_from(total).unwrap()
}

/// What a packet's sum is over beside what it carries.
fn pseudo(from: Ipv6Addr, to: Ipv6Addr, next: u8, length: usize) -> Vec<u8> {
    let mut out = [from.octets(), to.octets()].concat();
    out.extend(u32::try_from(length).unwrap().to_be_bytes());
    out.extend([0, 0, 0, next]);
    out
}

/// A packet that carries `body`, its sum put `at` a place in it.
fn packet(from: Ipv6Addr, to: Ipv6Addr, next: u8, at: usize, mut body: Vec<u8>) -> Vec<u8> {
    let whole = [pseudo(from, to, next, body.len()), body.clone()].concat();
    let sum = match !sum(&whole) {
        0 => 0xFFFF,
        sum => sum,
    };
    body[at..at + 2].copy_from_slice(&sum.to_be_bytes());
    bare(from, to, next, &body)
}

/// One whose sum isn't touched.
pub(crate) fn bare(from: Ipv6Addr, to: Ipv6Addr, next: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![0x60, 0, 0, 0];
    out.extend(u16::try_from(body.len()).unwrap().to_be_bytes());
    out.extend([next, 64]);
    out.extend(from.octets());
    out.extend(to.octets());
    out.extend(body);
    out
}

pub(crate) fn datagram(from: (Ipv6Addr, u16), to: (Ipv6Addr, u16), data: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    let length = u16::try_from(data.len() + 8).unwrap();
    for word in [from.1, to.1, length, 0] {
        body.extend(word.to_be_bytes());
    }
    body.extend(data);
    packet(from.0, to.0, UDP, 6, body)
}

pub(crate) fn icmp(from: Ipv6Addr, to: Ipv6Addr, kind: u8, code: u8, rest: &[u8]) -> Vec<u8> {
    packet(from, to, ICMP, 2, [&[kind, code, 0, 0], rest].concat())
}

fn ping(from: Ipv6Addr, to: Ipv6Addr, number: u16) -> Vec<u8> {
    let [high, low] = number.to_be_bytes();
    icmp(from, to, 128, 0, &[high, low, 0, 1, b'h', b'i'])
}

/// `packet` with one hop less to go, as it is passed on: no sum has that.
fn hop(mut packet: Vec<u8>) -> Vec<u8> {
    packet[7] -= 1;
    packet
}

/// Both networks, and the gate between them.
struct Nets {
    now: Instant,
    gate: Gate,
}

impl Nets {
    fn new() -> Nets {
        let now = Instant::now();
        let mut gate = Gate::new(mapped());
        gate.is_at(Some(around()), now);
        Nets { now, gate }
    }

    fn all(&mut self) -> Vec<Passing> {
        std::iter::from_fn(|| self.gate.poll()).collect()
    }

    fn home(&mut self, packet: &[u8]) -> Vec<Passing> {
        let start = &packet[..packet.len().min(LOOKED_AT)];
        self.gate.from_home(start, packet.len(), self.now);
        self.all()
    }

    fn thread(&mut self, packet: &[u8]) -> Vec<Passing> {
        self.gate.from_thread(packet, self.now);
        self.all()
    }

    fn refused(&self) -> Refused {
        self.gate.passed().refused
    }

    /// Lets every allowance fill again.
    fn rest(&mut self) {
        self.now += secs(3);
    }
}

/// The kind and code of the one error in `passing`, from `from` to `to`,
/// whose sum is right and which quotes the start of `about`.
fn error(passing: &[Passing], (from, to): (Ipv6Addr, Ipv6Addr), about: &[u8]) -> (u8, u8) {
    let [Passing::Home(error) | Passing::Thread(error)] = passing else {
        panic!("{passing:?}");
    };
    assert_eq!(&error[8..24], from.octets());
    assert_eq!(&error[24..40], to.octets());
    assert_eq!(error[6], ICMP);
    let body = &error[40..];
    let whole = [pseudo(from, to, ICMP, body.len()), body.to_vec()].concat();
    assert_eq!(sum(&whole), 0xFFFF);
    let quoted = &body[8..];
    assert!(
        quoted.len() >= 48 && quoted.len() <= 128,
        "{}",
        quoted.len()
    );
    assert_eq!(quoted, &about[..quoted.len()]);
    (body[0], body[1])
}

const NOTHING: Vec<Passing> = Vec::new();

/// What Matter takes: datagrams to a device's port from a host on the
/// home's network, and back.
#[test]
fn a_host_speaks_to_a_matter_device_and_is_answered() {
    let mut nets = Nets::new();
    let asks = datagram((host(), 50_000), (device(), MATTER), b"on");
    assert_eq!(nets.home(&asks), [Passing::Thread(hop(asks.clone()))]);
    let answers = datagram((device(), MATTER), (host(), 50_000), b"done");
    assert_eq!(nets.thread(&answers), [Passing::Home(hop(answers.clone()))]);
    let passed = nets.gate.passed();
    assert_eq!((passed.inward, passed.outward), (1, 1));
    assert_eq!(passed.refused, Refused::default());
}

/// A port a device registered for a Matter service is one, at that device
/// alone, for as long as it is registered.
#[test]
fn the_port_a_device_registered_is_matters_too() {
    let mut nets = Nets::new();
    let mut registered = plug(nets.now + secs(60));
    registered.port = 5550;
    nets.gate.devices(&[registered]);
    let to = |device| datagram((host(), 50_000), (device, 5550), b"on");
    assert_eq!(nets.home(&to(device())).len(), 1);
    assert_eq!(nets.gate.passed().inward, 1);
    let refused = nets.home(&to(other_device()));
    let ends = (held(), host());
    assert_eq!(error(&refused, ends, &to(other_device())), (1, 1));
    nets.gate.devices(&[]);
    nets.home(&to(device()));
    assert_eq!(nets.gate.passed().inward, 1);
    assert_eq!(nets.refused().not_matter, 2);
}

/// Whatever is registered, by whomever, a device's own services stay shut:
/// Thread's, which ask nobody who they are, and the system's.
#[test]
fn registering_never_opens_a_port_of_threads_own() {
    let mut nets = Nets::new();
    for (port, opens) in [
        (22, false),
        (80, false),
        (1023, false),
        (5683, false),
        (5684, false),
        (61631, false),
        (1024, true),
        (5550, true),
        (61632, true),
    ] {
        let mut one = plug(nets.now + secs(60));
        (one.addresses, one.port) = (vec![device()], port);
        nets.gate.devices(&[one]);
        nets.rest();
        let sent = nets.home(&datagram((host(), 50_000), (device(), port), b"coap"));
        let is_in = matches!(sent[..], [Passing::Thread(_)]);
        assert_eq!(is_in, opens, "{port}");
    }
}

/// Everything else a host may send a device is refused: another port, TCP,
/// a packet in pieces or with more headers, and messages of ICMPv6's that
/// belong on one link, or are about nothing the device sent.
#[test]
fn a_host_reaches_nothing_else_of_a_devices() {
    let mut nets = Nets::new();
    let told = |refused: &[Passing], sent: &[u8]| {
        assert_eq!(error(refused, (held(), host()), sent), (1, 1));
    };
    let port = datagram((host(), 50_000), (device(), 5683), b"coap");
    told(&nets.home(&port), &port);
    // TCP, a piece of a packet, options for each hop, a way through others,
    // and another packet inside.
    for next in [6, 44, 0, 43, 41, 59] {
        let sent = bare(host(), device(), next, &[0; 24]);
        told(&nets.home(&sent), &sent);
    }
    assert_eq!(nets.refused().not_matter, 7);
    nets.rest();
    // An answer to nothing, neighbour discovery's own, and an error about
    // what the device didn't send, or another did.
    let never = datagram((device(), 1234), (host(), 9), b"");
    let anothers = datagram((device(), MATTER), (HOME.address(0x11), 9), b"");
    let about = |sent: &[u8]| [&[0; 4], sent].concat();
    for sent in [
        icmp(host(), device(), 129, 0, &[0, 1, 0, 1]),
        icmp(host(), device(), 134, 0, &[0; 12]),
        icmp(host(), device(), 136, 0, &[0; 20]),
        icmp(host(), device(), 137, 0, &[0; 36]),
        icmp(host(), device(), 1, 4, &about(&never)),
        icmp(host(), device(), 1, 4, &about(&anothers)),
        icmp(host(), device(), 1, 4, &[0; 4]),
    ] {
        assert_eq!(nets.home(&sent), NOTHING, "{sent:?}");
    }
    assert_eq!(nets.refused().not_matter, 14);
    let cut = icmp(host(), device(), 1, 4, &[]);
    assert_eq!(nets.home(&cut), NOTHING);
    assert_eq!(nets.refused().broken, 1);
    assert_eq!(nets.gate.passed().inward, 0);
}

/// Only an address on the home's network speaks to a device, and only to
/// one in the Thread network's range. No other sender is told anything: it
/// may be whom somebody else pretends to be.
#[test]
fn nothing_comes_in_from_elsewhere() {
    let mut nets = Nets::new();
    let elsewhere = [
        // The internet's, another network's of this machine's, one that
        // pretends to be a device, or this machine.
        "2001:db8::1".parse().unwrap(),
        VPN.address(7),
        other_device(),
        machine(),
        held(),
        "fe80::10".parse().unwrap(),
        "::1".parse().unwrap(),
        "::".parse().unwrap(),
        "ff02::1".parse().unwrap(),
        "::ffff:192.168.7.40".parse().unwrap(),
        // Every router's there.
        HOME.address(0),
        mapped().address(HOST_V4),
    ];
    for from in elsewhere {
        let sent = datagram((from, 50_000), (device(), MATTER), b"on");
        assert_eq!(nets.home(&sent), NOTHING, "{from}");
    }
    assert_eq!(nets.refused().elsewhere, 12);
    // Nor is anything passed on that isn't to a device.
    for to in [
        held(),
        THREAD.address(0),
        host(),
        VPN.address(7),
        "ff03::1".parse().unwrap(),
        "ff33:40:fd11:0:0:1::1".parse().unwrap(),
        "fe80::5".parse().unwrap(),
        mapped().address(HOST_V4),
    ] {
        let sent = datagram((host(), 50_000), (to, MATTER), b"on");
        assert_eq!(nets.home(&sent), NOTHING, "{to}");
    }
    assert_eq!(nets.gate.passed().inward, 0);
}

/// A device speaks to hosts on the home's network, never to this machine by
/// any address, nor to its other networks, nor to the internet.
#[test]
fn a_device_reaches_the_homes_hosts_alone() {
    let mut nets = Nets::new();
    let to = |to| datagram((device(), 40_000), (to, 7000), b"?");
    let sent = to(host());
    assert_eq!(nets.thread(&sent), [Passing::Home(hop(sent.clone()))]);
    let here = [
        machine().into(),
        VPN.address(1).into(),
        IpAddr::from(MACHINE_V4),
        Ipv4Addr::new(172, 17, 0, 1).into(),
        Ipv4Addr::LOCALHOST.into(),
        "::1".parse().unwrap(),
    ];
    for here in here {
        let sent = to(match here {
            IpAddr::V6(here) => here,
            IpAddr::V4(here) => mapped().address(here),
        });
        let refused = nets.thread(&sent);
        assert_eq!(
            error(&refused, (machine(), device()), &sent),
            (1, 1),
            "{here}"
        );
    }
    assert_eq!(nets.refused().here, 6);
    let elsewhere = [
        "2001:db8::1".parse().unwrap(),
        VPN.address(7),
        "::2".parse().unwrap(),
        "::".parse().unwrap(),
        "fe80::10".parse().unwrap(),
        "::ffff:192.168.7.40".parse().unwrap(),
        "::192.168.7.40".parse().unwrap(),
        HOME.address(0),
        "64:ff9b::c0a8:728".parse().unwrap(),
    ];
    for to_there in elsewhere {
        nets.rest();
        let sent = to(to_there);
        let refused = nets.thread(&sent);
        let ends = (machine(), device());
        assert_eq!(error(&refused, ends, &sent), (1, 0), "{to_there}");
    }
    assert_eq!(nets.refused().elsewhere, 9);
    // What stays on the Thread network, or is every host's, is no concern
    // of the home's.
    for there in [
        held(),
        other_device(),
        "ff02::1".parse().unwrap(),
        "ff05::1:3".parse().unwrap(),
        "ff0e::1".parse().unwrap(),
    ] {
        assert_eq!(nets.thread(&to(there)), NOTHING, "{there}");
    }
    assert_eq!(nets.gate.passed().outward, 1);
}

/// The home's network is where the machine has an address of its own, of
/// those hosts make themselves, whatever else it has there.
#[test]
fn the_homes_ranges_are_those_the_machine_is_in() {
    let at = around();
    assert_eq!((at.v6, at.v4), (vec![HOME], vec![(MACHINE_V4, 24)]));
    assert_eq!(at.own.len(), addresses().len());
    let mut many = vec![
        ("fd44::1".parse().unwrap(), 48, true),
        ("fd45::1".parse().unwrap(), 128, true),
        (THREAD.address(9).into(), 64, true),
        ("ff05::1".parse().unwrap(), 64, true),
    ];
    many.extend((1..9).map(|last| (prefix(0xFD55, last).address(1).into(), 64, true)));
    let at = Around::of(THREAD, held(), &many);
    assert_eq!(
        at.v6,
        [1, 2, 3, 4, 5, 6, 7, 8].map(|last| prefix(0xFD55, last))
    );
}

/// Three ranges are passed between, and those in use are never put out by
/// others that anybody announces, which Linux lists before them; nor by a
/// moment in which the machine's addresses couldn't be read.
#[test]
fn a_new_range_never_takes_the_place_of_one_in_use() {
    let forged = |many: u8| -> Vec<_> {
        let new = (1..=many).rev();
        let new = new.map(|n| (prefix(0xFD66, n).address(0x99).into(), 64, true));
        new.chain(addresses()).collect()
    };
    let asks = datagram((host(), 50_000), (device(), MATTER), b"on");
    let mut nets = Nets::new();
    assert_eq!(nets.gate.ranges(), (&[HOME][..], false));
    for (many, is_crowded) in [(2, false), (3, true), (9, true)] {
        let at = Around::of(THREAD, held(), &forged(many));
        nets.gate.is_at(Some(at.clone()), nets.now);
        let expected = [HOME, prefix(0xFD66, 1), prefix(0xFD66, 2)];
        assert_eq!(nets.gate.ranges(), (&expected[..], is_crowded), "{many}");
        assert!(matches!(nets.home(&asks)[..], [Passing::Thread(_)]));
        nets.gate.is_at(None, nets.now);
        assert_eq!(nets.gate.ranges().0, []);
        nets.gate.is_at(Some(at), nets.now);
        assert_eq!(nets.gate.ranges().0, expected);
    }
    // Nor in whatever order the system lists them.
    let mut other = forged(9);
    other.reverse();
    nets.gate
        .is_at(Some(Around::of(THREAD, held(), &other)), nets.now);
    assert!(nets.gate.ranges().0.contains(&HOME));
    assert!(matches!(nets.home(&asks)[..], [Passing::Thread(_)]));
    // One that starts among them has the one that was there first.
    let mut late = Gate::new(mapped());
    late.is_at(Some(Around::of(THREAD, held(), &forged(9))), nets.now);
    assert!(late.ranges().0.contains(&HOME));
    // One the machine has no more makes room.
    let others = Around::of(THREAD, held(), &forged(3)[..3]);
    nets.gate.is_at(Some(others), nets.now);
    let expected = [1, 2, 3].map(|n| prefix(0xFD66, n));
    assert_eq!(nets.gate.ranges(), (&expected[..], false));
    assert_eq!(nets.home(&asks), NOTHING);
}

/// Nothing leaves in anyone else's name.
#[test]
fn a_device_speaks_for_itself() {
    let mut nets = Nets::new();
    for from in [
        host(),
        machine(),
        held(),
        THREAD.address(0),
        VPN.address(7),
        "2001:db8::1".parse().unwrap(),
        "fd99::5".parse().unwrap(),
        "fe80::5".parse().unwrap(),
        "::".parse().unwrap(),
        "ff02::1".parse().unwrap(),
    ] {
        let sent = datagram((from, 40_000), (host(), 7000), b"?");
        assert_eq!(nets.thread(&sent), NOTHING, "{from}");
    }
    assert_eq!(nets.refused().elsewhere, 10);
}

/// A host answers what a device asked it, from the port it was asked at and
/// for two minutes, and nobody else does.
#[test]
fn what_a_device_asks_is_answered() {
    let mut nets = Nets::new();
    let asks = datagram((device(), 40_000), (host(), 7123), b"when?");
    let answer = datagram((host(), 7123), (device(), 40_000), b"now");
    assert_eq!(nets.home(&answer).len(), 1);
    assert_eq!(nets.gate.passed().inward, 0);
    nets.thread(&asks);
    assert_eq!(nets.home(&answer), [Passing::Thread(hop(answer.clone()))]);
    for other in [
        datagram((HOME.address(0x11), 7123), (device(), 40_000), b"now"),
        datagram((host(), 7124), (device(), 40_000), b"now"),
        datagram((host(), 7123), (device(), 40_001), b"now"),
        datagram((host(), 7123), (other_device(), 40_000), b"now"),
    ] {
        nets.home(&other);
        assert_eq!(nets.gate.passed().inward, 1);
    }
    // An error about it is let in too, from whom it was sent to.
    let about = [&[0; 4], &asks[..]].concat();
    let unreachable = icmp(host(), device(), 1, 4, &about);
    let passed = nets.home(&unreachable);
    assert_eq!(passed, [Passing::Thread(hop(unreachable))]);
    let anothers = icmp(HOME.address(0x11), device(), 1, 4, &about);
    assert_eq!(nets.home(&anothers), NOTHING);
    // Its own packets keep it open; the host's don't.
    nets.now += ANSWERED - secs(1);
    assert_eq!(nets.home(&answer).len(), 1);
    assert_eq!(nets.gate.passed().inward, 3);
    nets.now += secs(1);
    nets.home(&answer);
    assert_eq!(nets.gate.passed().inward, 3);
}

/// Pings pass both ways, so a person can find where one is lost.
#[test]
fn pings_pass_both_ways() {
    let mut nets = Nets::new();
    let asks = ping(host(), device(), 7);
    assert_eq!(nets.home(&asks), [Passing::Thread(hop(asks.clone()))]);
    let answers = icmp(device(), host(), 129, 0, &[0, 7, 0, 1, b'h', b'i']);
    assert_eq!(nets.thread(&answers), [Passing::Home(hop(answers.clone()))]);
    let asks = ping(device(), host(), 9);
    assert_eq!(nets.thread(&asks), [Passing::Home(hop(asks.clone()))]);
    let answers = icmp(host(), device(), 129, 0, &[0, 9, 0, 1, b'h', b'i']);
    assert_eq!(nets.home(&answers), [Passing::Thread(hop(answers.clone()))]);
    let others = icmp(host(), device(), 129, 0, &[0, 10, 0, 1]);
    assert_eq!(nets.home(&others), NOTHING);

    // One cut off before its number is broken, either way.
    for kind in [128, 129] {
        for cut in [&[][..], &[0, 7, 0]] {
            assert_eq!(nets.home(&icmp(host(), device(), kind, 0, cut)), NOTHING);
            assert_eq!(nets.thread(&icmp(device(), host(), kind, 0, cut)), NOTHING);
        }
    }
    assert_eq!(nets.refused().broken, 8);
}

/// TCP and what isn't known are refused of a device too.
#[test]
fn a_device_sends_datagrams_and_pings_alone() {
    let mut nets = Nets::new();
    let mut told = 0;
    for next in [6, 44, 0, 43, 41, 59] {
        for to in [host(), mapped().address(HOST_V4)] {
            let sent = bare(device(), to, next, &[0; 24]);
            let refused = nets.thread(&sent);
            assert_eq!(error(&refused, (machine(), device()), &sent), (1, 1));
            told += 1;
        }
    }
    let router = icmp(device(), host(), 134, 0, &[0; 12]);
    let redirect = icmp(device(), host(), 137, 0, &[0; 36]);
    let nowhere = datagram((device(), 40_000), (host(), 0), b"");
    let nobody = datagram((device(), 0), (host(), 7000), b"");
    let answer = icmp(device(), mapped().address(HOST_V4), 129, 0, &[0, 7, 0, 1]);
    for sent in [router, redirect, nowhere, nobody, answer] {
        let refused = nets.thread(&sent);
        assert_eq!(error(&refused, (machine(), device()), &sent), (1, 1));
        told += 1;
    }
    assert_eq!(nets.refused().not_matter, told);
    assert_eq!(nets.gate.passed().outward, 0);
}

/// A sum left to be done, as between two programs of one computer, is; one
/// that is wrong, or missing, is no packet's.
#[test]
fn sums_are_finished_or_refused() {
    let mut nets = Nets::new();
    let whole = datagram((host(), 50_000), (device(), MATTER), b"odd");
    let mut part = whole.clone();
    let before = sum(&pseudo(host(), device(), UDP, 11));
    part[46..48].copy_from_slice(&before.to_be_bytes());
    assert_eq!(nets.home(&part), [Passing::Thread(hop(whole.clone()))]);
    let mut wrong = whole.clone();
    *wrong.last_mut().unwrap() ^= 1;
    assert_eq!(nets.home(&wrong), NOTHING);
    let mut missing = whole.clone();
    missing[46..48].fill(0);
    assert_eq!(nets.home(&missing), NOTHING);
    // Nor is one whose lengths don't agree, or that isn't all there.
    let mut lies = whole.clone();
    lies[45] += 1;
    assert_eq!(nets.home(&lies), NOTHING);
    for length in 0..whole.len() {
        assert_eq!(nets.home(&whole[..length]), NOTHING, "{length}");
        assert_eq!(nets.thread(&whole[..length]), NOTHING, "{length}");
    }
    // What comes after it on the wire isn't its own.
    let padded = [&whole[..], &[0; 9]].concat();
    assert_eq!(nets.home(&padded), [Passing::Thread(hop(whole))]);
}

/// Thread takes 1,280 bytes. A host that sends more is told so, and may
/// send less.
#[test]
fn a_large_packet_is_refused_with_the_size_that_isnt() {
    let mut nets = Nets::new();
    let sized = |size: usize| {
        let data = vec![7; size - 48];
        datagram((host(), 50_000), (device(), MATTER), &data)
    };
    assert_eq!(nets.home(&sized(1280)), [Passing::Thread(hop(sized(1280)))]);
    for size in [1281, 1500] {
        let refused = nets.home(&sized(size));
        assert_eq!(error(&refused, (held(), host()), &sized(size)), (2, 0));
        let [Passing::Home(told)] = &refused[..] else {
            panic!("{refused:?}");
        };
        assert_eq!(told[44..48], 1280_u32.to_be_bytes());
    }
    // An error that is too large is no reason for another.
    let error = icmp(host(), device(), 1, 4, &[0; 1400]);
    assert_eq!(nets.home(&error), NOTHING);
}

/// A packet that goes round and round stops.
#[test]
fn a_packet_goes_only_so_far() {
    let mut nets = Nets::new();
    let asks = datagram((host(), 50_000), (device(), MATTER), b"on");
    let leaves = datagram((device(), MATTER), (host(), 50_000), b"done");
    for hops in [0, 1] {
        let (mut asks, mut leaves) = (asks.clone(), leaves.clone());
        (asks[7], leaves[7]) = (hops, hops);
        let refused = nets.home(&asks);
        assert_eq!(error(&refused, (held(), host()), &asks), (3, 0));
        let refused = nets.thread(&leaves);
        assert_eq!(error(&refused, (machine(), device()), &leaves), (3, 0));
    }
    let mut last = asks;
    last[7] = 2;
    assert_eq!(nets.home(&last), [Passing::Thread(hop(last.clone()))]);
}

/// One host may keep half of the radio's time, and all of them no more than
/// it has: the rest is lost, and sent again by whoever sent it.
#[test]
fn the_home_cannot_flood_the_thread_network() {
    let mut nets = Nets::new();
    let from = |last: u64| datagram((HOME.address(last), 50_000), (device(), MATTER), &[0; 1000]);
    let size = u32::try_from(from(1).len()).unwrap();
    for _ in 0..100 {
        nets.home(&from(1));
    }
    let its = u32::try_from(nets.gate.passed().inward).unwrap();
    assert_eq!(its, 2 * INWARD_EACH / size);
    for last in 1002..1200 {
        nets.home(&from(last));
    }
    let all = u32::try_from(nets.gate.passed().inward).unwrap();
    assert_eq!(all, 2 * INWARD / size);
    assert_eq!(nets.refused().too_many, 298 - u64::from(all));
    // A second later, a second's worth more. A small one takes its time too.
    nets.now += secs(1);
    for last in 2000..2200 {
        nets.home(&datagram((HOME.address(last), 1), (device(), MATTER), b""));
    }
    let small = u32::try_from(nets.gate.passed().inward).unwrap() - all;
    let least = INWARD / u32::try_from(LEAST).unwrap();
    assert!((least..=least + 4).contains(&small), "{small}");
}

/// What anybody can make up, a ping, an error or a datagram to an address
/// no device registered, takes an eighth of the room at most, and a device
/// that did has the rest.
#[test]
fn what_may_be_to_nobody_leaves_room_for_the_devices() {
    let to_nobody = |n: u64| datagram((HOME.address(0x1000 + n), 1), (nobody(n), MATTER), b"on");
    let pings = |n: u64| ping(HOME.address(0x1000 + n), nobody(n), 1);
    let errors = |n: u64| {
        let from = HOME.address(0x1000 + n);
        let about = datagram((nobody(n), MATTER), (from, 50_000), b"report");
        let rest = [&[0; 4][..], &about].concat();
        icmp(from, nobody(n), 1, 4, &rest)
    };
    let all: [&dyn Fn(u64) -> Vec<u8>; 3] = [&to_nobody, &pings, &errors];
    for (kind, made) in all.into_iter().enumerate() {
        let mut nets = Nets::new();
        let mut one = plug(nets.now + secs(60));
        one.addresses = vec![device()];
        nets.gate.devices(&[one]);
        let mut forged = 0;
        for tick in 0..1000 {
            nets.now += Duration::from_millis(10);
            for n in 0..2 {
                forged += nets.home(&made(tick * 2 + n)).len();
            }
            if tick % 50 == 0 {
                let asks = datagram((host(), 50_000), (device(), MATTER), b"on");
                let sent = nets.home(&asks);
                assert!(matches!(sent[..], [Passing::Thread(_)]), "{kind} {tick}");
            }
        }
        // Ten seconds' worth, and two at once.
        let most = 12 * usize::try_from(STRAYS).unwrap() / LEAST;
        assert!((most / 2..=most).contains(&forged), "{kind}: {forged}");
    }
    // Where devices register with another border router, there is no telling.
    let mut nets = Nets::new();
    let passed = (0..40).filter(|n| !nets.home(&to_nobody(*n)).is_empty());
    assert_eq!(passed.count(), 40);
}

fn nobody(n: u64) -> Ipv6Addr {
    THREAD.address(0x9_0000 + n)
}

/// However many addresses one device has, another begins a session with a
/// host that has no IPv6, and is answered by one that has.
#[test]
fn a_device_that_takes_all_there_is_makes_room_for_another() {
    let mut nets = Nets::new();
    let many = |n: usize| THREAD.address(0x1000 + u64::try_from(n).unwrap());
    let begins = |sent: &[Passing]| sent.iter().any(|one| matches!(one, Passing::Begins(..)));
    let v4 = mapped().address(HOST_V4);
    let near = |n: usize| 2000 + u16::try_from(n).unwrap();
    for n in 0..SESSIONS {
        nets.now += Duration::from_millis(500);
        let sent = datagram((many(n / SESSIONS_EACH), near(n)), (v4, 7000), b"x");
        assert!(begins(&nets.thread(&sent)), "{n}");
    }
    assert_eq!(nets.gate.passed().sessions, SESSIONS);
    nets.rest();
    let sent = nets.thread(&datagram((device(), 1234), (v4, 7000), b"x"));
    // The first of the first address, which it left the longest.
    assert_eq!(sent[0], Passing::Ends(0));
    assert!(begins(&sent));
    assert_eq!(nets.gate.passed().sessions, SESSIONS);
    // It keeps it, whatever they begin then.
    for n in 0..SESSIONS {
        nets.now += Duration::from_millis(500);
        let sent = datagram((many(n / SESSIONS_EACH), near(n) + 1000), (v4, 7000), b"x");
        nets.thread(&sent);
    }
    nets.rest();
    assert!(!begins(&nets.thread(&datagram(
        (device(), 1234),
        (v4, 7000),
        b"x"
    ))));

    nets.thread(&datagram((device(), 1234), (host(), 7000), b"?"));
    for n in 0..EXCHANGES {
        nets.now += Duration::from_millis(10);
        nets.thread(&datagram(
            (many(n / EXCHANGES_EACH), near(n)),
            (host(), 7000),
            b"?",
        ));
    }
    nets.rest();
    let answer = datagram((host(), 7000), (device(), 1234), b"!");
    assert!(matches!(nets.home(&answer)[..], [Passing::Thread(_)]));
}

/// What is refused costs its sender more than whoever is told of it, and is
/// told only so often.
#[test]
fn errors_are_few_and_short() {
    let mut nets = Nets::new();
    let tcp = bare(host(), device(), 6, &[0; 1200]);
    let leaves = bare(device(), VPN.address(7), 6, &[0; 1200]);
    let (mut home, mut thread) = (0, 0);
    for _ in 0..1000 {
        home += nets.home(&tcp).len();
        for told in nets.thread(&leaves) {
            let Passing::Thread(told) = told else {
                panic!("{told:?}");
            };
            assert!(told.len() <= 176, "{}", told.len());
            thread += 1;
        }
    }
    let most = usize::try_from(2 * ERRORS).unwrap();
    assert_eq!((home, thread), (most, most));
}

/// A host with no IPv6 is spoken to in a session of the device's own, and
/// its answers come back as from an address of the range the network is told
/// of.
#[test]
fn a_device_reaches_a_host_with_no_ipv6() {
    let mut nets = Nets::new();
    let there = mapped().address(HOST_V4);
    let asks = datagram((device(), 40_000), (there, 1883), b"hello");
    let with = Far::Datagrams(SocketAddrV4::new(HOST_V4, 1883));
    assert_eq!(
        nets.thread(&asks),
        [
            Passing::Begins(0, with),
            Passing::Says(0, b"hello".to_vec())
        ]
    );
    assert_eq!(nets.thread(&asks), [Passing::Says(0, b"hello".to_vec())]);
    nets.gate.from_session(0, b"welcome", nets.now);
    let answer = datagram((there, 1883), (device(), 40_000), b"welcome");
    assert_eq!(nets.all(), [Passing::Thread(answer)]);
    // The largest Thread takes, and one more.
    nets.gate.from_session(0, &[1; 1232], nets.now);
    assert_eq!(nets.all().len(), 1);
    nets.gate.from_session(0, &[1; 1233], nets.now);
    assert_eq!(nets.all(), NOTHING);
    // Nobody else's answer is one.
    nets.gate.from_session(1, b"welcome", nets.now);
    assert_eq!(nets.all(), NOTHING);
    assert_eq!(nets.gate.passed().sessions, 1);
    nets.now += QUIET;
    nets.gate.expire(nets.now);
    assert_eq!(nets.all(), [Passing::Ends(0)]);
    assert_eq!(nets.gate.passed().sessions, 0);
}

/// A ping to one is answered too, under a number of the session's own.
#[test]
fn a_device_pings_a_host_with_no_ipv6() {
    let mut nets = Nets::new();
    let there = mapped().address(HOST_V4);
    let passing = nets.thread(&ping(device(), there, 0x1234));
    let [
        Passing::Begins(0, Far::Pings(HOST_V4)),
        Passing::Says(0, asks),
    ] = &passing[..]
    else {
        panic!("{passing:?}");
    };
    assert_eq!((asks[0], asks[1]), (8, 0));
    assert_eq!(asks[4..], [0, 0, 0, 1, b'h', b'i']);
    assert_eq!(sum(asks), 0xFFFF);
    let answer = |from: Ipv4Addr, message: &[u8]| {
        let mut packet = vec![0x45, 0, 0, 0, 0, 0, 0, 0, 64, 1, 0, 0];
        packet.extend(from.octets());
        packet.extend(MACHINE_V4.octets());
        packet.extend(message);
        packet
    };
    let mut echoed = asks.clone();
    echoed[0] = 0;
    // Eight less in the first word is eight more in the sum turned over.
    let right = u16::from_be_bytes([echoed[2], echoed[3]]) + 0x0800;
    echoed[2..4].copy_from_slice(&right.to_be_bytes());
    let stranger = Ipv4Addr::new(192, 168, 7, 41);
    nets.gate
        .from_session(0, &answer(stranger, &echoed), nets.now);
    assert_eq!(nets.all(), NOTHING);
    nets.gate.from_session(0, &answer(HOST_V4, asks), nets.now);
    assert_eq!(nets.all(), NOTHING);
    nets.gate
        .from_session(0, &answer(HOST_V4, &echoed), nets.now);
    let back = icmp(there, device(), 129, 0, &[0x12, 0x34, 0, 1, b'h', b'i']);
    assert_eq!(nets.all(), [Passing::Thread(back)]);
}

/// Only a host on the machine's own network there is reached so, by an
/// address of one host's.
#[test]
fn no_other_ipv4_address_is_reached() {
    let mut nets = Nets::new();
    for to in [
        [127, 0, 0, 2],
        [0, 0, 0, 0],
        [0, 168, 7, 40],
        [255, 255, 255, 255],
        [224, 0, 0, 251],
        [239, 255, 255, 250],
        [169, 254, 169, 254],
        [192, 168, 7, 0],
        [192, 168, 7, 255],
        [192, 168, 8, 40],
        [172, 17, 0, 9],
        [10, 0, 0, 1],
        [192, 0, 2, 1],
    ] {
        nets.rest();
        let sent = datagram(
            (device(), 40_000),
            (mapped().address(to.into()), 7000),
            b"?",
        );
        let refused = nets.thread(&sent);
        assert_eq!(
            error(&refused, (machine(), device()), &sent),
            (1, 0),
            "{to:?}"
        );
    }
    // On a network of two, both are hosts; one alone is this machine.
    let mut around = around();
    around.v4 = vec![(MACHINE_V4, 31)];
    nets.gate.is_at(Some(around.clone()), nets.now);
    let to = |last| {
        let there = mapped().address(Ipv4Addr::new(192, 168, 7, last));
        datagram((device(), 40_000), (there, 7000), b"?")
    };
    assert_eq!(nets.thread(&to(3)).len(), 2);
    for length in [32, 33, 0] {
        around.v4 = vec![(MACHINE_V4, length)];
        nets.gate.is_at(Some(around.clone()), nets.now);
        nets.all();
        nets.rest();
        assert_eq!(nets.thread(&to(3)).len(), 1, "{length}");
    }
    assert_eq!(nets.gate.passed().outward, 1);
}

/// A home's router would open a port of the internet's to whoever asks it
/// from its own network, and this machine is who asks it for a device; and
/// by its name service all can be told to the internet. So the services of
/// a network's own machines aren't reached, by either version of IP.
#[test]
fn a_device_asks_no_service_of_the_networks_own() {
    let mut nets = Nets::new();
    let hosts = [host(), mapped().address(HOST_V4)];
    let ports = [1, 53, 67, 123, 547, 1023, 1900, 5350, 5351, 5353];
    for (to, port) in hosts.iter().flat_map(|to| ports.map(|port| (*to, port))) {
        nets.rest();
        // As by the port Matter answers from.
        for from in [40_000, MATTER] {
            let sent = datagram((device(), from), (to, port), b"?");
            let refused = nets.thread(&sent);
            let told = error(&refused, (machine(), device()), &sent);
            assert_eq!(told, (1, 1), "{to} {port}");
        }
    }
    assert_eq!(nets.gate.passed().outward, 0);
    assert_eq!(nets.refused().not_matter, 40);
    for port in [1024, 5349, 5352, MATTER, 7000, u16::MAX] {
        nets.rest();
        for to in hosts {
            nets.thread(&datagram((device(), 40_000), (to, port), b"?"));
        }
    }
    assert_eq!(nets.gate.passed().outward, 12);
}

/// A device has only so many sessions, and begins so many a second; the one
/// it left longest makes room. All of them have a limit too, which no device
/// takes another's place in.
#[test]
fn sessions_are_bounded() {
    let mut nets = Nets::new();
    let asks = |last, port| {
        let there = mapped().address(HOST_V4);
        datagram((THREAD.address(last), port), (there, 7000), b"?")
    };
    for port in 1..=100 {
        nets.thread(&asks(5, port));
    }
    let at_once = u64::from(2 * BEGUN_EACH);
    assert_eq!(nets.gate.passed().outward, at_once);
    assert_eq!(nets.gate.passed().sessions, SESSIONS_EACH);
    assert_eq!(nets.refused().too_many, 100 - at_once);
    nets.rest();
    // The first was used again, so the second goes.
    nets.thread(&asks(5, 1));
    let begins = nets.thread(&asks(5, 200));
    assert_eq!(begins[0], Passing::Ends(1));
    assert_eq!(nets.gate.passed().sessions, SESSIONS_EACH);
    for last in 10..100 {
        nets.rest();
        nets.thread(&asks(last, 1));
        nets.thread(&asks(last, 2));
        nets.gate.expire(nets.now);
        assert!(nets.gate.passed().sessions <= SESSIONS);
        nets.all();
    }
    assert!(nets.gate.passed().sessions > SESSIONS / 2);
}

/// A host that isn't there, or doesn't listen, is said to be so.
#[test]
fn a_session_that_fails_is_told_to_the_device() {
    let mut nets = Nets::new();
    let there = mapped().address(HOST_V4);
    let asks = datagram((device(), 40_000), (there, 7000), b"?");
    for (why, says) in [
        (Undelivered::NoPort, (1, 4)),
        (Undelivered::NoHost, (1, 3)),
        (Undelivered::TooBig, (2, 0)),
    ] {
        let passing = nets.thread(&asks);
        let [Passing::Begins(number, _), _] = passing[..] else {
            panic!("{passing:?}");
        };
        nets.gate.session_failed(number, why, nets.now);
        let told = nets.all();
        assert_eq!(told[0], Passing::Ends(number));
        assert_eq!(error(&told[1..], (there, device()), &asks), says);
        assert_eq!(nets.gate.passed().sessions, 0);
    }
}

/// With no network to be between, nothing passes, and no session is left.
/// Where it changes, only those with hosts still there stay.
#[test]
fn a_gate_closes_with_either_network() {
    let mut nets = Nets::new();
    let there = mapped().address(HOST_V4);
    let asks = datagram((device(), 40_000), (there, 7000), b"?");
    nets.thread(&asks);
    let mut moved = around();
    moved.v4 = vec![(Ipv4Addr::new(192, 168, 8, 2), 24)];
    nets.gate.is_at(Some(moved), nets.now);
    assert_eq!(nets.all(), [Passing::Ends(0)]);
    nets.gate.is_at(Some(around()), nets.now);
    nets.thread(&asks);
    nets.thread(&datagram((device(), 40_000), (host(), 7000), b"?"));
    let before = nets.gate.passed();
    nets.gate.is_at(None, nets.now);
    assert_eq!(nets.all(), [Passing::Ends(1)]);
    for sent in [
        datagram((host(), 50_000), (device(), MATTER), b"on"),
        datagram((host(), 7000), (device(), 40_000), b"!"),
    ] {
        assert_eq!(nets.home(&sent), NOTHING);
        assert_eq!(nets.thread(&sent), NOTHING);
    }
    assert_eq!(nets.thread(&asks), NOTHING);
    nets.gate.from_session(1, b"!", nets.now);
    assert_eq!(nets.all(), NOTHING);
    // A closed one forgot who was asked.
    nets.gate.is_at(Some(around()), nets.now);
    nets.home(&datagram((host(), 7000), (device(), 40_000), b"!"));
    assert_eq!(nets.gate.passed().inward, before.inward);
}

/// One device's exchanges don't push out another's.
#[test]
fn a_device_forgets_its_own_first() {
    let mut nets = Nets::new();
    nets.thread(&datagram((other_device(), 40_000), (host(), 7000), b"?"));
    for port in 1..=u16::try_from(EXCHANGES_EACH).unwrap() + 1 {
        nets.now += Duration::from_millis(10);
        nets.thread(&datagram((device(), port), (host(), 7000), b"?"));
    }
    nets.rest();
    let answered = |nets: &mut Nets, to, port| {
        let before = nets.gate.passed().inward;
        nets.home(&datagram((host(), 7000), (to, port), b"!"));
        nets.gate.passed().inward > before
    };
    assert!(answered(&mut nets, other_device(), 40_000));
    assert!(!answered(&mut nets, device(), 1));
    assert!(answered(&mut nets, device(), 2));
    assert!(answered(&mut nets, device(), 33));
}
