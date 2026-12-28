//! What anything on a home's network, on a Thread network of Jadpo's, or at
//! a host with no IPv6 may send a Thread border router of Jadpo's to pass on
//! (area 11, "Jadpo as a border router"), over any stretch of time in which
//! either network comes, changes and goes: after which nothing has passed
//! that may not, and no more than may.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddrV4};
use std::time::{Duration, Instant};

use jadpo_thread::border::gate::{
    ANSWERED, Around, ERRORS, Gate, INWARD, LEAST, LOOKED_AT, MATTER, OUTWARD, Passing,
};
use jadpo_thread::border::nat64::{Far, Mapped, SESSIONS, SESSIONS_EACH};
use jadpo_thread::border::nd::Prefix;
use jadpo_thread::border::packet::Undelivered;
use jadpo_thread::srp::{Kind, Registered};

/// The most steps one input is read as.
const STEPS: usize = 256;

const UDP: u8 = 17;
const ICMP: u8 = 58;

/// Ports of a network's own services, and none at all.
const SERVICES: [u16; 5] = [0, 53, 67, 1900, 5351];

/// The port a device registered, at an address of its own.
const REGISTERED: u16 = 5550;

const THREAD: Prefix = Prefix::new([0xFD, 0x11, 0, 0, 0, 0, 0, 1]);
const HOME: Prefix = Prefix::new([0xFD, 0x22, 0, 0, 0, 0, 0, 2]);
const VPN: Prefix = Prefix::new([0xFD, 0x33, 0, 0, 0, 0, 0, 3]);
const HERE: Ipv4Addr = Ipv4Addr::new(192, 168, 7, 2);
const HOST: Ipv4Addr = Ipv4Addr::new(192, 168, 7, 40);

fn mapped() -> Mapped {
    Mapped::new([0xFD, 0x64, 0, 0, 0, 0, 0, 0x64, 0, 0, 0, 0])
}

fn held() -> Ipv6Addr {
    THREAD.address(0xAA)
}

/// The addresses a made-up packet is from and to, by number.
fn address(number: u8) -> Ipv6Addr {
    match number % 24 {
        // More devices, and hosts, than one may have places for.
        0..=5 => THREAD.address(u64::from(number) + 1),
        6..=10 => HOME.address(u64::from(number) + 1),
        11 => mapped().address(HOST),
        12 => mapped().address(Ipv4Addr::new(192, 168, 7, 41)),
        13 => mapped().address(HERE),
        14 => mapped().address(Ipv4Addr::LOCALHOST),
        15 => mapped().address(Ipv4Addr::new(192, 168, 7, 255)),
        16 => mapped().address(Ipv4Addr::new(172, 17, 0, 1)),
        17 => HOME.address(0x99),
        18 => held(),
        19 => VPN.address(1),
        20 => VPN.address(7),
        21 => Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 9),
        22 => Ipv6Addr::new(0xFF05, 0, 0, 0, 0, 0, 0, 1),
        _ => Ipv6Addr::new(0x2001, 0xDB8, 0, 0, 0, 0, 0, 1),
    }
}

fn port(number: u8) -> u16 {
    match (number, number % 8) {
        (30, _) => 53,
        (31, _) => 5351,
        (_, 0) => 0,
        (_, 1) => MATTER,
        (_, 2) => REGISTERED,
        (_, 3) => 7000,
        _ => 40_000 + u16::from(number),
    }
}

/// Where the machine is: as it was, on another IPv4 network, with no IPv6
/// range, or nowhere.
fn around(number: u8) -> Option<Around> {
    let v4 = match number % 4 {
        3 => return None,
        1 => Ipv4Addr::new(10, 0, 0, 2),
        _ => HERE,
    };
    let near = match number % 4 {
        2 => Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, 1),
        _ => HOME.address(0x99),
    };
    let addresses = [
        (near.into(), 64, true),
        (v4.into(), 24, true),
        (VPN.address(1).into(), 64, false),
        (Ipv4Addr::new(172, 17, 0, 1).into(), 16, false),
        (Ipv4Addr::LOCALHOST.into(), 8, false),
        (Ipv6Addr::LOCALHOST.into(), 128, false),
        (held().into(), 128, false),
    ];
    Some(Around::of(THREAD, held(), &addresses))
}

