//! A border router on a home's network (area 11, "Jadpo as a border
//! router"; chunk MT17), as the other machines there find it: Linux's own
//! handling of what it announces, over real sockets.
//!
//! Each test is a home of its own: this test binary run again in a network
//! namespace with a bridge, and once more for each machine on it, in one of
//! its own that is wired to the bridge. Nothing leaves them, and they need
//! no IPv6 of the machine's.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{Ipv6Addr, SocketAddrV6, TcpListener, TcpStream};
use std::process::{Child, Command};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use jadpo_thread::border::announce::{LIFETIME, Ranges, SPACING};
use jadpo_thread::border::nd::{self, Message, Prefix, Range};
use jadpo_thread::border::{BorderRouter, Doing, Links, open};
use rustix::fd::OwnedFd;
use rustix::net::{
    AddressFamily, RecvFlags, SendFlags, SocketAddrAny, SocketType, ipproto, socket, sockopt,
};

use crate::border::{ROLE, again, in_a_network_of_its_own};

const RUN: &str = "routing::a_machine_with_a_network_of_its_own";

/// Which Thread network a border router has, by the byte its ID is made of.
pub(crate) const NETWORK: &str = "JADPO_TEST_NETWORK";

/// Longer than any step takes, a quarter of a minute, on a busy machine.
pub(crate) const PATIENCE: Duration = Duration::from_secs(60);

/// Where a border router's machine answers whoever reaches it.
const PORT: u16 = 7000;

#[test]
#[ignore = "run by the tests below, in a network of its own"]
fn a_machine_with_a_network_of_its_own() {
    match std::env::var(ROLE).as_deref() {
        Ok("settles") => settles(),
        Ok("gives way") => gives_way(),
        Ok("comes back") => comes_back(),
        Ok("moves") => moves(),
        Ok("host") => return host(),
        Ok("router") => return router(),
        _ => return,
    }
    say("done");
}

/// Straight to the file: the test harness holds what is printed.
pub(crate) fn say(said: &str) {
    let _ = writeln!(std::io::stderr(), "said {said}");
}

/// Two border routers settle on one range, and a host reaches both of their
/// Thread networks; what each announced goes with it.
#[test]
fn a_host_reaches_the_networks_of_two_border_routers_that_settle_on_one_range() {
    a_home("settles");
}

/// A home whose own router gives a range keeps that one alone, and what a
/// hostile machine sends changes nothing.
#[test]
fn a_border_router_gives_way_to_the_homes_own_router_and_to_nothing_hostile() {
    a_home("gives way");
}

/// The home's network away, and back.
#[test]
fn a_network_that_goes_and_comes_back_is_announced_on_again() {
    a_home("comes back");
}

/// Another address for Jadpo, as after its hardware one is changed.
#[test]
fn what_is_announced_follows_this_machines_address() {
    a_home("moves");
}

fn a_home(role: &str) {
    if let Some(said) = in_a_network_of_its_own(RUN, &[], role) {
        assert_eq!(said, "done");
    }
}

pub(crate) fn network(number: u8) -> Ranges {
    Ranges::of([number; 8])
}

/// Runs a command to its end.
pub(crate) fn run(command: &str) -> String {
    let mut words = command.split(' ');
    let output = Command::new(words.next().unwrap()).args(words).output();
    let output = output.unwrap_or_else(|error| panic!("{command}: {error}"));
    let text = |bytes| String::from_utf8(bytes).unwrap();
    assert!(
        output.status.success(),
        "{command}: {}",
        text(output.stderr)
    );
    text(output.stdout)
}

