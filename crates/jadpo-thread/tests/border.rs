//! A border router's own network interface (area 11, "Jadpo as a border
//! router"; chunk MT16), and each thing a server may lack for one.
//!
//! An interface is made in a network of the test's own: this test binary
//! run again by `unshare` as root of a namespace, where it has every
//! permission over that network and none over the machine's. It needs no
//! IPv6 of the machine's either.

use std::io::{BufRead as _, BufReader, Read as _};
use std::process::{Command, Stdio};

use jadpo_thread::border::{BorderRouter, Links, Missing, keep_permissions, open};

pub(crate) const ROLE: &str = "JADPO_TEST_ROLE";

const RUN: &str = "border::a_process_with_a_network_of_its_own";

#[test]
#[ignore = "run by the tests below, in a network of its own"]
fn a_process_with_a_network_of_its_own() {
    let said = match std::env::var(ROLE).as_deref() {
        Ok("lacks") => lacks(),
        Ok("holds") => return holds(),
        Ok("looks") => looks(),
        Ok("passes on") => passes_on(),
        _ => return,
    };
    eprintln!("said {said}");
}

/// Everything lacking, by its word.
fn lacks() -> String {
    let missing = open().unwrap_err();
    let word = |one: &Missing| match one {
        Missing::Capability(name) => (*name).to_string(),
        other => other.word().to_string(),
    };
    missing.iter().map(word).collect::<Vec<_>>().join(" ")
}

/// Holds an interface until it is killed, with a program of its own beside
/// it, as a server has its services.
fn holds() {
    let _interface = open().unwrap();
    let mut service = Command::new("sleep").arg("30").spawn().unwrap();
    eprintln!("said up {}", service.id());
    let _ = std::io::stdin().read(&mut [0]);
    let _ = service.kill();
    let _ = service.wait();
}

/// The network interfaces there are, by name.
fn interfaces() -> Vec<String> {
    let listed = std::fs::read_to_string("/proc/self/net/dev").unwrap();
    let name = |line: &str| Some(line.split_once(':')?.0.trim().to_string());
    listed.lines().skip(2).filter_map(name).collect()
}

/// The lines about the interface `name` in one of the kernel's lists.
fn lines(list: &str, name: &str) -> Vec<String> {
    let listed = std::fs::read_to_string(format!("/proc/self/net/{list}")).unwrap();
    let about = listed.lines().filter(|line| line.ends_with(name));
    about.map(str::to_string).collect()
}

fn looks() -> String {
    let jadpos = || {
        let all = interfaces().into_iter();
        all.filter(|name| name.starts_with("jadpo"))
            .collect::<Vec<_>>()
    };
    assert_eq!(jadpos(), Vec::<String>::new());
    let interface = open().unwrap();
    assert_eq!(interface.name(), "jadpo0");
    assert_ne!(interface.index(), 0);
    let setting = |name: &str| {
        let path = format!("/proc/sys/net/ipv6/conf/jadpo0/{name}");
        std::fs::read_to_string(path).unwrap().trim().to_string()
    };
    assert_eq!(setting("mtu"), "1280");
    // Closed: no address of any kind, so nothing is sent by it, and no
    // route but the one to multicast groups the kernel gives an interface
    // that is up.
    assert_eq!(setting("addr_gen_mode"), "1");
    assert_eq!(lines("if_inet6", "jadpo0"), Vec::<String>::new());
    let routes = lines("ipv6_route", "jadpo0");
    assert!(!routes.is_empty(), "it isn't up");
    for route in routes {
        assert!(route.starts_with("ff00"), "{route}");
    }
    // A second server on the machine has one of its own.
    let second = open().unwrap();
    assert_eq!(second.name(), "jadpo1");
    drop(second);
    assert_eq!(jadpos(), ["jadpo0"]);
    drop(interface);
    assert_eq!(jadpos(), Vec::<String>::new());

    // Killed, with a program it started still running.
    let mut server = again(RUN, &[], "holds").spawn().unwrap();
    let up = said(&mut server.stderr.take().unwrap());
    assert_eq!(jadpos(), ["jadpo0"]);
    server.kill().unwrap();
    server.wait().unwrap();
    let service = up.trim_start_matches("up ").to_string();
    assert!(std::fs::exists(format!("/proc/{service}")).unwrap());
    assert_eq!(jadpos(), Vec::<String>::new());
    let _ = Command::new("kill").arg(service).status();
    "nothing left".to_string()
}

