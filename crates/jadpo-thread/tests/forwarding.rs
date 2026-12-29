//! What passes between a home's network and a Thread one (area 11, "Jadpo as
//! a border router"; chunk MT19): over real sockets, on Linux, between
//! machines whose own kernels make and read the packets.
//!
//! Each test is a home of its own, as `routing.rs` makes them. The Thread
//! network is a device played by the border router's process, at the side
//! the radio has.

use std::io::ErrorKind;
use std::net::{IpAddr, Ipv6Addr, SocketAddr, SocketAddrV6, TcpStream, UdpSocket};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use futures_lite::future::block_on;
use jadpo_thread::border::gate::{INWARD, LEAST};
use jadpo_thread::border::nat64::Mapped;
use jadpo_thread::border::nd::Prefix;
use jadpo_thread::border::{BorderRouter, Links, Passage, Side, Whose, open};
use rustix::net::{
    AddressFamily, RecvFlags, SendFlags, SocketAddrAny, SocketType, ipproto, recvfrom, sendto,
    socket, sockopt,
};

use crate::border::{ROLE, in_a_network_of_its_own};
use crate::passing::{bare, datagram, icmp};
use crate::routing::{Machine, NETWORK, PATIENCE, bridge, network, run, say, until, wired};

const RUN: &str = "forwarding::a_machine_with_a_network_of_its_own";

/// Matter's port, and one of the device's own.
const MATTER: u16 = 5540;
const OWN: u16 = 40_000;

/// Where each machine echoes what it is sent, by either version of IP.
const ECHOES: u16 = 7000;

/// How long nothing is heard before nothing is coming.
const SILENCE: Duration = Duration::from_secs(1);

#[test]
#[ignore = "run by the tests below, in a network of its own"]
fn a_machine_with_a_network_of_its_own() {
    match std::env::var(ROLE).as_deref() {
        Ok("commands") => commands(),
        Ok("asks") => asks(),
        Ok("nat64") => nat64(),
        Ok("gains") => gains(),
        Ok("unread") => unread(),
        Ok("leaves nothing") => leaves_nothing(),
        Ok("hostile") => hostile(),
        Ok("addressless") => addressless(),
        #[cfg(feature = "testing")]
        Ok("over the air") => air::over_the_air(),
        #[cfg(feature = "testing")]
        Ok("radio") => return air::radio(),
        #[cfg(feature = "testing")]
        Ok("device") => return air::device(),
        Ok("host") => return host(),
        Ok("router") => return router(),
        _ => return,
    }
    say("done");
}

/// The chunk's own: a host on the link reaches a device's Matter port, and
/// is answered, and nothing else of the device's.
#[test]
fn a_host_reaches_a_thread_devices_matter_port_and_nothing_else() {
    a_home("commands");
}

/// A device reaches a host on the link, and nothing of the border router's
/// own machine or its other networks.
#[test]
fn a_thread_device_reaches_a_host_and_not_the_border_routers_machine() {
    a_home("asks");
}

/// The chunk's other half: a device reaches a host with no IPv6.
#[test]
fn a_thread_device_reaches_a_host_with_no_ipv6() {
    a_home("nat64");
}

/// Nor its machine by an address it has only just been given.
#[test]
fn a_thread_device_never_reaches_an_address_the_machine_gains() {
    a_home("gains");
}

/// While it can't read what addresses the machine has, any may be its own.
#[test]
fn nothing_passes_while_the_machines_addresses_cant_be_read() {
    a_home("unread");
}

/// Stopped, it leaves the machine as it was. Killed, all but the address it
/// gave itself in the range it gives the home.
#[test]
fn a_border_router_leaves_no_route_or_setting_behind() {
    a_home("leaves nothing");
}

/// Anything a machine on the link can send, as fast as it can.
#[test]
fn a_flood_reaches_no_device_faster_than_its_radio_goes() {
    a_home("hostile");
}

/// A machine that takes no address from its router knows none of the hosts
/// on the link, and says so.
#[test]
fn a_border_router_with_no_address_there_says_what_to_set() {
    a_home("addressless");
}

fn a_home(role: &str) {
    if let Some(said) = in_a_network_of_its_own(RUN, &[], role) {
        assert_eq!(said, "done");
    }
}