/// Holds Jadpo to that for `data`: steps, each a byte for how long nothing
/// came before it, one for what it is, and what it holds, its length in two
/// bytes before it.
pub fn run(data: &[u8]) {
    let start = Instant::now();
    let mut gate = Gate::new(mapped());
    let first = around(0);
    gate.is_at(first.clone(), start);
    let mut nets = Nets {
        start,
        now: start,
        gate,
        around: first,
        registered: false,
        asked: HashMap::new(),
        sessions: HashMap::new(),
        inward: 0,
        outward: 0,
        told: (0, 0),
    };
    let mut rest = data;
    for _ in 0..STEPS {
        let Some((&[wait, step, high, low], after)) = rest.split_first_chunk::<4>() else {
            break;
        };
        let length = usize::from(u16::from_be_bytes([high, low])).min(after.len());
        let (held, after) = after.split_at(length);
        rest = after;
        nets.now += waited(wait);
        nets.gate.expire(nets.now);
        nets.sent(None);
        nets.takes(step, held);
        assert!(nets.gate.passed().sessions == nets.sessions.len());
    }
    // Neither network is there any more, so nothing is left open.
    nets.around = None;
    nets.gate.is_at(None, nets.now);
    nets.sent(None);
    assert!(nets.sessions.is_empty(), "sessions with nobody");
    assert_eq!(nets.gate.next(), None);
}

/// How long a byte says: milliseconds at first, then up to three minutes.
fn waited(byte: u8) -> Duration {
    match u64::from(byte) {
        some @ 0..=199 => Duration::from_millis(some),
        more => Duration::from_secs((more - 199) * 3),
    }
}