/// This test binary as `role` of its test `run`, run by `by`.
pub(crate) fn again(run: &str, by: &[&str], role: &str) -> Command {
    let exe = std::env::current_exe().unwrap();
    let mut command = match by {
        [] => Command::new(&exe),
        [program, arguments @ ..] => {
            let mut command = Command::new(program);
            command.args(arguments).arg(&exe);
            command
        }
    };
    command
        .args(["--exact", run])
        .args(["--ignored", "--nocapture"])
        .env(ROLE, role)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    command
}

/// The first thing such a process says.
fn said(from: &mut impl std::io::Read) -> String {
    let mut heard = String::new();
    for line in BufReader::new(from).lines() {
        let line = line.unwrap();
        if let Some(said) = line.strip_prefix("said ") {
            return said.to_string();
        }
        heard.push_str(&line);
        heard.push('\n');
    }
    panic!("it said nothing:\n{heard}");
}

/// What this test binary says as `role` of its test `run` in a network of
/// its own, run there by `by`, or nothing where a namespace can't be made.
pub(crate) fn in_a_network_of_its_own(run: &str, by: &[&str], role: &str) -> Option<String> {
    const ROOT: [&str; 5] = ["unshare", "--user", "--map-root-user", "--net", "--mount"];
    in_a_namespace(&ROOT, run, by, role)
}

/// The same in the namespace `own` makes.
fn in_a_namespace(own: &[&str], run: &str, by: &[&str], role: &str) -> Option<String> {
    let made = Command::new(own[0]).args(&own[1..]).arg("true").output();
    let may = made.is_ok_and(|made| made.status.success());
    if !may || !std::path::Path::new("/dev/net/tun").exists() {
        // CI sets it where namespaces are allowed, for the verifier's.
        assert!(
            std::env::var_os("JADPO_REQUIRE_SANDBOX").is_none(),
            "no user namespaces or no TUN device on a machine that must have them"
        );
        println!("skipped: a network of the test's own needs user namespaces and a TUN device");
        return None;
    }
    let mut running = again(run, &[own, by].concat(), role).spawn().unwrap();
    let said = said(&mut running.stderr.take().unwrap());
    drop(running.stdin.take());
    running.wait().unwrap();
    Some(said)
}

#[test]
fn an_interface_is_up_and_closed_and_goes_with_its_process() {
    if let Some(said) = in_a_network_of_its_own(RUN, &[], "looks") {
        assert_eq!(said, "nothing left");
    }
}

/// The permissions a program started now has, by the kernel's words for
/// the sets that hold them.
fn given() -> Vec<(String, u64)> {
    let status = Command::new("cat").arg("/proc/self/status").output();
    sets(&String::from_utf8(status.unwrap().stdout).unwrap())
}

/// Those that `status` has, as the kernel tells it of a thread.
fn sets(status: &str) -> Vec<(String, u64)> {
    let set = |line: &str| {
        let (name, set) = line.split_once(':')?;
        let held = ["CapInh", "CapPrm", "CapEff", "CapAmb"].contains(&name);
        held.then(|| {
            (
                name.to_string(),
                u64::from_str_radix(set.trim(), 16).unwrap(),
            )
        })
    };
    status.lines().filter_map(set).collect()
}

/// CAP_NET_ADMIN and CAP_NET_RAW.
const NETWORK: u64 = 1 << 12 | 1 << 13;