/// Waits for `found` to find something, and says what was last there if it
/// never does.
pub(crate) fn until<T>(
    what: &str,
    mut look: impl FnMut() -> String,
    found: impl Fn(&str) -> Option<T>,
) -> T {
    let start = Instant::now();
    loop {
        let there = look();
        if let Some(found) = found(&there) {
            return found;
        }
        assert!(start.elapsed() < PATIENCE, "never {what}: {there}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A machine on the home's network.
pub(crate) struct Machine {
    /// Its number, which its end of the wire is named by.
    number: u8,
    pub(crate) running: Child,
    said: Receiver<String>,
    heard: Vec<String>,
}

impl Machine {
    fn new(role: &str, number: u8) -> Machine {
        Machine::of(RUN, role, number)
    }

    /// One that plays `role` in the test `by`.
    pub(crate) fn of(by: &str, role: &str, number: u8) -> Machine {
        let mut command = again(by, &["unshare", "--net"], role);
        let mut running = command.env(NETWORK, number.to_string()).spawn().unwrap();
        let (tell, said) = channel();
        let lines = BufReader::new(running.stderr.take().unwrap()).lines();
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                let _ = tell.send(line);
            }
        });
        let mut machine = Machine {
            number,
            running,
            said,
            heard: Vec::new(),
        };
        machine.says("ready");
        let (wire, id) = (format!("wire{number}"), machine.running.id());
        run(&format!(
            "ip link add {wire} type veth peer name eth0 netns {id}"
        ));
        run(&format!("ip link set {wire} master home up"));
        machine
    }

    /// Waits until it says something that starts with `words`: the rest.
    pub(crate) fn says(&mut self, words: &str) -> String {
        let start = Instant::now();
        loop {
            let left = PATIENCE.saturating_sub(start.elapsed());
            let Ok(line) = self.said.recv_timeout(left) else {
                panic!("never said `{words}`: {:#?}", self.heard);
            };
            self.heard.push(line.clone());
            let said = line.strip_prefix("said ");
            if let Some(rest) = said.and_then(|said| said.strip_prefix(words)) {
                return rest.to_string();
            }
        }
    }

    pub(crate) fn told(&mut self, line: &str) {
        writeln!(self.running.stdin.as_ref().unwrap(), "{line}").unwrap();
    }

    /// What `ip` says there.
    pub(crate) fn ip(&self, arguments: &str) -> String {
        let id = self.running.id();
        run(&format!("nsenter --net=/proc/{id}/ns/net ip {arguments}"))
    }

    /// Its lines about `what` of what `ip` lists, once there are `count`.
    fn has(&self, listed: &str, what: Prefix, count: usize) -> Vec<String> {
        let start = what.to_string();
        let start = start.trim_end_matches("/64").trim_end_matches("::");
        until(
            &format!("{count} of {what} in {listed}"),
            || self.ip(listed),
            |all| {
                let about = all.lines().filter(|line| line.contains(start));
                let about: Vec<_> = about.map(str::to_string).collect();
                (about.len() == count).then_some(about)
            },
        )
    }

    /// Reaches `address`: from which of its own.
    fn reaches(&mut self, address: &str) -> Ipv6Addr {
        self.told(address);
        self.says("reached it from ").parse().unwrap()
    }

    /// Where it is on the home's network.
    pub(crate) fn address(&self) -> Ipv6Addr {
        let listed = self.ip("-6 -o address show dev eth0 scope link");
        let address = listed.split_once("inet6 ").unwrap().1;
        address.split_once('/').unwrap().0.parse().unwrap()
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = self.running.kill();
        let _ = self.running.wait();
    }
}

/// How many seconds a line of `ip`'s says something lasts, after `word`.
fn lasts(line: &str, word: &str) -> u32 {
    let rest = line.split_once(word).unwrap_or_else(|| panic!("{line}")).1;
    let seconds = rest.split("sec").next().unwrap().trim();
    seconds.parse().unwrap_or_else(|_| panic!("{line}"))
}

const ROUTES: &str = "-6 -o route show";
const ADDRESSES: &str = "-6 -o address show dev eth0 scope global";

/// The bridge the machines are wired to.
pub(crate) fn bridge() {
    // Nothing on it is asked whether it is another's, which takes a second.
    std::fs::write("/proc/sys/net/ipv6/conf/default/accept_dad", "0").unwrap();
    // Nor is this one a machine of its own that takes what it hears.
    std::fs::write("/proc/sys/net/ipv6/conf/default/accept_ra", "0").unwrap();
    run("ip link set lo up");
    run("ip link add home type bridge mcast_snooping 0");
    run("ip link set home up");
}

/// Waits for the wire to the home's network, and has it up.
pub(crate) fn wired() {
    say("ready");
    until(
        "wired",
        || std::fs::read_to_string("/proc/self/net/dev").unwrap(),
        |all| all.contains("eth0").then_some(()),
    );
    run("ip link set lo up");
    run("ip link set eth0 up");
}

