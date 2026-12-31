//! A Thread device found on a home's network by what it registered (area 11,
//! "Jadpo as a border router"; chunk MT18): over real sockets, on Linux,
//! beside whatever else has mDNS's port there.
//!
//! Each test is a home of its own, as `routing.rs` makes them, and the one
//! looking for devices is on the bridge itself.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use domain::base::iana::Rtype;
use jadpo_thread::border::mdns::{Data, PORT};
use jadpo_thread::border::nd::{self, Prefix};
use jadpo_thread::border::publish::{AT_ONCE, EVERY, TTL};
use jadpo_thread::border::{BorderRouter, Links, Published, open};
use rustix::fd::OwnedFd;
use rustix::net::{AddressFamily, SendFlags, SocketType, ipproto, sendto, socket, sockopt};

use crate::border::{ROLE, in_a_network_of_its_own};
use crate::publisher::{INSTANCE, Line, Page, answer, name, plug, question, theirs};
use crate::routing::{Machine, NETWORK, PATIENCE, bridge, network, run, say, until, wired};

const RUN: &str = "publishing::a_machine_with_a_network_of_its_own";

const V6: Ipv6Addr = Ipv6Addr::new(0xFF02, 0, 0, 0, 0, 0, 0, 0xFB);
const V4: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const TYPE: &str = "_matter._tcp.local";

#[test]
#[ignore = "run by the tests below, in a network of its own"]
fn a_machine_with_a_network_of_its_own() {
    match std::env::var(ROLE).as_deref() {
        Ok("finds") => finds(),
        Ok("unrouted") => unrouted(),
        Ok("two") => two(),
        Ok("shares") => shares(),
        Ok("hostile") => hostile(),
        Ok("router") => return router(),
        _ => return,
    }
    say("done");
}

/// The chunk's own: a host on the link finds a Thread device's Matter
/// service, and loses it when the device leaves, however it does.
#[test]
fn a_host_finds_a_thread_device_and_loses_it_when_it_leaves() {
    a_home("finds");
}

/// Another border router is said to give the range, and no router here says
/// that it leads there: that is why none is found, until one does.
#[test]
fn a_range_no_router_here_leads_to_is_said_to_be_why() {
    a_home("unrouted");
}

/// The device goes from one border router to another, and back.
#[test]
fn two_border_routers_say_one_device_in_turn() {
    a_home("two");
}

/// Others on the machine have the port too, or keep it, and others on the
/// link a name.
#[test]
fn the_port_is_shared_and_a_name_is_left_to_whoever_has_it() {
    a_home("shares");
}

/// Anything a machine on the link can send, as fast as it can.
#[test]
fn a_flood_gets_few_answers_and_takes_no_name() {
    a_home("hostile");
}

fn a_home(role: &str) {
    if let Some(said) = in_a_network_of_its_own(RUN, &[], role) {
        assert_eq!(said, "done");
    }
}

/// A border router with the devices it is told of: `at` a port, for so many
/// seconds; `none`; `lost`, while the radio is; and `stop`.
fn router() {
    let interface = open().unwrap();
    wired();
    let number: u8 = std::env::var(NETWORK).unwrap().parse().unwrap();
    run(&format!(
        "ip address add 192.0.2.{number}/24 dev eth0 broadcast 192.0.2.255"
    ));
    let links = Links {
        named: None,
        eligible: |name| name == "eth0",
    };
    let router = BorderRouter::start(interface, links, |_| {}).unwrap();
    let own = network(number);
    let side = router.side();
    side.ours(own);
    // Another program's on the machine, beside the one that Jadpo is.
    let mut others: Vec<UdpSocket> = Vec::new();
    say("up");
    for line in std::io::stdin().lines().map_while(Result::ok) {
        let words: Vec<&str> = line.split(' ').collect();
        match words[..] {
            ["at", port, secs] => {
                let lasts = Duration::from_secs(secs.parse().unwrap());
                let mut one = plug(Instant::now() + lasts);
                one.port = port.parse().unwrap();
                one.addresses = vec![own.route.address(5), "fe80::5".parse().unwrap()];
                side.devices(vec![one]);
            }
            ["none"] => side.devices(Vec::new()),
            ["lost"] => side.lost(),
            ["another's"] => side.anothers(own.route),
            ["the", "home's"] => side.anothers(own.range),
            ["keeps"] => others.push(UdpSocket::bind(("::", PORT)).unwrap()),
            ["shares"] => {
                let shared = shared(AddressFamily::INET6);
                let every = SocketAddrV6::new(Ipv6Addr::UNSPECIFIED, PORT, 0, 0);
                rustix::net::bind(&shared, &every).unwrap();
                let shared = UdpSocket::from(shared);
                shared.set_read_timeout(Some(PATIENCE)).unwrap();
                others.push(shared);
            }
            ["lets", "go"] => others.clear(),
            // What is sent to this machine alone, among what is to all.
            ["heard"] => {
                let mut room = [0; 9000];
                let said = loop {
                    let (length, _) = others[0].recv_from(&mut room).unwrap();
                    let text = String::from_utf8_lossy(&room[..length]).into_owned();
                    if text.starts_with("for it alone") {
                        break text;
                    }
                };
                say(&format!("heard {said}"));
                continue;
            }
            ["shows", ref expected @ ..] => {
                let expected = expected.join(" ");
                until(
                    &expected,
                    || shown(&router.published()),
                    |now| (now == expected).then_some(()),
                );
                say(&format!("shows {expected}"));
                continue;
            }
            ["stop"] => break,
            _ => panic!("{line}"),
        }
        say("did");
    }
    router.stop();
    drop(router);
    say("stopped");
    let _ = std::io::stdin().lines().next();
}

