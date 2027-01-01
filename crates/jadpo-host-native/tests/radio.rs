//! Matter through a Thread radio of Jadpo's own (area 11, "Through a radio
//! of Jadpo's own"; chunk MT13): a device out of its box is paired onto
//! Jadpo's network, registers there, and answers and reports through the
//! radio, which is OpenThread's simulated one. One that is found on this
//! machine's network too is reached there while the radio is gone (chunk
//! MT14; jadpo-matter's `ways.rs` has which way each message goes).
//!
//! The device is jadpo-matter's virtual device, whose Matter is rs-matter's,
//! with a radio and an OpenThread of its own in a process beside it
//! (jadpo-thread's example `thread_device`), since OpenThread's state is one
//! a process. Unless it is to be found both ways, it says nothing on this
//! machine's network, so only its registration finds it. Its Bluetooth is the test rig's; jadpo-cli's
//! `matter_bluetooth.rs` runs the same over BlueZ.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use futures_lite::future::{block_on, or};
use jadpo_matter::{
    Answered, Asking, Bluetooth, Code, Config, Controller, Discriminator, Happening, Network,
    OnRadio, PairRequest, Removal, Step, ThreadDataset, Tlv, TrustStore, Watch, new_fabric,
};
use jadpo_thread::{Happened, Mesh, Radio};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::simulated::Air;

const ON_OFF: u32 = 0x0006;

/// Where the examples are, once they are built.
const EXAMPLES: &str = "JADPO_TEST_EXAMPLES";

/// Longer than any step takes on a machine busy with other tests.
const PATIENCE: Duration = Duration::from_secs(120);

fn bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

/// A virtual plug.
struct Device {
    running: Child,
    input: ChildStdin,
    ready: Value,
}

impl Device {
    /// A plug on this machine's network, or out of its box with the radio
    /// `thread` names, and then on both where it is found `both_ways`.
    fn new(thread: Option<&Path>, both_ways: bool) -> Device {
        let mut random = [0; 4];
        getrandom::fill(&mut random).unwrap();
        let discriminator = u16::from_le_bytes([random[0], random[1] % 16]);
        // Matter allows no passcode of one digit repeated, nor two others.
        let passcode = 30_000_000 + u32::from_le_bytes([random[2], random[3], 0, 0]);
        let mut command = Command::new(example("jadpo-matter", "virtual_device", &[]));
        command
            .args(["--device", "plug", "--port", "0", "--max-interval", "4"])
            .args(["--discriminator", &discriminator.to_string()])
            .args(["--passcode", &passcode.to_string()]);
        if let Some(radio) = thread {
            let features = ["--features", "testing"];
            command
                .args(["--bluetooth", "rig", "--needs", "thread", "--thread"])
                .arg(example("jadpo-thread", "thread_device", &features))
                .arg(radio);
        }
        if both_ways {
            command.arg("--both-ways");
        }
        let mut running = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(running.stdout.take().unwrap()).lines();
        let ready = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        // What else it says is read, so that it can say it.
        std::thread::spawn(move || lines.map_while(Result::ok).for_each(drop));
        Device {
            input: running.stdin.take().unwrap(),
            running,
            ready,
        }
    }

    fn code(&self) -> Code {
        let number = |of: &str| self.ready[of].as_u64().unwrap();
        let discriminator = u16::try_from(number("discriminator")).unwrap();
        let passcode = u32::try_from(number("passcode")).unwrap();
        Code::new(passcode, Discriminator::Long(discriminator))
    }

    /// Presses its own switch.
    fn press(&mut self, to: &str) {
        writeln!(self.input, "{to}").unwrap();
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        let _ = self.running.kill();
        let _ = self.running.wait();
    }
}