/// A border router whose radio is on the network it is told by number, and
/// the one device there: it echoes what comes to Matter's port and answers
/// pings, says all that comes, and sends what it is told.
fn router() {
    let interface = open().unwrap();
    wired();
    let number: u8 = std::env::var(NETWORK).unwrap().parse().unwrap();
    run(&format!(
        "ip address add 192.0.2.{number}/24 dev eth0 broadcast 192.0.2.255"
    ));
    // Another network of the machine's, as a VPN's or a container engine's.
    run("ip link add vpn type dummy");
    run("ip link set vpn up");
    run("ip address add 198.51.100.1/24 dev vpn");
    run("ip -6 address add fd77::1/64 dev vpn nodad");
    let links = Links {
        named: Some("eth0".to_string()),
        eligible: |_| false,
    };
    let router = BorderRouter::start(interface, links, |_| {}).unwrap();
    // What comes to the machine itself, whose answer the device never gets.
    let echoed = echoes();
    let own = network(number);
    let side = router.side();
    side.ours(own);
    side.has_nat64(Whose::Ours);
    let device = own.route.address(5);
    let (tell, heard) = channel();
    let mesh = side.clone();
    std::thread::spawn(move || a_device(&mesh, device, &tell));
    let mut nat64 = None;
    say("up");
    for line in std::io::stdin().lines().map_while(Result::ok) {
        let words: Vec<&str> = line.split(' ').collect();
        match words[..] {
            ["open"] => {
                let open =
                    |passage: &Passage| passage.is_passing && !side.beyond().ranges.is_empty();
                let passage = waits(&router, open);
                nat64 = passage.nat64;
                say(&format!("open {}", side.beyond().ranges[0]));
            }
            ["sends", to, port, data] => {
                let to = there(to, nat64);
                let sent = datagram((device, OWN), (to, port.parse().unwrap()), data.as_bytes());
                say(&hears(&side, &heard, sent));
            }
            ["pings", to] => {
                let to = there(to, nat64);
                let sent = icmp(device, to, 128, 0, &[0x12, 0x34, 0, 1, b'h', b'i']);
                say(&hears(&side, &heard, sent));
            }
            ["claims", from, to] => {
                let from = from.parse().unwrap();
                let sent = datagram((from, OWN), (there(to, nat64), ECHOES), b"claims");
                say(&hears(&side, &heard, sent));
            }
            ["connects", to] => {
                let sent = bare(device, there(to, nat64), 6, &[0; 20]);
                say(&hears(&side, &heard, sent));
            }
            [how @ ("gains" | "soon"), v6, v4] => {
                let (before, after) = match how {
                    "gains" => (500, 4000),
                    _ => (60, 60),
                };
                while heard.try_recv().is_ok() {}
                let to: [Ipv6Addr; 2] = [v6, v4].map(|to| there(to, nat64));
                let (stop, stopped) = channel::<()>();
                let mesh = side.clone();
                let sends = std::thread::spawn(move || {
                    while stopped.recv_timeout(Duration::from_millis(2))
                        == Err(RecvTimeoutError::Timeout)
                    {
                        for to in to {
                            mesh.leave(datagram((device, OWN), (to, ECHOES), b"gained"));
                        }
                    }
                });
                std::thread::sleep(Duration::from_millis(before));
                run(&format!("ip -6 address add {v6}/64 dev eth0 nodad"));
                run(&format!("ip address add {v4}/24 dev eth0"));
                std::thread::sleep(Duration::from_millis(after));
                drop(stop);
                sends.join().unwrap();
                let mut all: Vec<String> = heard.try_iter().collect();
                all.sort();
                all.dedup();
                say(&format!("heard {}", all.join(", ")));
            }
            ["echoed"] => say(&format!("echoed {}", echoed.try_iter().count())),
            ["passed"] => {
                let passed = router.passage().passed;
                say(&format!("passed {} {}", passed.inward, passed.outward));
            }
            ["refused"] => {
                let refused = router.passage().passed.refused;
                say(&format!("refused {refused:?}"));
            }
            ["sessions", count] => {
                let count: usize = count.parse().unwrap();
                waits(&router, |passage| passage.passed.sessions == count);
                say("counted");
            }
            ["reason"] => {
                let passage = waits(&router, |passage| passage.refused.is_some());
                say(&format!("reason {}", passage.refused.unwrap().fix()));
            }
            ["stop"] => {
                router.stop();
                say("stopped");
            }
            _ => panic!("{line}"),
        }
    }
}