fn shown(published: &Published) -> String {
    let refused = match &published.refused {
        Some(refused) => format!(", {refused:?}"),
        None => String::new(),
    };
    let count = published.count;
    format!(
        "{} here, {} elsewhere{refused}",
        count.devices, count.elsewhere
    )
}

/// Has the border router do `what`.
fn tells(router: &mut Machine, what: &str) {
    router.told(what);
    router.says("did");
}

fn shows(router: &mut Machine, what: &str) {
    router.told(&format!("shows {what}"));
    router.says(&format!("shows {what}"));
}

/// A socket others may have the port of.
fn shared(family: AddressFamily) -> OwnedFd {
    let shared = socket(family, SocketType::DGRAM, None).unwrap();
    sockopt::set_socket_reuseaddr(&shared, true).unwrap();
    shared
}

/// A machine on the link that speaks mDNS, by one version of IP.
struct Ear {
    socket: UdpSocket,
    group: SocketAddr,
    /// This machine's own addresses, as `ip` lists them.
    own: String,
}

impl Ear {
    fn index() -> u32 {
        nix::net::if_::if_nametoindex("home").unwrap()
    }

    fn v6() -> Ear {
        let index = Ear::index();
        let own = shared(AddressFamily::INET6);
        sockopt::set_ipv6_v6only(&own, true).unwrap();
        let every = SocketAddrV6::new(Ipv6Addr::UNSPECIFIED, PORT, 0, 0);
        rustix::net::bind(&own, &every).unwrap();
        sockopt::set_ipv6_multicast_if(&own, index).unwrap();
        let own = UdpSocket::from(own);
        own.join_multicast_v6(&V6, index).unwrap();
        let group = SocketAddrV6::new(V6, PORT, 0, index).into();
        Ear::of(own, group)
    }

    fn v4() -> Ear {
        let own = shared(AddressFamily::INET);
        let every = std::net::SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, PORT);
        rustix::net::bind(&own, &every).unwrap();
        let own = UdpSocket::from(own);
        let address = Ipv4Addr::new(192, 0, 2, 100);
        own.join_multicast_v4(&V4, &address).unwrap();
        Ear::of(own, (V4, PORT).into())
    }

    fn of(socket: UdpSocket, group: SocketAddr) -> Ear {
        let own = run("ip -o address show dev home");
        Ear { socket, group, own }
    }

    fn says(&self, message: &[u8]) {
        let _ = self.socket.send_to(message, self.group);
    }

    /// The messages of others heard for `time`, and from where.
    fn hears(&self, time: Duration) -> Vec<(SocketAddr, Page)> {
        let end = Instant::now() + time;
        let mut heard = Vec::new();
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return heard;
            }
            self.socket.set_read_timeout(Some(left)).unwrap();
            let mut room = [0; 9000];
            let Ok((length, from)) = self.socket.recv_from(&mut room) else {
                continue;
            };
            let is_own = self.own.contains(&format!(" {}/", from.ip()));
            if !is_own {
                heard.push((from, Page::read(&room[..length])));
            }
        }
    }

    /// What is answered of `asked` within a second and a half, as whoever
    /// asks takes it.
    fn asks(&self, asked: &str, kind: Rtype) -> Vec<Line> {
        self.says(&question(&[(asked, kind)], &[], false));
        let heard = self.hears(Duration::from_millis(1500));
        let answers = heard.into_iter().filter(|(_, page)| page.answer);
        let lines = answers.flat_map(|(_, page)| page.answers.into_iter().chain(page.beside));
        lines.collect()
    }

    /// Where the plug is, by what it is asked: its port and addresses, once
    /// `right` says they are as they should be.
    fn finds(&self, right: impl Fn(&Found) -> bool) -> Found {
        let start = Instant::now();
        loop {
            let lines = self.asks(TYPE, Rtype::PTR);
            let found = Found::of(&lines);
            if right(&found) {
                return found;
            }
            assert!(start.elapsed() < PATIENCE, "{lines:#?}");
        }
    }

    fn loses(&self) {
        self.finds(|found| *found == Found::default());
    }
}