struct Nets {
    start: Instant,
    now: Instant,
    gate: Gate,
    around: Option<Around>,
    registered: bool,
    /// When a device last wrote to a host: both, and either their ports or
    /// the number of its ping.
    asked: HashMap<(Ipv6Addr, Ipv6Addr, Asked), Instant>,
    sessions: HashMap<u32, (Ipv6Addr, Far)>,
    /// What the packets passed on cost, each way.
    inward: u64,
    outward: u64,
    /// The errors told, each way.
    told: (u64, u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Asked {
    Ports(u16, u16),
    Echo(u16),
}

impl Nets {
    fn takes(&mut self, step: u8, held: &[u8]) {
        match step % 8 {
            0 => self.home(held),
            1 => self.thread(held),
            2 | 3 => self.home(&made(held)),
            4 | 5 => self.thread(&made(held)),
            6 => {
                let Some((&number, data)) = held.split_first() else {
                    return;
                };
                match step {
                    ..128 => self.gate.from_session(number.into(), data, self.now),
                    _ => {
                        let why = match data.first().copied().unwrap_or_default() % 3 {
                            0 => Undelivered::NoPort,
                            1 => Undelivered::NoHost,
                            _ => Undelivered::TooBig,
                        };
                        self.gate.session_failed(number.into(), why, self.now);
                    }
                }
                self.sent(None);
            }
            _ => {
                let number = held.first().copied().unwrap_or_default();
                self.around = around(number);
                self.gate.is_at(self.around.clone(), self.now);
                self.registered = number >= 128;
                let until = self.now + Duration::from_secs(60);
                let one = Registered {
                    instance: "00112233445566AA".to_string(),
                    kind: Kind::Commissionable,
                    host: None,
                    port: REGISTERED,
                    addresses: vec![address(0)],
                    text: Vec::new(),
                    subtypes: Vec::new(),
                    until,
                };
                let all = if self.registered { vec![one] } else { vec![] };
                self.gate.devices(&all);
                self.sent(None);
            }
        }
    }

    fn home(&mut self, packet: &[u8]) {
        let start = &packet[..packet.len().min(LOOKED_AT)];
        self.gate.from_home(start, packet.len(), self.now);
        self.sent(None);
    }

    fn thread(&mut self, packet: &[u8]) {
        self.gate.from_thread(packet, self.now);
        self.sent(Some(packet));
    }

    /// Checks all there is to send; `from` is the packet of a device's it
    /// may be of.
    fn sent(&mut self, from: Option<&[u8]>) {
        let mut count = 0;
        while let Some(passing) = self.gate.poll() {
            count += 1;
            match passing {
                Passing::Home(packet) => self.on_home(&packet),
                Passing::Thread(packet) => self.on_thread(&packet),
                Passing::Begins(number, far) => {
                    let device = from.and_then(|packet| packet.get(8..24)).unwrap();
                    let device = Ipv6Addr::from(<[u8; 16]>::try_from(device).unwrap());
                    assert!(self.is_device(device), "{device} begins one");
                    let host = match far {
                        Far::Datagrams(to) => {
                            assert!(!SERVICES.contains(&to.port()));
                            *to.ip()
                        }
                        Far::Pings(to) => to,
                    };
                    assert!(self.is_host_v4(host), "one with {host}");
                    let before = self.sessions.insert(number, (device, far));
                    assert_eq!(before, None, "one number, two sessions");
                    assert!(self.sessions.len() <= SESSIONS);
                    let its = self.sessions.values().filter(|(one, _)| *one == device);
                    assert!(its.count() <= SESSIONS_EACH);
                }
                Passing::Says(number, _) => {
                    assert!(self.sessions.contains_key(&number), "in no session");
                    let size = from.unwrap().len();
                    self.outward += cost(size);
                }
                Passing::Ends(number) => {
                    self.sessions.remove(&number);
                }
            }
        }
        // Most is when a machine that moves ends every session.
        assert!(count <= SESSIONS + 2, "{count} for one packet");
        let since = (self.now - self.start).as_secs_f64() + 2.0;
        let room = |a_second: u32| (f64::from(a_second) * since) as u64 + 1;
        assert!(self.inward <= room(INWARD), "too much for the radio");
        assert!(self.outward <= room(OUTWARD), "too much for the home");
        assert!(self.told.0 <= room(ERRORS) && self.told.1 <= room(ERRORS));
    }

    fn is_own(&self, address: IpAddr) -> bool {
        let around = self.around.as_ref().unwrap();
        around.own.contains(&address)
    }

    fn is_device(&self, address: Ipv6Addr) -> bool {
        Prefix::of(address) == THREAD && address != held() && address != THREAD.address(0)
    }

    fn is_host(&self, address: Ipv6Addr) -> bool {
        let around = self.around.as_ref().unwrap();
        around.v6 == [HOME]
            && Prefix::of(address) == HOME
            && !self.is_own(address.into())
            && address != HOME.address(0)
    }

    fn is_host_v4(&self, address: Ipv4Addr) -> bool {
        let own = self.around.as_ref().unwrap().v4[0].0;
        let [a, b, c, last] = address.octets();
        own.octets()[..3] == [a, b, c] && !matches!(last, 0 | 255) && address != own
    }

    /// Checks a packet sent on the home's network.
    fn on_home(&mut self, packet: &[u8]) {
        let one = Read::of(packet);
        assert!(self.is_host(one.to), "to {}", one.to);
        if one.from == held() {
            assert!(one.is_error() && packet.len() <= 176);
            self.told.0 += 1;
            return;
        }
        assert!(self.is_device(one.from), "from {}", one.from);
        self.outward += cost(packet.len());
        let asked = match one.next {
            UDP => {
                let (near, far) = one.ports();
                assert!(near != 0 && !SERVICES.contains(&far));
                Asked::Ports(near, far)
            }
            _ if one.body[0] == 128 => Asked::Echo(one.word(4)),
            _ => {
                assert!(one.is_error() || one.body[0] == 129, "{:?}", one.body);
                return;
            }
        };
        self.asked.insert((one.from, one.to, asked), self.now);
    }

    /// Checks one sent on the Thread network.
    fn on_thread(&mut self, packet: &[u8]) {
        let one = Read::of(packet);
        assert!(self.is_device(one.to), "to {}", one.to);
        let host = mapped().host(one.from);
        let is_own = match host {
            Some(host) => self.is_own(host.into()),
            None => self.is_own(one.from.into()),
        };
        if is_own || (host.is_some() && one.is_error()) {
            assert!(one.is_error() && packet.len() <= 176);
            self.told.1 += 1;
            return;
        }
        self.inward += cost(packet.len());
        if let Some(host) = host {
            let (near, far) = match one.next {
                UDP => {
                    let (far, near) = one.ports();
                    (near, Far::Datagrams(SocketAddrV4::new(host, far)))
                }
                _ => {
                    assert_eq!(one.body[0], 129);
                    (one.word(4), Far::Pings(host))
                }
            };
            let its = |(device, with): &(Ipv6Addr, Far)| *device == one.to && *with == far;
            assert!(self.sessions.values().any(its), "{near} of no session");
            return;
        }
        assert!(self.is_host(one.from), "from {}", one.from);
        let answers = |asked| {
            let last = self.asked.get(&(one.to, one.from, asked));
            last.is_some_and(|last| self.now < *last + ANSWERED)
        };
        match one.next {
            UDP => {
                let (far, near) = one.ports();
                let registered = self.registered && one.to == address(0) && near == REGISTERED;
                let is_matters = near == MATTER || registered;
                assert!(far != 0 && (is_matters || answers(Asked::Ports(near, far))));
            }
            _ if one.body[0] == 128 => {}
            _ if one.body[0] == 129 => assert!(answers(Asked::Echo(one.word(4)))),
            _ => {
                // About what that device sent that host.
                assert!(one.is_error());
                assert_eq!(one.body[16..32], one.to.octets());
                assert_eq!(one.body[32..48], one.from.octets());
            }
        }
    }
}

fn cost(size: usize) -> u64 {
    u64::try_from(size.clamp(LEAST, 1280)).unwrap()
}

/// A packet read by nothing of Jadpo's, whose lengths and sum are right.
struct Read<'a> {
    from: Ipv6Addr,
    to: Ipv6Addr,
    next: u8,
    body: &'a [u8],
}

impl Read<'_> {
    fn of(packet: &[u8]) -> Read<'_> {
        assert!((48..=1280).contains(&packet.len()), "{}", packet.len());
        assert_eq!(packet[0] >> 4, 6);
        let length = usize::from(u16::from_be_bytes([packet[4], packet[5]]));
        assert_eq!(length + 40, packet.len());
        assert!(packet[7] > 0, "it goes no further");
        let address = |at: usize| {
            let octets: [u8; 16] = packet[at..at + 16].try_into().unwrap();
            Ipv6Addr::from(octets)
        };
        let one = Read {
            from: address(8),
            to: address(24),
            next: packet[6],
            body: &packet[40..],
        };
        assert!(matches!(one.next, UDP | ICMP), "{}", one.next);
        assert_eq!(summed(one.from, one.to, one.next, one.body), 0xFFFF);
        assert!(
            one.next == ICMP || one.word(6) != 0,
            "a datagram with no sum"
        );
        assert!(one.next == ICMP || usize::from(one.word(4)) == length);
        one
    }

    fn word(&self, at: usize) -> u16 {
        u16::from_be_bytes([self.body[at], self.body[at + 1]])
    }

    fn ports(&self) -> (u16, u16) {
        (self.word(0), self.word(2))
    }

    fn is_error(&self) -> bool {
        self.next == ICMP && matches!(self.body[0], 1..=4)
    }
}