/// Waits until what passes is as `is` has it.
fn waits(router: &BorderRouter, is: impl Fn(&Passage) -> bool) -> Passage {
    let start = Instant::now();
    loop {
        let now = router.passage();
        if is(&now) {
            return now;
        }
        assert!(start.elapsed() < PATIENCE, "{now:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// An address by itself, or an IPv4 one as a device has it.
fn there(address: &str, nat64: Option<Mapped>) -> Ipv6Addr {
    match address.parse().unwrap() {
        IpAddr::V6(address) => address,
        IpAddr::V4(address) => nat64.unwrap().address(address),
    }
}

/// Sends a packet of the device's, and says what comes back.
fn hears(side: &Side, heard: &Receiver<String>, sent: Vec<u8>) -> String {
    while heard.try_recv().is_ok() {}
    side.leave(sent);
    match heard.recv_timeout(SILENCE) {
        Ok(heard) => format!("heard {heard}"),
        Err(RecvTimeoutError::Timeout) => "heard nothing".to_string(),
        Err(RecvTimeoutError::Disconnected) => panic!("the device is gone"),
    }
}

fn a_device(side: &Side, own: Ipv6Addr, tell: &std::sync::mpsc::Sender<String>) {
    loop {
        let packet = block_on(side.next_in());
        let address =
            |at: usize| Ipv6Addr::from(<[u8; 16]>::try_from(&packet[at..at + 16]).unwrap());
        let (from, to) = (address(8), address(24));
        assert_eq!(to, own, "for another device");
        let word = |at: usize| u16::from_be_bytes([packet[at], packet[at + 1]]);
        let said = match (packet[6], packet[40]) {
            (17, _) => {
                let (port, at, data) = (word(40), word(42), &packet[48..]);
                if at != OWN {
                    side.leave(datagram((own, at), (from, port), data));
                }
                format!("{} from {from} {port}", String::from_utf8_lossy(data))
            }
            (58, 128) => {
                side.leave(icmp(own, from, 129, 0, &packet[44..]));
                format!("a ping from {from}")
            }
            (58, 129) => format!("a ping's answer from {from} {:x}", word(44)),
            (58, kind) => format!("error {kind} {} from {from}", packet[41]),
            (next, _) => panic!("a packet of {next}"),
        };
        let _ = tell.send(said);
    }
}

/// Echoes each datagram, by either version of IP: what was in each.
fn echoes() -> Receiver<String> {
    let socket = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, ECHOES)).unwrap();
    let (tell, heard) = channel();
    std::thread::spawn(move || {
        let mut room = [0; 2048];
        while let Ok((length, from)) = socket.recv_from(&mut room) {
            let _ = tell.send(String::from_utf8_lossy(&room[..length]).into_owned());
            let _ = socket.send_to(&room[..length], from);
        }
    });
    heard
}

/// A machine of the home's, which does as it is told.
fn host() {
    let set = |name: &str, to: &str| {
        std::fs::write(format!("/proc/sys/net/ipv6/conf/default/{name}"), to).unwrap();
    };
    let number: u8 = std::env::var(NETWORK).unwrap().parse().unwrap();
    set("accept_dad", "0");
    set("accept_ra_rt_info_max_plen", "64");
    // One has no IPv6 at all.
    set("disable_ipv6", if number == 40 { "1" } else { "0" });
    wired();
    run(&format!(
        "ip address add 192.0.2.{number}/24 dev eth0 broadcast 192.0.2.255"
    ));
    let _echoed = echoes();
    for line in std::io::stdin().lines().map_while(Result::ok) {
        let words: Vec<&str> = line.split(' ').collect();
        let said = match words[..] {
            ["sends", to, port, size] => {
                let data = "x".repeat(size.parse().unwrap());
                sends(
                    SocketAddr::new(to.parse().unwrap(), port.parse().unwrap()),
                    &data,
                )
            }
            ["connects", to, port] => {
                let to = SocketAddr::new(to.parse().unwrap(), port.parse().unwrap());
                match TcpStream::connect_timeout(&to, SILENCE) {
                    Ok(_) => "connected".to_string(),
                    Err(error) => shown(error.kind()),
                }
            }
            ["pings", to] => pings(to.parse().unwrap()),
            _ => panic!("{line}"),
        };
        say(&format!("got {said}"));
    }
}

fn shown(kind: ErrorKind) -> String {
    match kind {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => "nothing".to_string(),
        other => format!("{other:?}"),
    }
}

/// Sends a datagram, and says what comes back.
fn sends(to: SocketAddr, data: &str) -> String {
    let socket = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)).unwrap();
    socket.set_read_timeout(Some(SILENCE)).unwrap();
    let sent = socket
        .connect(to)
        .and_then(|()| socket.send(data.as_bytes()));
    if let Err(error) = sent {
        return shown(error.kind());
    }
    let mut room = [0; 2048];
    match socket.recv(&mut room) {
        Ok(length) => {
            assert_eq!(&room[..length], data.as_bytes());
            format!("{length} from {}", socket.local_addr().unwrap().ip())
        }
        Err(error) => shown(error.kind()),
    }
}

/// Pings `to`: whether it answers, or what another says.
fn pings(to: Ipv6Addr) -> String {
    let raw = socket(AddressFamily::INET6, SocketType::RAW, Some(ipproto::ICMPV6)).unwrap();
    sockopt::set_socket_timeout(&raw, sockopt::Timeout::Recv, Some(SILENCE)).unwrap();
    let asks = [128, 0, 0, 0, 0, 7, 0, 1, b'h', b'i'];
    let to = SocketAddrV6::new(to, 0, 0, 0);
    sendto(&raw, &asks, SendFlags::empty(), &to).unwrap();
    let mut room = [0; 2048];
    loop {
        let Ok((_, length, from)) = recvfrom(&raw, &mut room[..], RecvFlags::empty()) else {
            return "nothing".to_string();
        };
        let from = from.and_then(|by: SocketAddrAny| SocketAddrV6::try_from(by).ok());
        if from.is_some_and(|by| by.ip() == to.ip()) && room[0] == 129 {
            assert_eq!(&room[4..length], &asks[4..]);
            return "a ping's answer".to_string();
        }
    }
}