/// What a host makes of the answers: the last of each record holds, and one
/// that lasts no time is none.
#[derive(Debug, Default, PartialEq, Eq)]
struct Found {
    ports: Vec<u16>,
    addresses: Vec<Ipv6Addr>,
}

impl Found {
    fn of(lines: &[Line]) -> Found {
        let mut there: Vec<&Line> = Vec::new();
        for line in lines {
            assert!(line.ttl <= TTL, "{line:?}");
            there.retain(|one| (&one.owner, &one.says) != (&line.owner, &line.says));
            if line.ttl > 0 {
                there.push(line);
            }
        }
        let named = there
            .iter()
            .any(|line| line.says == format!("PTR {INSTANCE}"));
        let mut found = Found::default();
        for line in there.iter().filter(|_| named) {
            let words: Vec<&str> = line.says.split(' ').collect();
            match words[..] {
                ["SRV", port, _] if line.owner == INSTANCE => {
                    found.ports.push(port.parse().unwrap());
                }
                ["AAAA", address] => found.addresses.push(address.parse().unwrap()),
                _ => {}
            }
        }
        found
    }

    fn is_at(&self, port: u16, by: u8) -> bool {
        self.ports == [port] && self.addresses == [network(by).route.address(5)]
    }
}

fn a_link() {
    bridge();
    run("ip address add 192.0.2.100/24 dev home");
    run("ip address add fe80::99/64 dev home nodad");
}

fn a_router(number: u8) -> Machine {
    let mut router = Machine::of(RUN, "router", number);
    router.says("up");
    router
}