/// `package`'s example `name`, built if it isn't.
fn example(package: &str, name: &str, features: &[&str]) -> PathBuf {
    // Built before, for a test in a network of its own.
    if let Some(folder) = std::env::var_os(EXAMPLES) {
        return Path::new(&folder).join(name);
    }
    let done = Command::new(env!("CARGO"))
        .args(["build", "--locked", "-p", package, "--example", name])
        .args(features)
        .status()
        .unwrap();
    assert!(done.success(), "{name} builds");
    let exe = std::env::current_exe().unwrap();
    exe.ancestors().nth(2).unwrap().join("examples").join(name)
}

fn next(controller: &Controller, within: Duration) -> Option<Happening> {
    let happenings = controller.happenings();
    block_on(or(happenings.recv(), async {
        async_io::Timer::after(within).await;
        None
    }))
}

/// Pairs `device` as `node_id`: the network it is on.
fn pairs(controller: &Controller, device: &Device, node_id: u64) -> Network {
    let mut pairing = [0; 16];
    getrandom::fill(&mut pairing).unwrap();
    assert!(controller.pair(PairRequest {
        pairing,
        node_id,
        code: device.code(),
    }));
    loop {
        match next(controller, PATIENCE).expect("the pairing ends") {
            Happening::Step { step, pairing, .. } => {
                if step == Step::Completing {
                    controller.handle().keeps(pairing, true);
                }
            }
            Happening::Paired { report, .. } => return report.network,
            other => panic!("expected the device to pair, got {other:?}"),
        }
    }
}

fn switch(controller: &Controller, node_id: i64, on: bool) -> Answered {
    let asking = Asking::Invoke {
        endpoint: 1,
        cluster: ON_OFF,
        command: u32::from(on),
        fields: Vec::new(),
    };
    block_on(controller.ask(node_id, asking, 10_000))
}

/// Whether `controller` hears from `node_id`, within [`PATIENCE`], that its
/// switch is `on`.
fn hears(controller: &Controller, node_id: u64, on: bool) {
    let until = Instant::now() + PATIENCE;
    while let Some(happened) = next(controller, until.saturating_duration_since(Instant::now())) {
        if let Happening::Reported {
            node_id: from,
            clusters,
            ..
        } = happened
            && from == node_id
            && clusters
                .iter()
                .any(|one| one.cluster == ON_OFF && one.attributes.contains(&(0, Tlv::Bool(on))))
        {
            return;
        }
    }
    panic!("node {node_id:#x} never reported its switch {on}");
}