/// A home with a host, which has a way to the Thread network, and a border
/// router that is open: with where the device is.
fn a_home_with_one() -> (Machine, Machine, Ipv6Addr) {
    bridge();
    let host = Machine::of(RUN, "host", 10);
    let mut router = Machine::of(RUN, "router", 1);
    router.says("up");
    router.told("open");
    let range = router.says("open ");
    assert_eq!(range, network(1).range.to_string());
    let route = network(1).route;
    until(
        "had a way there",
        || host.ip("-6 route show") + &host.ip("-6 -o address show dev eth0"),
        |all| {
            let has = |what: Prefix| all.contains(what.to_string().trim_end_matches("::/64"));
            (has(route) && has(network(1).range)).then_some(())
        },
    );
    (host, router, route.address(5))
}

/// Tells a machine something, and hears what it says of it.
fn tells(machine: &mut Machine, line: &str) -> String {
    machine.told(line);
    machine.says("")
}

fn commands() {
    let (mut host, mut router, device) = a_home_with_one();
    let answered = tells(&mut host, &format!("sends {device} {MATTER} 20"));
    let near = answered.strip_prefix("got 20 from ").expect(&answered);
    assert_eq!(Prefix::of(near.parse().unwrap()), network(1).range);
    assert_eq!(
        tells(&mut host, &format!("pings {device}")),
        "got a ping's answer"
    );
    // The largest Thread takes; and a larger, which the host is told of. It
    // sends that one in pieces from then on, which don't pass.
    let largest = tells(&mut host, &format!("sends {device} {MATTER} 1232"));
    assert!(largest.starts_with("got 1232 from "), "{largest}");
    for _ in 0..2 {
        let larger = tells(&mut host, &format!("sends {device} {MATTER} 1300"));
        assert!(!larger.starts_with("got 1300"), "{larger}");
    }
    // Another port, and TCP, whose sender is told at once.
    let port = tells(&mut host, &format!("sends {device} 5683 4"));
    assert_eq!(port, "got PermissionDenied");
    let tcp = tells(&mut host, &format!("connects {device} {MATTER}"));
    assert_eq!(tcp, "got PermissionDenied");
    // The border router's own address there is the kernel's to answer.
    let held = router.ip("-6 -o address show dev jadpo0");
    let held = held.split_once("inet6 ").unwrap().1;
    let held = held.split_once('/').unwrap().0;
    let answered = tells(&mut host, &format!("pings {held}"));
    assert_eq!(answered, "got a ping's answer");
    let refused = tells(&mut router, "refused");
    assert!(refused.contains("elsewhere: 0"), "{refused}");
    assert!(refused.contains("here: 0"), "{refused}");
    // An address of another network's, on the link all the same.
    host.ip("-6 address add fd99::10/64 dev eth0 nodad");
    host.ip(&format!(
        "-6 route add {device}/128 via {} dev eth0 src fd99::10",
        router.address()
    ));
    let passed = tells(&mut router, "passed");
    let elsewhere = tells(&mut host, &format!("sends {device} {MATTER} 20"));
    assert_eq!(elsewhere, "got nothing");
    assert_eq!(tells(&mut router, "passed"), passed);
    let refused = tells(&mut router, "refused");
    assert!(refused.contains("elsewhere: 1"), "{refused}");
}

fn asks() {
    let (host, mut router, device) = a_home_with_one();
    let of = |machine: &Machine, name: &str, has: &str| {
        let listed = machine.ip(&format!("-6 -o address show dev {name} scope global"));
        let line = listed.lines().find(|line| line.contains(has)).unwrap();
        let address = line.split_once("inet6 ").unwrap().1;
        address.split_once('/').unwrap().0.to_string()
    };
    let there = of(&host, "eth0", "fd01:");
    assert_eq!(
        tells(&mut router, &format!("sends {there} {ECHOES} hello")),
        format!("heard hello from {there} {ECHOES}")
    );
    assert_eq!(
        tells(&mut router, &format!("pings {there}")),
        format!("heard a ping's answer from {there} 1234")
    );
    // Nothing listens there, as the host says itself.
    assert_eq!(
        tells(&mut router, &format!("sends {there} 7009 hello")),
        format!("heard error 1 4 from {there}")
    );
    // Its own machine echoes too, by every address it has: none of them is
    // reached.
    let near = of(&router, "eth0", "fd01:");
    for own in [
        near.as_str(),
        "fd77::1",
        "192.0.2.1",
        "198.51.100.1",
        "127.0.0.1",
        "::1",
    ] {
        assert_eq!(
            tells(&mut router, &format!("sends {own} {ECHOES} hello")),
            format!("heard error 1 1 from {near}"),
            "{own}"
        );
    }
    let held = of(&router, "jadpo0", "");
    assert_eq!(
        tells(&mut router, &format!("sends {held} {ECHOES} hello")),
        "heard nothing"
    );
    // Nor what a route alone makes the machine's, as some servers have it:
    // it is among no interface's addresses.
    let routed = network(1).range.address(0x99);
    router.ip(&format!("-6 route add local {routed}/128 dev lo"));
    router.ip("route add local 192.0.2.99/32 dev lo");
    assert_eq!(
        tells(&mut router, &format!("sends {routed} {ECHOES} hello")),
        "heard nothing"
    );
    let refused = tells(&mut router, &format!("sends 192.0.2.99 {ECHOES} hello"));
    assert!(refused.starts_with("heard error 1 1 from "), "{refused}");
    assert_eq!(tells(&mut router, "echoed"), "echoed 0");
    // Nor its other networks, or the internet.
    for beyond in ["fd77::9", "198.51.100.9", "2001:db8::1", "203.0.113.1"] {
        assert_eq!(
            tells(&mut router, &format!("sends {beyond} {ECHOES} hello")),
            format!("heard error 1 0 from {near}"),
            "{beyond}"
        );
    }
    assert_eq!(
        tells(&mut router, &format!("connects {there}")),
        format!("heard error 1 1 from {near}")
    );
    // Nor does anything leave in another's name.
    for from in [there.as_str(), near.as_str(), "fd77::1"] {
        assert_eq!(
            tells(&mut router, &format!("claims {from} {there}")),
            "heard nothing"
        );
    }
    assert_eq!(Prefix::of(device), network(1).route);
}

