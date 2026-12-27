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

/// A server that is to be its Thread network's border router opens its own
/// network interface, or says each thing it lacks (area 11, "Jadpo as a
/// border router"; chunk MT16). jadpo-thread's `border.rs` has what each
/// lack is found by, in networks of its own.
#[test]
fn a_border_router_lacking_something_says_what() {
    use jadpo_std::connections::{Connection, ConnectionDriver};

    let plan = |border_router: bool| {
        let matter = serde_json::json!({
            "fabric": 0,
            "label": "House",
            "interface": null,
            "thread": { "dataset": 1, "radio": 2, "border_router": border_router },
        });
        let driver = ConnectionDriver::Matter(serde_json::from_value(matter).unwrap());
        jadpo_std::RuntimePlan {
            connections: vec![Connection::new("home", driver)],
            ..Default::default()
        }
    };
    let fabric = jadpo_host_native::matter::MatterFabric::stand_in("home");
    let open = |plan| {
        jadpo_host_native::matter::border_router(&plan, Some(&fabric))
            .map(|name| name.map(str::to_string))
    };
    assert_eq!(open(plan(false)), Ok(None));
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
}