fn finds() {
    a_link();
    let mut router = a_router(1);
    let ears = [Ear::v6(), Ear::v4()];
    ears[0].loses();
    tells(&mut router, "at 5540 7200");
    for ear in &ears {
        ear.finds(|found| found.is_at(5540, 1));
    }
    shows(&mut router, "1 here, 0 elsewhere");
    // A resolver that only knows DNS asks the group too, and is answered by
    // itself, from the port it asked.
    let index = Ear::index();
    let group = SocketAddrV6::new(V6, PORT, 0, index);
    for (own, to) in [
        (format!("[fe80::99%{index}]:0"), SocketAddr::from(group)),
        ("192.0.2.100:0".to_string(), (V4, PORT).into()),
    ] {
        let plain = UdpSocket::bind(own.parse::<SocketAddr>().unwrap()).unwrap();
        plain.set_read_timeout(Some(PATIENCE)).unwrap();
        plain
            .send_to(&question(&[(INSTANCE, Rtype::SRV)], &[], false), to)
            .unwrap();
        let mut room = [0; 2048];
        let (length, from) = plain.recv_from(&mut room).unwrap();
        assert_eq!(from.port(), PORT);
        let page = Page::read(&room[..length]);
        assert_eq!(page.questions.len(), 1);
        assert!(Found::of(&page.answers) == Found::default() && page.answers.len() == 1);
        assert!(page.answers[0].says.starts_with("SRV 5540 "), "{page:?}");
    }

    // It moves, and leaves.
    tells(&mut router, "at 5541 7200");
    for ear in &ears {
        ear.finds(|found| found.is_at(5541, 1));
    }
    tells(&mut router, "none");
    ears.iter().for_each(Ear::loses);
    shows(&mut router, "0 here, 0 elsewhere");

    // Its lease ends with no word from it, and that is said.
    tells(&mut router, "at 5540 8");
    ears[1].finds(|found| found.is_at(5540, 1));
    until(
        "said to be gone",
        || format!("{:?}", ears[0].hears(Duration::from_millis(500))),
        |heard| heard.contains("ttl: 0").then_some(()),
    );
    ears.iter().for_each(Ear::loses);

    // The range is another border router's, by the word of the Thread
    // network alone: no router here leads there.
    tells(&mut router, "at 5540 7200");
    ears[0].finds(|found| found.is_at(5540, 1));
    tells(&mut router, "another's");
    until(
        "taken back",
        || format!("{:?}", ears[0].hears(Duration::from_millis(500))),
        |heard| heard.contains("ttl: 0").then_some(()),
    );
    ears.iter().for_each(Ear::loses);
    // Then one does, as that border router itself.
    leads(network(1).route);
    ears[0].finds(|found| found.is_at(5540, 1));

    // The radio is lost for a moment, and nothing with it.
    tells(&mut router, "lost");
    ears[0].finds(|found| found.is_at(5540, 1));

    // It is said to be the home's own range, which a router leads to and
    // machines here are in.
    tells(&mut router, "the home's");
    leads(network(1).range);
    ears.iter().for_each(Ear::loses);
    tells(&mut router, "another's");
    ears[0].finds(|found| found.is_at(5540, 1));

    // The app stops, and takes it back before it is gone.
    ears[0].hears(Duration::from_millis(10));
    router.told("stop");
    router.says("stopped");
    let heard = ears[0].hears(Duration::from_millis(500));
    let gone = heard.iter().flat_map(|(_, page)| &page.answers);
    let gone: Vec<&Line> = gone.filter(|line| line.ttl == 0).collect();
    assert!(
        gone.iter().any(|line| line.says.starts_with("PTR ")),
        "{heard:?}"
    );
    ears.iter().for_each(Ear::loses);
    drop(router);

    // Killed, it takes nothing back, and what it said runs out.
    let mut router = a_router(3);
    tells(&mut router, "at 5540 7200");
    ears[0].finds(|found| found.is_at(5540, 3));
    router.running.kill().unwrap();
    router.running.wait().unwrap();
    ears.iter().for_each(Ear::loses);
}

fn unrouted() {
    a_link();
    let mut router = a_router(1);
    tells(&mut router, "another's");
    tells(&mut router, "at 5540 7200");
    shows(&mut router, "0 here, 0 elsewhere, Unrouted");
    leads(network(1).route);
    shows(&mut router, "1 here, 0 elsewhere");
}

/// Says that a router on the link leads to `route`, which is on none.
fn leads(route: Prefix) {
    let raw = socket(AddressFamily::INET6, SocketType::RAW, Some(ipproto::ICMPV6)).unwrap();
    sockopt::set_ipv6_multicast_hops(&raw, 255).unwrap();
    let index = Ear::index();
    let message = nd::advertisement(false, false, &[], &[(route, 1800)]);
    let to = SocketAddrV6::new(nd::HOSTS, 0, 0, index);
    sendto(&raw, &message, SendFlags::empty(), &to).unwrap();
}

fn two() {
    a_link();
    let mut routers = [1, 2].map(a_router);
    let ear = Ear::v6();
    tells(&mut routers[0], "at 5540 7200");
    ear.finds(|found| found.is_at(5540, 1));
    // It registers with the other, which is where it is now.
    tells(&mut routers[1], "at 5541 7200");
    ear.finds(|found| found.is_at(5541, 2));
    shows(&mut routers[0], "0 here, 1 elsewhere");
    shows(&mut routers[1], "1 here, 0 elsewhere");
    // They leave it at that, once it has been said twice.
    ear.hears(Duration::from_secs(3));
    let heard = ear.hears(Duration::from_secs(5));
    assert!(heard.is_empty(), "{heard:?}");
    // Back it goes.
    tells(&mut routers[0], "at 5542 7300");
    ear.finds(|found| found.is_at(5542, 1));
    shows(&mut routers[1], "0 here, 1 elsewhere");
    // Once the one that has it stops, the other says what it has.
    routers[0].told("stop");
    routers[0].says("stopped");
    ear.finds(|found| found.is_at(5541, 2));
}