/// The device sends to two addresses nobody has, over and over, and the
/// border router's machine is given both meanwhile: it echoes whatever
/// comes to it.
fn gains() {
    let (_host, mut router, _) = a_home_with_one();
    let near = network(1).range.address(0x77);
    let heard = tells(&mut router, &format!("gains {near} 192.0.2.77"));
    // It is said to be refused, once it is the machine's.
    assert!(heard.contains("error 1 1 from "), "{heard}");
    assert_eq!(tells(&mut router, "echoed"), "echoed 0");
    // And given many more, one after another: the device sends to each as it
    // comes.
    for n in 0x80..0xA0 {
        let near = network(1).range.address(n);
        tells(&mut router, &format!("soon {near} 192.0.2.{n}"));
    }
    assert_eq!(tells(&mut router, "echoed"), "echoed 0");
}

/// The process may open nothing more, so it can't ask for the addresses
/// once they change, until it may.
fn unread() {
    let (host, mut router, _) = a_home_with_one();
    let listed = host.ip("-6 -o address show dev eth0 scope global");
    let there = listed.split_once("inet6 ").unwrap().1;
    let there = there.split_once('/').unwrap().0;
    let sends = format!("sends {there} {ECHOES} hello");
    let hello = format!("heard hello from {there} {ECHOES}");
    assert_eq!(tells(&mut router, &sends), hello);
    let id = router.running.id();
    let limits = run(&format!(
        "prlimit --pid {id} --nofile --noheadings --output SOFT"
    ));
    let lifts = format!("prlimit --pid {id} --nofile={}:", limits.trim());
    // It asks for its addresses at any word the kernel has of them, and one
    // said just as the limit comes down stops it as the one added below
    // does. So it has a few goes at passing still, with nothing changed.
    let mut goes = 0;
    loop {
        run(&format!("prlimit --pid {id} --nofile=3:"));
        let heard = tells(&mut router, &sends);
        if heard == hello {
            break;
        }
        goes += 1;
        assert!(goes < 5 && heard == "heard nothing", "{heard}, {goes} goes");
        run(&lifts);
        until(
            "passed again",
            || tells(&mut router, &sends),
            |heard| (heard == hello).then_some(()),
        );
    }
    router.ip("address add 198.51.100.7/24 dev vpn");
    for _ in 0..3 {
        assert_eq!(tells(&mut router, &sends), "heard nothing");
    }
    run(&lifts);
    until(
        "passes again",
        || tells(&mut router, &sends),
        |heard| (heard == hello).then_some(()),
    );
}

fn nat64() {
    let (_host, mut router, _) = a_home_with_one();
    let mut old = Machine::of(RUN, "host", 40);
    until(
        "had its address",
        || old.ip("-o address show dev eth0"),
        |all| all.contains("192.0.2.40").then_some(()),
    );
    assert!(!old.ip("-o address show dev eth0").contains("inet6"));
    let heard = tells(&mut router, &format!("sends 192.0.2.40 {ECHOES} hello"));
    let from = heard.strip_prefix("heard hello from ").expect(&heard);
    let (from, port) = from.split_once(' ').unwrap();
    assert_eq!(port, ECHOES.to_string());
    let from: Ipv6Addr = from.parse().unwrap();
    assert_eq!(from.octets()[12..], [192, 0, 2, 40]);
    assert_eq!(
        tells(&mut router, "pings 192.0.2.40"),
        format!("heard a ping's answer from {from} 1234")
    );
    assert_eq!(tells(&mut router, "sessions 2"), "counted");
    // Nothing listens there, and nobody is there, which nobody says.
    assert_eq!(
        tells(&mut router, "sends 192.0.2.40 7009 hello"),
        format!("heard error 1 4 from {from}")
    );
    assert_eq!(tells(&mut router, "sessions 2"), "counted");
    assert_eq!(
        tells(&mut router, "sends 192.0.2.41 7009 hello"),
        "heard nothing"
    );
    assert_eq!(tells(&mut router, "sessions 3"), "counted");
    // No way to it, by its own network's broadcast address or another's.
    for not_one in ["192.0.2.255", "192.0.2.0", "255.255.255.255", "224.0.0.1"] {
        let refused = tells(&mut router, &format!("sends {not_one} {ECHOES} hello"));
        assert!(refused.starts_with("heard error 1 0 from "), "{refused}");
    }
    // The host sees this machine alone, and has no way in by it.
    let back = tells(&mut old, &format!("sends 192.0.2.1 {OWN} 4"));
    assert_eq!(back, "got ConnectionRefused");
    let passed = tells(&mut router, "passed");
    assert!(passed.starts_with("passed 2 "), "{passed}");
}