/// This process's threads that have either, by name, in any set.
fn permitted() -> Vec<String> {
    let threads = std::fs::read_dir("/proc/self/task").unwrap();
    let of = |thread: std::io::Result<std::fs::DirEntry>| {
        // One may end while it is looked at.
        let status = std::fs::read_to_string(thread.ok()?.path().join("status")).ok()?;
        let has = sets(&status).iter().any(|(_, set)| set & NETWORK != 0);
        let name = status.lines().next()?.strip_prefix("Name:")?.trim();
        has.then(|| name.to_string())
    };
    let mut all: Vec<String> = threads.filter_map(of).collect();
    all.sort();
    all
}

fn passes_on() -> String {
    let before = given();
    assert_eq!(before.len(), 4, "{before:?}");
    assert!(
        before.iter().all(|(_, set)| set & NETWORK == NETWORK),
        "{before:?}"
    );
    // The test's own first thread, which waits for this one, is no server's.
    let already = permitted();
    let kept = keep_permissions().unwrap();
    // Nor from a thread that was there before the interface, which can't
    // take them back.
    let (opened, wait) = std::sync::mpsc::channel();
    let earlier = std::thread::spawn(move || {
        wait.recv().unwrap();
        assert_eq!(
            open().unwrap_err()[..2],
            [
                Missing::Capability("CAP_NET_ADMIN"),
                Missing::Capability("CAP_NET_RAW")
            ]
        );
        given()
    });
    let router = kept.run(|| {
        let links = Links {
            named: None,
            eligible: |_| false,
        };
        BorderRouter::start(open().unwrap(), links, |_| {}).unwrap()
    });
    let router = router.unwrap();
    drop(kept);
    opened.send(()).unwrap();
    for after in [given(), earlier.join().unwrap()] {
        assert!(after.iter().all(|(_, set)| set & NETWORK == 0), "{after:?}");
    }
    // One thread has them, for as long as it is a border router.
    let one = |name: &str| {
        let mut all = already.clone();
        // This thread was among them, and gave them up.
        let own = std::thread::current();
        let own = own.name().unwrap().get(..15).unwrap().to_string();
        all.remove(all.iter().position(|one| *one == own).unwrap());
        all.push(name.to_string());
        all.sort();
        all
    };
    crate::routing::until(
        "the border router's alone",
        || format!("{:?}", permitted()),
        |now| (now == format!("{:?}", one("jadpo-border"))).then_some(()),
    );
    router.stop();
    "nothing passed on".to_string()
}

/// A server that isn't root has its permissions as systemd gives them, by
/// `AmbientCapabilities=`, and every program it started would have them too
/// but for its giving that up as it starts.
#[test]
fn the_programs_a_server_starts_have_none_of_its_permissions() {
    const USER: [&str; 7] = [
        "unshare",
        "--user",
        "--map-user=1000",
        "--map-group=1000",
        "--keep-caps",
        "--net",
        "--mount",
    ];
    if let Some(said) = in_a_namespace(&USER, RUN, &[], "passes on") {
        assert_eq!(said, "nothing passed on");
    }
}

/// Each thing lacking is named, and all of them at once.
#[test]
fn what_a_server_lacks_is_named() {
    let without = |capabilities| ["setpriv", "--bounding-set", capabilities];
    let hidden = "mount -t tmpfs none /dev/net && exec \"$0\" \"$@\"";
    let off = "echo 1 > /proc/sys/net/ipv6/conf/default/disable_ipv6 && exec \"$0\" \"$@\"";
    for (by, lacking) in [
        (&without("-net_admin")[..], "CAP_NET_ADMIN"),
        (&without("-net_raw"), "CAP_NET_RAW"),
        (&["sh", "-c", hidden], "tun_missing"),
        (&["sh", "-c", off], "ipv6_off"),
        (&without("-net_admin,-net_raw"), "CAP_NET_ADMIN CAP_NET_RAW"),
        (
            &["sh", "-c", hidden, "setpriv", "--bounding-set", "-net_raw"],
            "CAP_NET_RAW tun_missing",
        ),
    ] {
        if let Some(said) = in_a_network_of_its_own(RUN, by, "lacks") {
            assert_eq!(said, lacking, "{by:?}");
        }
    }
}