/// A machine of the home's, which Linux has take routes this long only
/// where it is told to.
fn host() {
    let set = |name: &str, to: &str| {
        std::fs::write(format!("/proc/sys/net/ipv6/conf/default/{name}"), to).unwrap();
    };
    set("accept_dad", "0");
    set("accept_ra_rt_info_max_plen", "64");
    wired();
    for address in std::io::stdin().lines().map_while(Result::ok) {
        let to = SocketAddrV6::new(address.parse().unwrap(), PORT, 0, 0);
        let start = Instant::now();
        let mut reached = loop {
            match TcpStream::connect_timeout(&to.into(), Duration::from_secs(2)) {
                Ok(reached) => break reached,
                Err(error) => assert!(start.elapsed() < PATIENCE, "{to}: {error}"),
            }
        };
        let mut answer = String::new();
        reached.read_to_string(&mut answer).unwrap();
        assert_eq!(answer, "thread");
        say(&format!(
            "reached it from {}",
            reached.local_addr().unwrap().ip()
        ));
    }
}

/// A border router, whose radio is on the network it is told by number.
fn router() {
    let interface = open().unwrap();
    wired();
    let links = Links {
        named: None,
        eligible: |name| name == "eth0",
    };
    let router = BorderRouter::start(interface, links, |_| {}).unwrap();
    let listener = TcpListener::bind((Ipv6Addr::UNSPECIFIED, PORT)).unwrap();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().map_while(Result::ok) {
            let _ = stream.write_all(b"thread");
        }
    });
    let number = std::env::var(NETWORK).unwrap().parse().unwrap();
    let side = router.side();
    side.ours(network(number));
    let held = until(
        "had an address of its own",
        || std::fs::read_to_string("/proc/self/net/if_inet6").unwrap(),
        |all| {
            let own = all.lines().find(|line| line.ends_with("jadpo0"))?;
            let digits = own.split(' ').next()?;
            Some(Ipv6Addr::from_bits(u128::from_str_radix(digits, 16).ok()?))
        },
    );
    say(&format!("holds {held}"));
    std::thread::scope(|threads| {
        let (stop, stopped) = channel::<()>();
        let watched = &router;
        threads.spawn(move || {
            let mut known = Doing::Idle;
            while stopped.recv_timeout(Duration::from_millis(20)).is_err() {
                let now = watched.doing();
                if now != known {
                    say(&shown(&now));
                    known = now;
                }
            }
        });
        let _ = std::io::stdin().lines().next();
        let _ = stop.send(());
    });
    router.stop();
    drop(router);
    say("stopped");
    let _ = std::io::stdin().lines().next();
}

fn shown(doing: &Doing) -> String {
    match doing {
        Doing::Idle => "idle".to_string(),
        Doing::Anothers => "another's".to_string(),
        Doing::Looking { interface } => match interface {
            Some(interface) => format!("looking on {interface}"),
            None => "looking for a network".to_string(),
        },
        Doing::Announcing { route, range, .. } => match range {
            Some(range) => format!("announcing {route} and giving {range}"),
            None => format!("announcing {route} alone"),
        },
        Doing::Waiting(waiting) => format!("waiting: {waiting}"),
    }
}

/// The home's own router, or whoever says it is, on the bridge itself.
struct Neighbour(OwnedFd, u32);

impl Neighbour {
    fn new() -> Neighbour {
        let raw = socket(AddressFamily::INET6, SocketType::RAW, Some(ipproto::ICMPV6));
        let raw = raw.unwrap();
        sockopt::set_ipv6_multicast_hops(&raw, 255).unwrap();
        let patience = Some(Duration::from_millis(100));
        sockopt::set_socket_timeout(&raw, sockopt::Timeout::Recv, patience).unwrap();
        let index = std::fs::read_to_string("/proc/self/net/if_inet6").unwrap();
        let index = index.lines().find(|line| line.ends_with("home")).unwrap();
        let index = index.split(' ').nth(1).unwrap();
        Neighbour(raw, u32::from_str_radix(index, 16).unwrap())
    }

    fn says(&self, to: Ipv6Addr, message: &[u8]) {
        let to = SocketAddrV6::new(to, 0, 0, self.1);
        // A flood may fill what the bridge holds.
        let _ = rustix::net::sendto(&self.0, message, SendFlags::empty(), &to);
    }