/// What there is of the machine's networks to be left behind: its settings
/// for IPv6 and IPv4, its routes in every table, its rules and interfaces.
fn left(machine: &Machine) -> String {
    let id = machine.running.id();
    let settings = "for f in $(find /proc/sys/net/ipv4 /proc/sys/net/ipv6 -type f); do echo $f=$(cat $f 2>/dev/null); done";
    let output = std::process::Command::new("nsenter")
        .arg(format!("--net=/proc/{id}/ns/net"))
        .args(["sh", "-c", &format!("mount -t proc proc /proc; {settings}")])
        .output()
        .unwrap();
    let settings = String::from_utf8(output.stdout).unwrap();
    let counts = |line: &&str| {
        // How much was sent, by whom and when, isn't a setting.
        let changes = [
            "route/flush",
            "nf_conntrack_count",
            "stable_secret",
            "random",
        ];
        !changes.iter().any(|name| line.contains(name)) && !line.contains("/jadpo0/")
    };
    let mut settings: Vec<&str> = settings.lines().filter(counts).collect();
    settings.sort_unstable();
    [
        settings.join("\n"),
        machine.ip("-6 route show table all"),
        machine.ip("-4 route show table all"),
        machine.ip("-6 rule"),
        machine.ip("-o link show"),
    ]
    .join("\n")
}