fn shares() {
    a_link();
    let mut router = a_router(1);
    let ear = Ear::v6();
    // One that keeps the port to itself leaves none to Jadpo, for as long
    // as it does.
    tells(&mut router, "keeps");
    tells(&mut router, "at 5540 7200");
    shows(&mut router, "0 here, 0 elsewhere, Taken");
    ear.loses();
    tells(&mut router, "lets go");
    ear.finds(|found| found.is_at(5540, 1));

    // One that shares it has all that is sent to the machine alone, whether
    // it came first or last.
    for turn in 0..2 {
        if turn == 1 {
            tells(&mut router, "none");
            tells(&mut router, "lets go");
            ear.loses();
        }
        tells(&mut router, "shares");
        tells(&mut router, "at 5540 7200");
        ear.finds(|found| found.is_at(5540, 1));
        for number in 0..5 {
            let to = SocketAddrV6::new(router.address(), PORT, 0, Ear::index());
            let said = format!("for it alone {number}");
            ear.socket.send_to(said.as_bytes(), to).unwrap();
            router.told("heard");
            router.says(&format!("heard {said}"));
        }
        tells(&mut router, "lets go");
    }

    // The name is another's on the link, who says so when it is asked for.
    tells(&mut router, "none");
    ear.loses();
    std::thread::sleep(Duration::from_secs(3));
    tells(&mut router, "at 5540 7200");
    // Each time, as an answer may come too late to count: until Jadpo leaves
    // it the name. The host's name is asked for beside it, and nobody's.
    let left = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let end = Instant::now() + PATIENCE;
            let asked = format!("{INSTANCE} ANY");
            while !left.load(Ordering::SeqCst) && Instant::now() < end {
                for (_, page) in ear.hears(Duration::from_millis(100)) {
                    if !page.answer && page.questions.contains(&asked) {
                        let host = name("another.local");
                        let place = Data::Place { port: 9, host };
                        ear.says(&answer(&[theirs(INSTANCE, place, 120)]));
                    }
                }
            }
        });
        shows(&mut router, "0 here, 1 elsewhere");
        left.store(true, Ordering::SeqCst);
    });
    ear.loses();
}

fn hostile() {
    a_link();
    let mut router = a_router(1);
    let ear = Ear::v6();
    tells(&mut router, "at 5540 7200");
    ear.finds(|found| found.is_at(5540, 1));
    let time = Duration::from_secs(8);
    let end = Instant::now() + time;
    let flood = std::thread::spawn(move || {
        let senders = [Ear::v6(), Ear::v4()];
        let whole = question(
            &[(TYPE, Rtype::PTR), (INSTANCE, Rtype::ANY)],
            &[theirs(TYPE, Data::Named(name("x.local")), 9)],
            false,
        );
        let mut random = [0_u8; 256];
        let mut sent = 0_u32;
        while Instant::now() < end {
            getrandom::fill(&mut random).unwrap();
            for sender in &senders {
                sender.says(&whole);
                // Broken here and there, or no message at all.
                let mut broken = whole.clone();
                for pair in random.chunks(2).take(3) {
                    let at = usize::from(pair[0]) % broken.len();
                    broken[at] = pair[1];
                }
                // It is still a question: whoever answers in the plug's name
                // has it.
                broken[2] &= 0x7F;
                broken[8..10].fill(0);
                sender.says(&broken);
                sender.says(&random);
                sent += 3;
            }
            // Faster, and what is answered is lost among it.
            std::thread::sleep(Duration::from_millis(2));
        }
        sent
    });
    let heard = ear.hears(time);
    let sent = flood.join().unwrap();
    assert!(sent > 1000, "{sent}");
    let said = heard.iter().filter(|(_, page)| page.answer).count();
    let most = AT_ONCE as usize + (time.as_millis() / EVERY.as_millis()) as usize;
    assert!(said >= 4 && said <= most, "{said} of {sent}");
    // Each at most once a second.
    let named = |page: &Page| page.all().iter().filter(|one| one.contains("SRV ")).count();
    let places: usize = heard.iter().map(|(_, page)| named(page)).sum();
    assert!(places <= 10, "{places} of {sent}");
    ear.finds(|found| found.is_at(5540, 1));
    assert_eq!(
        Prefix::of(network(1).route.address(5)),
        network(1).route,
        "where it is found is the Thread network's"
    );
    shows(&mut router, "1 here, 0 elsewhere");
}