    /// What it hears from `from` until `end`, and when.
    fn hears(&self, from: Ipv6Addr, end: Instant) -> Vec<(Instant, Vec<u8>)> {
        let mut heard = Vec::new();
        while Instant::now() < end {
            let mut room = [0; 2048];
            let flags = RecvFlags::empty();
            let Ok((length, _, by)) = rustix::net::recvfrom(&self.0, &mut room[..], flags) else {
                continue;
            };
            let by = by.and_then(|by: SocketAddrAny| SocketAddrV6::try_from(by).ok());
            if by.is_some_and(|by| *by.ip() == from) && room[0] == 134 {
                heard.push((Instant::now(), room[..length].to_vec()));
            }
        }
        heard
    }
}

fn settles() {
    bridge();
    let mut host = Machine::new("host", 0);
    let mut routers = [1, 2].map(|number| Machine::new("router", number));
    // Neither hears the other at first, so each gives a range.
    for router in &routers {
        run(&format!(
            "ip link set wire{} type bridge_slave isolated on",
            router.number
        ));
    }
    let own = [network(1), network(2)];
    assert!(own[0].range < own[1].range);
    let held: Vec<String> = routers.iter_mut().map(|one| one.says("holds ")).collect();
    for (router, own) in routers.iter_mut().zip(own) {
        router.says(&format!(
            "announcing {} and giving {}",
            own.route, own.range
        ));
        host.has(ADDRESSES, own.range, 1);
    }
    for router in &routers {
        run(&format!(
            "ip link set wire{} type bridge_slave isolated off",
            router.number
        ));
    }
    // A host that asks has both say what they are, and then one gives way:
    // the one whose range is the higher.
    Neighbour::new().says(nd::ROUTERS, &nd::solicitation());
    routers[1].says(&format!("announcing {} alone", own[1].route));
    until(
        "told to use one range",
        || host.ip(ADDRESSES),
        |all| {
            let used = all.lines().filter(|line| !line.contains("deprecated"));
            let used: Vec<_> = used.collect();
            let start = own[0].range.to_string();
            let start = start.trim_end_matches("::/64").to_string();
            (used.len() == 1 && used[0].contains(&start)).then_some(())
        },
    );
    // Each network is reached through its own border router, from the range
    // both have settled on, and nothing else is reached through either.
    for ((router, own_network), held) in routers.iter().zip(own).zip(&held) {
        let route = host.has(ROUTES, own_network.route, 1).remove(0);
        let by = format!("via {} dev eth0", router.address());
        assert!(route.contains(&by), "{route}, not {by}");
        assert!(route.contains("pref low"), "{route}");
        assert!((LIFETIME - 60..=LIFETIME).contains(&lasts(&route, "expires ")));
        assert_eq!(Prefix::of(host.reaches(held)), own[0].range);
    }
    assert_eq!(host.ip("-6 route show default"), "");

    // Stopped, one takes back all it said, and the other gives the home a
    // range in its place.
    routers[0].told("stop");
    routers[0].says("stopped");
    host.has(ROUTES, own[0].route, 0);
    let ended = host.has(ADDRESSES, own[0].range, 1).remove(0);
    assert!(ended.contains("deprecated"), "{ended}");
    assert!(lasts(&ended, "valid_lft ") <= LIFETIME, "{ended}");
    assert_eq!(routers[0].ip(ADDRESSES).lines().count(), 1, "the other's");
    let giving = format!("announcing {} and giving {}", own[1].route, own[1].range);
    routers[1].says(&giving);
    until(
        "given the other's range",
        || host.ip(ADDRESSES),
        |all| {
            let start = own[1].range.to_string();
            let start = start.trim_end_matches("::/64").to_string();
            let mut all = all.lines().filter(|line| line.contains(&start));
            all.any(|line| !line.contains("deprecated")).then_some(())
        },
    );
    assert_eq!(Prefix::of(host.reaches(&held[1])), own[1].range);

    // Killed, it takes back nothing, and all it said runs out.
    routers[1].running.kill().unwrap();
    routers[1].running.wait().unwrap();
    let route = host.has(ROUTES, own[1].route, 1).remove(0);
    assert!(lasts(&route, "expires ") <= LIFETIME, "{route}");
    let address = host.has(ADDRESSES, own[1].range, 1).remove(0);
    assert!(lasts(&address, "valid_lft ") <= LIFETIME, "{address}");
}