/// The chunk's own, and what a radio lost and found leaves as it was. One
/// test, since a process has one OpenThread.
#[test]
fn a_thread_device_pairs_onto_jadpos_network_and_answers_and_reports_through_its_radio() {
    const BULB: u64 = 0x51;
    const PLUG: u64 = 0x52;
    const LAMP: u64 = 0x53;
    let air = Air::new(5);
    let (mut own, others, lamps) = (air.radio(1), air.radio(2), air.radio(3));
    let made = jadpo_std::matter::dataset::generate(&|bytes| getrandom::fill(bytes).is_ok());
    let made = made.unwrap();
    let mesh = Mesh::default();
    let (say, said) = channel();
    let config = jadpo_thread::Config {
        device: own.path().to_path_buf(),
        dataset: Zeroizing::new(bytes(&made)),
        mesh: mesh.clone(),
        border: None,
    };
    let radio = Radio::start(config, move |happened| {
        let _ = say.send(happened);
    });
    let radio = radio.unwrap();
    let until = |wanted: fn(&Happened) -> bool| {
        while !wanted(&said.recv_timeout(PATIENCE).unwrap()) {}
    };

    let mut bulb = Device::new(Some(others.path()), false);
    let plug = Device::new(None, false);
    let mut lamp = Device::new(Some(lamps.path()), true);
    let at = |device: &Device| device.ready["bluetooth"].as_str().unwrap().parse().unwrap();
    let (fabric, _) = new_fabric(0xFFF1, jadpo_matter::controller::now_unix()).unwrap();
    let mut controller = Controller::start(Config {
        fabric,
        label: "Jadpo tests".to_string(),
        interface: None,
        test_devices: true,
        wifi: None,
        thread: Some(ThreadDataset::read(&made).unwrap()),
        bluetooth: Bluetooth::Rig(vec![at(&bulb), at(&lamp)]),
        mesh: Some(jadpo_host_native::over_radio(&mesh)),
        trust: TrustStore::built_in().unwrap(),
    })
    .unwrap();
    until(|happened| matches!(happened, Happened::Joined { .. }));

    // Paired over Bluetooth, given the network, and found on it by what it
    // registered, at an address of that network's.
    assert_eq!(pairs(&controller, &bulb, BULB), Network::Thread);
    let registered = mesh.registered();
    // This device leaves what it registered to be paired by there too.
    let one = registered
        .iter()
        .find(|one| one.instance.ends_with("-0000000000000051"))
        .unwrap_or_else(|| panic!("{registered:?}"));
    assert!(one.addresses.iter().all(|address| mesh.carries(address)));
    assert_eq!(switch(&controller, 0x51, true), Answered::Done);
    assert_eq!(block_on(controller.route(BULB)), Some(true));
    // One on this machine's network is reached there beside it.
    pairs(&controller, &plug, PLUG);
    assert_eq!(switch(&controller, 0x52, true), Answered::Done);
    // What `jadpo thread` counts by.
    let placed = |controller: &Controller| controller.handle().on_radio(PATIENCE);
    assert_eq!(placed(&controller), Some(OnRadio::from([(BULB, true)])));

    let watch = |node_id: u64| Watch {
        node_id,
        clusters: vec![ON_OFF],
        positions: Vec::new(),
        min_interval_ms: 0,
        max_interval_ms: 4_000,
    };
    assert!(controller.watch(watch(BULB)));
    hears(&controller, BULB, true);
    bulb.press("off");
    hears(&controller, BULB, false);

    // One on both networks registers on Jadpo's as the first did.
    assert_eq!(pairs(&controller, &lamp, LAMP), Network::Thread);
    let joining = Instant::now();
    let registered = |mesh: &Mesh| {
        let mut all = mesh.registered().into_iter();
        all.any(|one| one.instance.ends_with("-0000000000000053"))
    };
    while !registered(&mesh) {
        assert!(joining.elapsed() < PATIENCE, "it never registered");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(controller.watch(watch(LAMP)));
    assert_eq!(switch(&controller, 0x53, true), Answered::Done);
    hears(&controller, LAMP, true);

    // The radio lost, its device answers no more, and the others still do,
    // the one found both ways over IP alone.
    own.stop();
    until(|happened| matches!(happened, Happened::Lost(_)));
    assert!(mesh.registered().is_empty());
    assert_eq!(switch(&controller, 0x52, false), Answered::Done);
    assert_eq!(switch(&controller, 0x53, false), Answered::Done);
    hears(&controller, LAMP, false);
    lamp.press("on");
    hears(&controller, LAMP, true);
    assert_ne!(switch(&controller, 0x51, true), Answered::Done);
    assert_eq!(switch(&controller, 0x52, true), Answered::Done);

    // Found again, the device is where it was, though it said nothing anew.
    own.start();
    until(|happened| matches!(happened, Happened::Joined { .. }));
    let began = Instant::now();
    while switch(&controller, 0x51, true) != Answered::Done {
        assert!(began.elapsed() < PATIENCE, "it never answered again");
    }
    hears(&controller, BULB, true);
    assert_eq!(switch(&controller, 0x52, false), Answered::Done);
    assert_eq!(switch(&controller, 0x53, false), Answered::Done);
    let placed = placed(&controller).unwrap();
    assert_eq!(placed.get(&BULB), Some(&true));
    // Whichever way it is reached by now.
    assert!(placed.contains_key(&LAMP) && !placed.contains_key(&PLUG));

    assert_eq!(block_on(controller.remove(BULB)), Removal::Removed);
    controller.stop();
    drop(radio);
}

/// Another machine's app has a Thread device of Jadpo's through Jadpo, its
/// border router (area 11, "Jadpo as a border router"; chunk MT19): found on
/// the home's network by what it registered, paired by the code Jadpo gives
/// to share it, and commanded, all over IP. jadpo-thread's `forwarding.rs`
/// has what else passes, and what doesn't.
#[cfg(target_os = "linux")]
mod shared {
    use jadpo_matter::{ShareRequest, Shared};
    use jadpo_std::matter::setup_code;
    use jadpo_thread::border::{BorderRouter, Links, keep_permissions, open};

    use super::*;

    const RUN: &str = "radio::shared::a_machine_with_a_network_of_its_own";
    const ROLE: &str = "JADPO_TEST_ROLE";
    const LAMP: u64 = 0x61;
    /// How long a machine may take to end.
    const ENDS: Duration = Duration::from_secs(10);

    #[test]
    #[ignore = "run by the test below, in a network of its own"]
    fn a_machine_with_a_network_of_its_own() {
        match std::env::var(ROLE).as_deref() {
            Ok("home") => home(),
            Ok("server") => server(),
            Ok("phone") => phone(),
            _ => {}
        }
    }

    #[test]
    fn another_machines_app_pairs_and_commands_a_thread_device_through_jadpo() {
        const OWN: [&str; 5] = ["unshare", "--user", "--map-root-user", "--net", "--mount"];
        let may = Command::new(OWN[0]).args(&OWN[1..]).arg("true").output();
        let may = may.is_ok_and(|made| made.status.success());
        if !may || !Path::new("/dev/net/tun").exists() {
            assert!(
                std::env::var_os("JADPO_REQUIRE_SANDBOX").is_none(),
                "no user namespaces or no TUN device on a machine that must have them"
            );
            println!("skipped: a network of the test's own needs user namespaces and a TUN device");
            return;
        }
        // Built here, where there is a network to build with.
        let built = example("jadpo-thread", "thread_device", &["--features", "testing"]);
        example("jadpo-matter", "virtual_device", &[]);
        drop(Air::new(6).radio(1));
        let mut home = Machine::new(&OWN, "home", built.parent().unwrap());
        assert_eq!(home.says("done"), "");
        assert!(home.running.wait().unwrap().success());
    }

    /// This test binary again as `role`, run by `by`, and what it says.
    struct Machine {
        running: Child,
        said: std::sync::mpsc::Receiver<String>,
    }

    impl Machine {
        fn new(by: &[&str], role: &str, examples: &Path) -> Machine {
            let mut running = Command::new(by[0])
                .args(&by[1..])
                .arg(std::env::current_exe().unwrap())
                .args(["--exact", RUN, "--ignored", "--nocapture"])
                .env(ROLE, role)
                .env(EXAMPLES, examples)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let (tell, said) = channel();
            let lines = BufReader::new(running.stderr.take().unwrap()).lines();
            std::thread::spawn(move || {
                for line in lines.map_while(Result::ok) {
                    let _ = tell.send(line);
                }
            });
            Machine { running, said }
        }

        /// One of the home's, wired to its bridge.
        fn wired(role: &str, number: u8) -> Machine {
            let examples = std::env::var_os(EXAMPLES).unwrap();
            let mut machine = Machine::new(&["unshare", "--net"], role, Path::new(&examples));
            machine.says("ready");
            let (wire, id) = (format!("wire{number}"), machine.running.id());
            ip(&format!(
                "link add {wire} type veth peer name eth0 netns {id}"
            ));
            ip(&format!("link set {wire} master home up"));
            machine
        }

        /// Waits until it says something that starts with `words`: the rest.
        fn says(&mut self, words: &str) -> String {
            let (start, mut heard) = (Instant::now(), Vec::new());
            loop {
                let left = PATIENCE.saturating_sub(start.elapsed());
                let Ok(line) = self.said.recv_timeout(left) else {
                    panic!("never said `{words}`: {heard:#?}");
                };
                let said = line.strip_prefix("said ");
                if let Some(rest) = said.and_then(|said| said.strip_prefix(words)) {
                    return rest.to_string();
                }
                heard.push(line);
            }
        }
    }

    impl Drop for Machine {
        /// One that nobody speaks to any more ends by itself, and what it
        /// started with it, which would run on if it were only killed.
        fn drop(&mut self) {
            drop(self.running.stdin.take());
            let start = Instant::now();
            while matches!(self.running.try_wait(), Ok(None)) && start.elapsed() < ENDS {
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = self.running.kill();
            let _ = self.running.wait();
        }
    }

    fn say(said: &str) {
        // Straight to the file: the test harness holds what is printed.
        let _ = writeln!(std::io::stderr(), "said {said}");
    }

    fn ip(arguments: &str) {
        let done = Command::new("ip").args(arguments.split(' ')).output();
        let done = done.unwrap();
        assert!(done.status.success(), "ip {arguments}: {done:?}");
    }

    /// Is one of the home's machines: one Linux has take a route as short
    /// as a Thread network's, as a phone does by itself.
    fn joins_the_home(number: u8) {
        let set = |name: &str, to: &str| {
            std::fs::write(format!("/proc/sys/net/ipv6/conf/default/{name}"), to).unwrap();
        };
        set("accept_dad", "0");
        set("accept_ra_rt_info_max_plen", "64");
        say("ready");
        let start = Instant::now();
        let has = || std::fs::read_to_string("/proc/self/net/dev").unwrap();
        while !has().contains("eth0") {
            assert!(start.elapsed() < PATIENCE, "never wired");
            std::thread::sleep(Duration::from_millis(20));
        }
        ip("link set lo up");
        ip("link set eth0 up");
        ip(&format!("address add 192.0.2.{number}/24 dev eth0"));
    }

    /// The home: Jadpo's server and somebody's phone, on one network.
    fn home() {
        std::fs::write("/proc/sys/net/ipv6/conf/default/accept_dad", "0").unwrap();
        ip("link set lo up");
        ip("link add home type bridge mcast_snooping 0");
        ip("link set home up");
        let mut server = Machine::wired("server", 1);
        let lamp = PathBuf::from(format!("/proc/{}", server.says("runs a lamp ")));
        let code = server.says("shared by ");
        let mut phone = Machine::wired("phone", 2);
        writeln!(phone.running.stdin.as_ref().unwrap(), "{code}").unwrap();
        phone.says("paired");
        phone.says("switched");
        // It is the one device, which says so to Jadpo as well.
        server.says("heard that it is on");
        let passed = server.says("passed ");
        assert!(!passed.split(' ').any(|count| count == "0"), "{passed}");
        assert!(lamp.exists());
        drop(server);
        assert!(!lamp.exists(), "the lamp runs on");
        say("done");
    }

    fn controller(bluetooth: Bluetooth, thread: Option<&str>, mesh: Option<&Mesh>) -> Controller {
        let (fabric, _) = new_fabric(0xFFF1, jadpo_matter::controller::now_unix()).unwrap();
        Controller::start(Config {
            fabric,
            label: "Jadpo tests".to_string(),
            interface: None,
            test_devices: true,
            wifi: None,
            thread: thread.map(|made| ThreadDataset::read(made).unwrap()),
            bluetooth,
            mesh: mesh.map(jadpo_host_native::over_radio),
            trust: TrustStore::built_in().unwrap(),
        })
        .unwrap()
    }

    /// The threads of this process with either of a border router's
    /// permissions, but its first, which is the test harness's.
    fn permitted() -> Vec<String> {
        // CAP_NET_ADMIN and CAP_NET_RAW.
        const NETWORK: u64 = 1 << 12 | 1 << 13;
        const SETS: [&str; 4] = ["CapInh:", "CapPrm:", "CapEff:", "CapAmb:"];
        let own = std::process::id().to_string();
        let has = |line: &str| {
            let set = SETS.iter().find_map(|name| line.strip_prefix(name));
            set.is_some_and(|set| u64::from_str_radix(set.trim(), 16).unwrap() & NETWORK != 0)
        };
        let threads = std::fs::read_dir("/proc/self/task").unwrap().flatten();
        let threads = threads.filter(|thread| thread.file_name().to_str() != Some(&own));
        // One may end while it is looked at.
        let status =
            threads.filter_map(|one| std::fs::read_to_string(one.path().join("status")).ok());
        let mut all: Vec<String> = status
            .filter(|status| status.lines().any(has))
            .filter_map(|status| {
                Some(
                    status
                        .lines()
                        .next()?
                        .strip_prefix("Name:")?
                        .trim()
                        .to_string(),
                )
            })
            .collect();
        all.sort();
        all
    }

    /// Jadpo, as a deployable has it: a radio, a border router, and a
    /// controller that pairs a lamp onto its network and shares it.
    fn server() {
        joins_the_home(1);
        let kept = keep_permissions().unwrap();
        let router = kept.run(|| {
            let links = Links {
                named: Some("eth0".to_string()),
                eligible: |_| false,
            };
            BorderRouter::start(open().unwrap(), links, |_| {}).unwrap()
        });
        let router = router.unwrap();
        drop(kept);
        let air = Air::new(0);
        let (own, others) = (air.radio(1), air.radio(2));
        let made = jadpo_std::matter::dataset::generate(&|bytes| getrandom::fill(bytes).is_ok());
        let made = made.unwrap();
        let mesh = Mesh::default();
        let config = jadpo_thread::Config {
            device: own.path().to_path_buf(),
            dataset: Zeroizing::new(bytes(&made)),
            mesh: mesh.clone(),
            border: Some(router.side()),
        };
        let _radio = Radio::start(config, |_| {}).unwrap();
        let lamp = Device::new(Some(others.path()), false);
        say(&format!("runs a lamp {}", lamp.running.id()));
        let at = lamp.ready["bluetooth"].as_str().unwrap().parse().unwrap();
        let ours = controller(Bluetooth::Rig(vec![at]), Some(&made), Some(&mesh));
        assert_eq!(pairs(&ours, &lamp, LAMP), Network::Thread);
        let start = Instant::now();
        while !router.passage().is_passing {
            assert!(start.elapsed() < PATIENCE, "{:?}", router.passage());
            std::thread::sleep(Duration::from_millis(50));
        }
        let shared = block_on(ours.handle().share(ShareRequest {
            node_id: LAMP,
            vendor_id: 0xFFF1,
            product_id: 0x8001,
            window_secs: 180,
        }));
        let Shared::Opened(code) = shared else {
            panic!("{shared:?}");
        };
        // A test's device, whose code opens nothing else.
        say(&format!("shared by {}", *code.qr));
        assert!(ours.watch(Watch {
            node_id: LAMP,
            clusters: vec![ON_OFF],
            positions: Vec::new(),
            min_interval_ms: 0,
            max_interval_ms: 4_000,
        }));
        hears(&ours, LAMP, true);
        say("heard that it is on");
        // Neither the radio's thread, whose C++ reads what comes over the
        // air, nor the controller's or async-io's has its permissions.
        let threads = std::fs::read_dir("/proc/self/task").unwrap().count();
        assert!(threads > 4, "{threads}");
        assert_eq!(permitted(), ["jadpo-border"]);
        let passed = router.passage().passed;
        say(&format!("passed {} {}", passed.inward, passed.outward));
        // Until the home is done with it.
        let _ = std::io::stdin().read_line(&mut String::new());
    }

    /// Another maker's app, on a machine with no radio.
    fn phone() {
        joins_the_home(2);
        let mut code = String::new();
        std::io::stdin().read_line(&mut code).unwrap();
        let read = setup_code::parse(code.trim()).unwrap();
        let setup_code::Discriminator::Long(discriminator) = read.discriminator else {
            panic!("the QR code's has twelve bits");
        };
        let theirs = controller(Bluetooth::Rig(Vec::new()), None, None);
        let mut pairing = [0; 16];
        getrandom::fill(&mut pairing).unwrap();
        assert!(theirs.pair(PairRequest {
            pairing,
            node_id: LAMP,
            code: Code::new(read.passcode, Discriminator::Long(discriminator)),
        }));
        loop {
            match next(&theirs, PATIENCE).expect("the pairing ends") {
                Happening::Step { step, pairing, .. } => {
                    if step == Step::Completing {
                        theirs.handle().keeps(pairing, true);
                    }
                }
                Happening::Paired { report, .. } => {
                    assert_eq!(report.network, Network::Thread);
                    break;
                }
                other => panic!("expected the device to pair, got {other:?}"),
            }
        }
        say("paired");
        // Over IP, since it has no radio.
        assert_eq!(block_on(theirs.route(LAMP)), Some(true));
        let node = i64::try_from(LAMP).unwrap();
        assert_eq!(switch(&theirs, node, true), Answered::Done);
        say("switched");
    }
}

/// A server that is to be its Thread network's border router opens its own
/// network interface, or says each thing it lacks (area 11, "Jadpo as a
/// border router"; chunk MT16). jadpo-thread's `border.rs` has what each
/// lack is found by, in networks of its own.
#[test]
fn a_border_router_lacking_something_says_what() {
    use jadpo_std::connections::{Connection, ConnectionDriver};
    use jadpo_std::matter;

    let plan = |border_router: bool| {
        let thread = matter::MatterThread {
            dataset: 1,
            radio: Some(2),
            border_router,
        };
        let matter = matter::MatterPlan {
            fabric: 0,
            label: "House".to_string(),
            interface: None,
            test_devices: false,
            wifi: None,
            thread: Some(thread),
            device_json: None,
            events: matter::MatterEvents::default(),
            timeout_ms: matter::TIMEOUT_MS,
            rate_limit: (matter::RATE_COMMANDS, matter::RATE_WITHIN_MS),
            retention: None,
            min_interval_ms: matter::MIN_INTERVAL_MS,
            max_interval_ms: matter::MAX_INTERVAL_MS,
        };
        let driver = ConnectionDriver::Matter(Box::new(matter));
        jadpo_std::RuntimePlan {
            connections: vec![Connection::new("home", driver)],
            ..Default::default()
        }
    };
    let fabric = jadpo_host_native::matter::MatterFabric::stand_in("home");
    let open = |plan| {
        let permitted = jadpo_host_native::matter::keep_permissions().unwrap();
        jadpo_host_native::matter::border_router(&plan, Some(&fabric), permitted)
            .map(|name| name.map(str::to_string))
    };
    // First, since this thread has none to keep from then on.
    match open(plan(true)) {
        // As root of a container given all three.
        Ok(interface) => assert!(interface.unwrap().starts_with("jadpo")),
        Err(problems) => {
            assert!(!problems.is_empty());
            for problem in problems {
                let word = problem["problem"].as_str().unwrap();
                assert_eq!(
                    word == "border_router_unsupported",
                    !cfg!(target_os = "linux")
                );
                assert_eq!(problem["connection"], "home");
                let message = problem["message"].as_str().unwrap();
                let begins = "`home` makes Jadpo a border router (`border_router: true`), but ";
                assert!(message.starts_with(begins), "{message}");
            }
        }
    }
    assert_eq!(open(plan(false)), Ok(None));
}