fn leaves_nothing() {
    bridge();
    let mut router = Machine::of(RUN, "router", 1);
    router.says("up");
    router.told("open");
    router.says("open ");
    let route = network(1).route.to_string();
    let during = left(&router);
    let to_thread = |all: &str| {
        let by_jadpo = |line: &&str| line.starts_with(&route) && line.contains("dev jadpo0");
        all.lines().filter(by_jadpo).count()
    };
    assert_eq!(to_thread(&during), 1, "{during}");
    assert!(during.contains("ipv6/conf/all/forwarding=0"), "{during}");
    router.told("stop");
    router.says("stopped");
    let after = left(&router);
    assert!(
        !after.contains("jadpo") && !after.contains(&route),
        "{after}"
    );
    // All else is as it was, but for the range it gave, which it took back.
    let settings = |all: &str| {
        let is_one = |line: &&str| line.starts_with("/proc/");
        all.lines()
            .filter(is_one)
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert!(settings(&after).len() > 100);
    assert_eq!(settings(&during), settings(&after));

    // Killed, with nobody to take anything back.
    let mut killed = Machine::of(RUN, "router", 2);
    killed.says("up");
    killed.told("open");
    killed.says("open ");
    // Its network outlives it, by another program in it.
    let id = killed.running.id();
    let mut other = std::process::Command::new("nsenter")
        .arg(format!("--net=/proc/{id}/ns/net"))
        .args(["sleep", "60"])
        .spawn()
        .unwrap();
    until(
        "had another program",
        || {
            let link = |id: u32| std::fs::read_link(format!("/proc/{id}/ns/net"));
            format!("{}", link(other.id()).ok() == link(id).ok())
        },
        |same| (same == "true").then_some(()),
    );
    killed.running.kill().unwrap();
    killed.running.wait().unwrap();
    let ip = |arguments: &str| {
        run(&format!(
            "nsenter --net=/proc/{}/ns/net ip {arguments}",
            other.id()
        ))
    };
    assert!(!ip("-o link show").contains("jadpo"));
    let routes = ip("-6 route show table all");
    assert!(!routes.contains("jadpo"), "{routes}");
    assert!(!routes.contains(&network(2).route.to_string()), "{routes}");
    // The address it gave itself is the kernel's to take away, and the
    // network's route with it, in half an hour at most.
    let given = network(2).range;
    let named = given.to_string();
    let named = named.trim_end_matches("::/64");
    let mine = ip("-6 -o address show dev eth0");
    let mine: Vec<&str> = mine.lines().filter(|line| line.contains(named)).collect();
    assert!(!mine.is_empty());
    for address in mine {
        let lasts = address.split_once("valid_lft ").unwrap().1;
        let lasts: u32 = lasts.split_once("sec").unwrap().0.parse().unwrap();
        assert!(lasts <= 1800, "{address}");
    }
    let _ = other.kill();
    let _ = other.wait();
}

fn hostile() {
    let (mut host, mut router, device) = a_home_with_one();
    // A machine there, with the border router's hardware address, sends it
    // whatever it can: broken packets, ones from anywhere, and good ones.
    let to = router.ip("-o link show dev eth0");
    let to = to.split_once("link/ether ").unwrap().1;
    let to = to.split(' ').next().unwrap().to_string();
    run(&format!("ip -6 route add {} dev home", network(1).route));
    run(&format!(
        "ip -6 neighbour replace {device} lladdr {to} dev home"
    ));
    let raw = socket(AddressFamily::INET6, SocketType::RAW, Some(ipproto::RAW)).unwrap();
    let start = Instant::now();
    let before = tells(&mut router, "passed");
    let mut sent = 0_u32;
    let near = network(1).range;
    while start.elapsed() < Duration::from_secs(5) {
        let mut random = [0; 128];
        getrandom::fill(&mut random).unwrap();
        let last = u64::from(random[0]) + 2000;
        let from = match random[1] % 4 {
            0 => Ipv6Addr::from(<[u8; 16]>::try_from(&random[2..18]).unwrap()),
            1 => device,
            _ => near.address(last),
        };
        let packet = match random[2] % 4 {
            0 => bare(from, device, random[3], &random[4..]),
            1 => icmp(from, device, random[3], random[4], &random[5..]),
            _ => datagram((from, 9), (device, MATTER), &random[..40]),
        };
        let to = SocketAddrV6::new(device, 0, 0, 0);
        let _ = sendto(&raw, &packet, SendFlags::empty(), &to);
        sent += 1;
    }
    let count = |said: &str| -> u32 {
        let first = said.strip_prefix("passed ").unwrap().split(' ').next();
        first.unwrap().parse().unwrap()
    };
    let took = start.elapsed();
    let passed = count(&tells(&mut router, "passed")) - count(&before);
    assert!(sent > 2000, "{sent}");
    let least = u32::try_from(LEAST).unwrap();
    let most = INWARD / least * (u32::try_from(took.as_secs()).unwrap() + 4);
    assert!(
        (20..=most).contains(&passed),
        "{passed} of {sent}, at most {most}"
    );
    // Once it is over, a host is answered as before.
    std::thread::sleep(Duration::from_secs(3));
    let answered = tells(&mut host, &format!("sends {device} {MATTER} 20"));
    assert!(answered.starts_with("got 20 from "), "{answered}");
}

fn addressless() {
    use jadpo_thread::border::nd;

    bridge();
    let mut router = Machine::of(RUN, "router", 1);
    router.says("up");
    // The home's own router gives it a range, of which this machine, as one
    // that forwards does, takes no address.
    let id = router.running.id();
    run(&format!(
        "nsenter --net=/proc/{id}/ns/net sysctl -qw net.ipv6.conf.eth0.accept_ra=0"
    ));
    let raw = socket(AddressFamily::INET6, SocketType::RAW, Some(ipproto::ICMPV6)).unwrap();
    sockopt::set_ipv6_multicast_hops(&raw, 255).unwrap();
    let index = rustix::net::netdevice::name_to_index(&raw, "home").unwrap();
    let range = nd::Range {
        prefix: Prefix::of("2001:db8:1::".parse().unwrap()),
        preferred: 3600,
        valid: 7200,
    };
    let message = nd::advertisement(false, false, &[range], &[]);
    let (stop, stopped) = channel::<()>();
    let neighbour = std::thread::spawn(move || {
        while stopped.recv_timeout(Duration::from_millis(500)).is_err() {
            let to = SocketAddrV6::new(nd::HOSTS, 0, 0, index);
            let _ = sendto(&raw, &message, SendFlags::empty(), &to);
        }
    });
    let reason = tells(&mut router, "reason");
    assert!(
        reason.contains("Set `net.ipv6.conf.eth0.accept_ra=2` with `sysctl`"),
        "{reason}"
    );
    let _ = stop.send(());
    neighbour.join().unwrap();
}

/// The same with a radio, simulated, and OpenThread on either side of it.
#[cfg(feature = "testing")]
mod air {
    use std::path::Path;

    use jadpo_thread::testing::Task;
    use jadpo_thread::{Config, Happened, Mesh, Radio};
    use zeroize::Zeroizing;

    use super::*;
    use crate::network::{bytes, dataset, registers};
    use crate::simulated::Air;

    /// What the network's data says is what a device goes by, and what
    /// OpenThread takes of what it is given is what gets there.
    #[test]
    fn hosts_and_a_device_reach_each_other_over_the_air() {
        // Built here, where there is a network to build with.
        drop(Air::new(6).radio(1));
        a_home("over the air");
    }

    pub(super) fn over_the_air() {
        bridge();
        let radios = Air::new(6);
        let (ours, theirs) = (radios.radio(1), radios.radio(2));
        let network = dataset();
        let mut host = Machine::of(RUN, "host", 10);
        let mut old = Machine::of(RUN, "host", 40);
        let mut router = Machine::of(RUN, "radio", 1);
        router.told(&ours.path().display().to_string());
        router.told(&network);
        router.says("joined");
        let mut device = Machine::of(RUN, "device", 30);
        device.told(&theirs.path().display().to_string());
        device.told(&network);
        device.says("registered ");
        let at = router.says("reached at ");
        // The largest a Thread network carries, in many frames, each way.
        for size in [20, 1232] {
            until(
                "had an answer",
                || tells(&mut host, &format!("sends {at} {MATTER} {size}")),
                |said| said.starts_with(&format!("got {size} from ")).then_some(()),
            );
        }
        let of = host.ip("-6 -o address show dev eth0 scope global");
        let near = of.split_once("inet6 ").unwrap().1;
        let near = near.split_once('/').unwrap().0;
        device.told(&format!("asks [{near}]:{ECHOES} hello"));
        assert_eq!(device.says("answered "), format!("hello by {near}"));
        device.told(&format!("asks 192.0.2.40:{ECHOES} hello"));
        let by = device.says("answered hello by ");
        let by: Ipv6Addr = by.parse().unwrap();
        assert_eq!(by.octets()[12..], [192, 0, 2, 40]);
        // What the page says of Jadpo's own machine holds there too.
        let own = router.ip("-6 -o address show dev eth0 scope global");
        let own = own.split_once("inet6 ").unwrap().1;
        let own = own.split_once('/').unwrap().0;
        device.told(&format!("asks [{own}]:{ECHOES} hello"));
        std::thread::sleep(Duration::from_secs(5));
        assert_eq!(tells(&mut router, "refused here"), "some");
        device.told("said");
        assert_eq!(device.says(""), "nothing more");
        assert_eq!(
            tells(&mut old, "sends 192.0.2.1 40000 4"),
            "got ConnectionRefused"
        );
    }

    /// A border router with a radio at the path it is told, on the network
    /// it is told.
    pub(super) fn radio() {
        let interface = open().unwrap();
        wired();
        run("ip address add 192.0.2.1/24 dev eth0 broadcast 192.0.2.255");
        echoes();
        let links = Links {
            named: Some("eth0".to_string()),
            eligible: |_| false,
        };
        let router = BorderRouter::start(interface, links, |_| {}).unwrap();
        let side = router.side();
        let mut lines = std::io::stdin().lines().map_while(Result::ok);
        let config = Config {
            device: lines.next().unwrap().into(),
            dataset: Zeroizing::new(bytes(&lines.next().unwrap())),
            mesh: Mesh::default(),
            border: Some(side.clone()),
        };
        let _radio = Radio::start(config, |happened| match happened {
            Happened::Joined { .. } => say("joined"),
            Happened::Refused(why) => say(&format!("refused {why}")),
            Happened::Lost(why) | Happened::Stopped(why) => say(&format!("lost {why}")),
        })
        .unwrap();
        let start = Instant::now();
        let at = loop {
            let range = side.network().map(|network| network.route);
            let registered = side.registered();
            let mut all = registered.iter().flat_map(|one| &one.addresses);
            if let Some(at) = all.find(|at| Some(Prefix::of(**at)) == range) {
                break *at;
            }
            assert!(start.elapsed() < PATIENCE, "{registered:?}");
            std::thread::sleep(Duration::from_millis(50));
        };
        say(&format!("reached at {at}"));
        for line in lines {
            assert_eq!(line, "refused here");
            let refused = router.passage().passed.refused;
            say(if refused.here > 0 { "some" } else { "none" });
        }
        router.stop();
    }

    /// A device with a radio at the path it is told, on the network it is
    /// told, that echoes what it is sent.
    pub(super) fn device() {
        wired();
        let echo = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = echo.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut room = [0; 2048];
            while let Ok((length, from)) = echo.recv_from(&mut room) {
                let _ = echo.send_to(&room[..length], from);
            }
        });
        let next = || {
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).unwrap();
            line.trim().to_string()
        };
        let (radio, network) = (next(), next());
        let (send, tasks) = async_channel::unbounded();
        send.send_blocking(registers()).unwrap();
        std::thread::spawn(move || {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                let words: Vec<&str> = line.split(' ').collect();
                match words[..] {
                    ["asks", host, text] => {
                        let task = Task::Ask(host.parse().unwrap(), text.to_string());
                        send.send_blocking(task).unwrap();
                    }
                    ["said"] => say("nothing more"),
                    _ => panic!("{line}"),
                }
            }
            std::process::exit(0);
        });
        let say = |said: String| say(&said);
        let why =
            jadpo_thread::testing::run(Path::new(&radio), &bytes(&network), port, &tasks, &say);
        panic!("{why}");
    }
}