fn gives_way() {
    let (mut host, mut router, held) = a_home_with_one();
    let own = network(1);
    host.has(ADDRESSES, own.range, 1);

    // The home's own router comes up, a way to the internet with a range.
    let homes = Prefix::of("2001:db8:1::".parse().unwrap());
    let range = Range {
        prefix: homes,
        preferred: 3600,
        valid: 7200,
    };
    let mut message = nd::advertisement(false, false, &[range], &[]);
    message[5] &= !0x02;
    message[6..8].copy_from_slice(&1800_u16.to_be_bytes());
    let neighbour = Neighbour::new();
    neighbour.says(nd::HOSTS, &message);
    router.says(&format!("announcing {} alone", own.route));
    until(
        "told to use the home's own range",
        || host.ip(ADDRESSES),
        |all| {
            let used = |start: &str| {
                let mut all = all.lines().filter(|line| line.contains(start));
                all.any(|line| !line.contains("deprecated"))
            };
            (used("2001:db8:1:") && !used("fd01:101:")).then_some(())
        },
    );
    assert_eq!(Prefix::of(host.reaches(&held)), homes);
    let default = host.ip("-6 route show default");
    assert_eq!(default.lines().count(), 1, "{default}");

    // Anything a machine there can send, as fast as it can: broken ones of
    // each kind, questions, and routers that never were.
    let end = Instant::now() + Duration::from_secs(8);
    let flood = std::thread::spawn(move || {
        let sender = Neighbour::new();
        let mut random = [0; 512];
        let mut sent = 0_u32;
        while Instant::now() < end {
            getrandom::fill(&mut random).unwrap();
            let length = 8 + usize::from(random[0]);
            random[0] = if random[1] < 128 { 134 } else { 133 };
            random[1] = 0;
            // As a way to the internet no more, so the home's own stays.
            random[6..8].fill(0);
            sender.says(nd::HOSTS, &random[..length]);
            sender.says(nd::ROUTERS, &nd::solicitation());
            sent += 2;
        }
        sent
    });
    let heard = neighbour.hears(router.address(), end);
    let sent = flood.join().unwrap();
    assert!(sent > 1000, "{sent}");
    // It answers, but no faster than it may: hosts are spared what it is
    // sent. The first may be on its way as this starts to listen.
    assert!((1..=4).contains(&heard.len()), "{} of {sent}", heard.len());
    let slack = Duration::from_millis(500);
    for pair in heard.windows(2) {
        assert!(pair[1].0 - pair[0].0 > SPACING - slack);
    }
    for (_, message) in &heard {
        let read = nd::read(router.address(), 255, message);
        let Some(Message::Advertisement(said)) = read else {
            panic!("{message:?}");
        };
        assert_eq!(said.default_for, 0);
        let others = said.ranges.iter().any(|range| range.prefix != own.range);
        assert!(!others, "{said:?}");
    }
    host.has(ROUTES, own.route, 1);
    host.reaches(&held);
    router.told("stop");
    router.says("stopped");
    host.has(ROUTES, own.route, 0);
}

fn comes_back() {
    let (mut host, mut router, held) = a_home_with_one();
    host.reaches(&held);
    run("ip link set wire1 down");
    let said = router.says("waiting: ");
    assert!(
        said.starts_with("no network interface of this machine is up"),
        "{said}"
    );
    run("ip link set wire1 up");
    router.says("announcing ");
    host.reaches(&held);
}

/// What was announced by the address that is gone runs out, and is there by
/// the other.
fn moves() {
    let (host, mut router, _) = a_home_with_one();
    let before = router.address();
    router.ip("-6 address add fe80::99/64 dev eth0 nodad");
    router.ip(&format!("-6 address del {before}/64 dev eth0"));
    router.says("looking on eth0");
    router.says("announcing ");
    until(
        "a route by the other address",
        || host.ip(ROUTES),
        |all| all.contains("fe80::99").then_some(()),
    );
    let left = host.has(ADDRESSES, network(1).range, 1).remove(0);
    assert!(lasts(&left, "valid_lft ") <= LIFETIME, "{left}");
}

/// A home with a machine and a border router, which announces: with where
/// that one is on its Thread network.
fn a_home_with_one() -> (Machine, Machine, String) {
    bridge();
    let host = Machine::new("host", 0);
    let mut router = Machine::new("router", 1);
    let own = network(1);
    let held = router.says("holds ");
    router.says(&format!(
        "announcing {} and giving {}",
        own.route, own.range
    ));
    (host, router, held)
}