/// A packet's sum, as RFC 8200 has it.
fn summed(from: Ipv6Addr, to: Ipv6Addr, next: u8, body: &[u8]) -> u16 {
    let length = u32::try_from(body.len()).unwrap().to_be_bytes();
    let whole = [
        &from.octets()[..],
        &to.octets(),
        &length,
        &[0, 0, 0, next],
        body,
    ]
    .concat();
    let mut total = 0_u32;
    for pair in whole.chunks(2) {
        total += u32::from(pair[0]) * 256 + u32::from(*pair.get(1).unwrap_or(&0));
        total = (total & 0xFFFF) + (total >> 16);
    }
    u16::try_from(total).unwrap()
}

/// A packet by what `held` says it is, all of which there is no finding by
/// chance: who it is from and to, by number, what it carries, its ports or
/// its number, how far it has to go, and what comes after.
fn made(held: &[u8]) -> Vec<u8> {
    let Some((&[from, to, kind, near, far, hops], data)) = held.split_first_chunk::<6>() else {
        return Vec::new();
    };
    let (from, to) = (address(from), address(to));
    let (next, sum_at, mut body) = match kind % 8 {
        0..=2 => {
            let mut body = Vec::new();
            let length = u16::try_from(data.len() + 8).unwrap_or(u16::MAX);
            for word in [port(near), port(far), length, 0] {
                body.extend(word.to_be_bytes());
            }
            body.extend(data);
            (UDP, 6, body)
        }
        3 | 4 => {
            let kind = 128 + kind % 2;
            let body = [&[kind, 0, 0, 0, 0, near % 4, 0, far], data].concat();
            (ICMP, 2, body)
        }
        // An error, about a datagram the other way or what `data` says.
        5 => {
            let mut about = vec![0x60, 0, 0, 0, 0, 8, UDP, 64];
            about.extend(to.octets());
            about.extend(from.octets());
            about.extend(port(near).to_be_bytes());
            about.extend(port(far).to_be_bytes());
            about.extend(data);
            (
                ICMP,
                2,
                [&[1 + near % 4, 0, 0, 0, 0, 0, 0, 0], &about[..]].concat(),
            )
        }
        6 => (ICMP, 2, [&[near, far, 0, 0], data].concat()),
        _ => (near, usize::MAX, data.to_vec()),
    };
    let sum = match !summed(from, to, next, &body) {
        0 => 0xFFFF,
        sum => sum,
    };
    // One in sixteen has a part of its sum alone, as a packet that never
    // left one computer does.
    let sum = match hops {
        0..16 => summed(from, to, next, &[]).wrapping_add(u16::try_from(body.len()).unwrap_or(0)),
        _ => sum,
    };
    if let Some(place) = sum_at
        .checked_add(2)
        .and_then(|end| body.get_mut(sum_at..end))
    {
        place.copy_from_slice(&sum.to_be_bytes());
    }
    let mut out = vec![0x60, 0, 0, 0];
    out.extend(u16::try_from(body.len()).unwrap_or(u16::MAX).to_be_bytes());
    out.extend([next, hops % 80]);
    out.extend(from.octets());
    out.extend(to.octets());
    out.extend(body);
    out
}

/// One step of an input.
fn step(wait: u8, step: u8, held: &[u8]) -> Vec<u8> {
    let [high, low] = u16::try_from(held.len())
        .expect("a short step")
        .to_be_bytes();
    [&[wait, step, high, low], held].concat()
}

/// Exchanges that go well each way, and some that are refused.
pub fn seeds() -> Vec<Vec<u8>> {
    let on = |from: u8, to: u8, kind: u8, near: u8, far: u8, data: &[u8]| {
        [&[from, to, kind, near, far, 64], data].concat()
    };
    let (device, other, host, v4) = (0, 1, 7, 11);
    let controller = [
        step(0, 2, &on(host, device, 0, 100, 1, b"invoke")),
        step(20, 4, &on(device, host, 0, 1, 100, b"report")),
        step(0, 7, &[128]),
        step(0, 2, &on(host, device, 0, 100, 2, b"pair")),
        step(0, 2, &on(host, other, 0, 100, 2, b"pair")),
        step(9, 2, &on(host, device, 5, 1, 100, b"")),
    ];
    let asks = [
        step(0, 4, &on(device, host, 0, 100, 3, b"name?")),
        step(5, 2, &on(host, device, 0, 3, 100, b"it is")),
        step(5, 2, &on(host, device, 5, 100, 3, b"")),
        step(250, 2, &on(host, device, 0, 3, 100, b"late")),
        step(0, 4, &on(device, host, 4, 3, 1, b"ping")),
        step(5, 2, &on(host, device, 3, 3, 1, b"ping")),
    ];
    let nat64 = [
        step(0, 4, &on(device, v4, 0, 100, 3, b"publish")),
        step(5, 6, &[&[0][..], b"ack"].concat()),
        step(0, 4, &on(device, v4, 4, 1, 1, b"ping")),
        step(0, 134, &[0, 0]),
        step(0, 4, &on(device, v4, 0, 101, 3, b"again")),
        step(0, 7, &[1]),
        step(0, 7, &[3]),
    ];
    let refused: Vec<Vec<u8>> = (0..24)
        .flat_map(|to| {
            [
                step(100, 2, &on(host, to, 0, 100, 4, b"in")),
                step(100, 4, &on(device, to, 0, 100, 4, b"out")),
                step(100, 2, &on(to, device, 0, 100, 1, b"from")),
                step(100, 4, &on(device, to, 7, 6, 0, &[0; 20])),
            ]
        })
        .collect();
    let raw = [
        step(0, 0, &made(&on(host, device, 0, 100, 1, &[7; 1232]))),
        step(0, 0, &made(&on(host, device, 0, 100, 1, &[7; 1300]))),
        step(0, 1, &made(&on(device, v4, 0, 100, 3, &[7; 1232]))),
    ];
    let busy: Vec<Vec<u8>> = (100..200)
        .map(|port| step(1, 4, &on(port % 6, v4, 0, port, 3, b"more")))
        .collect();
    let all = [&controller[..], &asks, &nat64, &refused, &raw, &busy];
    all.iter().map(|steps| steps.concat()).collect()
}
