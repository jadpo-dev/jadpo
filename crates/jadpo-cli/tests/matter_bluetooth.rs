//! Pairing a Matter device out of its box (area 11, "Pairing a new
//! device"; chunks MT8 and MT9): the app's `wifi:` and `thread:` as `jadpo
//! dev` starts, and the device itself over real Bluetooth, BlueZ to BlueZ.
//!
//! The tests that need Bluetooth are ignored by name, not passed,
//! where they can't run: they want Linux with BlueZ running and two
//! Bluetooth controllers, the app's `hci0` and the device's `hci1`, both
//! on. The kernel makes such a pair with no hardware, here on Ubuntu
//! 24.04, whose packages `linux-modules-extra-$(uname -r)`, `bluez` and
//! `bluez-test-tools` have what it takes:
//!
//! ```text
//! sudo modprobe hci_vhci
//! sudo btvirt -l2 &
//! sudo btmgmt --index 0 power on
//! sudo btmgmt --index 1 power on
//! cargo test -p jadpo-cli --features radio --test integration matter_bluetooth -- --ignored --test-threads=1
//! ```
//!
//! `--features radio` adds the one over a Thread radio of the app's own,
//! OpenThread's simulated one, which takes CMake and libclang to build.
//!
//! Run without them they fail, saying what is missing. What a pairing does
//! step by step is tested on every machine, over a stand-in for the radio,
//! by jadpo-matter's `tests/bluetooth.rs`.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use jadpo_cli::Session;
use jadpo_cli::dev::{DevArgs, serve_to};
use jadpo_term::{ColorChoice, Environment};
use serde_json::json;

use crate::matter_devices::{
    APP, CONFIG, Device, environment, events, holding, jadpo, labelled, of_pairing, pair, project,
    write,
};

/// The network the tests' app gives, which exists nowhere.
const NAME: &str = "Example network";
const PASSWORD: &str = "an example password";

/// The Bluetooth controller the device advertises on, the app's being `hci0`.
const DEVICE_ADAPTER: &str = "hci1";

/// The Matter project with `wifi:`, a fabric made for it when `fabric`.
fn with_wifi(name: &str, fabric: bool) -> PathBuf {
    let root = project(name, fabric);
    let app = APP.replace(
        "            label: \"Jadpo tests\"\n",
        "            label: \"Jadpo tests\"\n            wifi: {\n                ssid: config.wifi_name\n                password: config.wifi_password\n            }\n",
    );
    assert_ne!(app, APP);
    write(&root, "app.jadpo", &app);
    let config = CONFIG.replace(
        "    home_fabric: Matter.Fabric\n",
        "    home_fabric: Matter.Fabric\n    /// The network new devices join.\n    wifi_name: Text\n    /// Its password.\n    wifi_password: Text {\n        secret: true\n    }\n",
    );
    assert_ne!(config, CONFIG);
    write(&root, "config.jadpo", &config);
    root
}

/// The Matter project with `thread:`, a fabric made for it when `fabric`.
fn with_thread(name: &str, fabric: bool) -> PathBuf {
    let root = project(name, fabric);
    let app = APP.replace(
        "            label: \"Jadpo tests\"\n",
        "            label: \"Jadpo tests\"\n            thread: {\n                dataset: config.thread_dataset\n            }\n",
    );
    assert_ne!(app, APP);
    write(&root, "app.jadpo", &app);
    let config = CONFIG.replace(
        "    home_fabric: Matter.Fabric\n",
        "    home_fabric: Matter.Fabric\n    /// The Thread network new devices join.\n    thread_dataset: Matter.ThreadDataset\n",
    );
    assert_ne!(config, CONFIG);
    write(&root, "config.jadpo", &config);
    root
}

/// The same with a radio of the app's own, and a fabric.
pub(super) fn with_radio(name: &str) -> PathBuf {
    let root = with_thread(name, true);
    for (path, from, to) in [
        (
            "app.jadpo",
            "                dataset: config.thread_dataset\n",
            "                dataset: config.thread_dataset\n                radio: config.thread_radio\n",
        ),
        (
            "config.jadpo",
            "    thread_dataset: Matter.ThreadDataset\n",
            "    thread_dataset: Matter.ThreadDataset\n    /// The radio's serial device.\n    thread_radio: FilePath\n",
        ),
    ] {
        let text = fs::read_to_string(root.join(path)).expect("the project's file");
        let with = text.replace(from, to);
        assert_ne!(with, text);
        write(&root, path, &with);
    }
    root
}

/// A new Thread network's dataset.
pub(super) fn dataset() -> String {
    jadpo_std::matter::dataset::generate(&|bytes| getrandom::fill(bytes).is_ok())
        .expect("a dataset")
}

/// Whether `shown` holds any eight bytes of `dataset`.
pub(super) fn shows(shown: &str, dataset: &str) -> bool {
    let shown = shown.to_lowercase();
    (0..=dataset.len().saturating_sub(16))
        .step_by(2)
        .any(|at| shown.contains(&dataset[at..at + 16]))
}

/// Adds `lines` to the project's `.env.local`.
pub(super) fn set(root: &Path, lines: &str) {
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join(".env.local"))
        .expect(".env.local");
    file.write_all(lines.as_bytes()).expect("written");
}

/// What `jadpo dev` says when it doesn't start.
fn refused(root: &Path, url: &str) -> String {
    let args = DevArgs {
        cwd: root.to_path_buf(),
        port: 0,
        url: Some(url.to_string()),
        no_run: false,
        json: false,
        choice: ColorChoice::Never,
        fake: Vec::new(),
        sandbox: Vec::new(),
        export_telemetry: false,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    // Stopped at once should it start, so a start is a failure and not a
    // test that never ends.
    let code = serve_to(&args, &Environment::empty(), &mut out, &mut err, &|| true);
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out),
        String::from_utf8_lossy(&err)
    );
    assert_ne!(code, 0, "{said}");
    said
}

#[test]
fn a_wifi_setting_no_network_has_stops_the_start_and_is_never_shown() {
    if !jadpo_test::live() {
        return;
    }
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let short = "sevench";
    let long = "a name of more than thirty-two bytes";
    for (name, wifi_name, password, variable) in [
        ("password", NAME, short, "WIFI_PASSWORD"),
        ("name", long, PASSWORD, "WIFI_NAME"),
    ] {
        let root = with_wifi(&format!("wifi-{name}"), true);
        set(
            &root,
            &format!("WIFI_NAME=\"{wifi_name}\"\nWIFI_PASSWORD=\"{password}\"\n"),
        );
        let said = refused(&root, &url);
        assert!(
            said.contains("The Wi-Fi network for new Matter devices can't be used"),
            "{said}"
        );
        assert!(said.contains(variable), "{said}");
        for value in [wifi_name, password] {
            assert!(!said.contains(value), "{said}");
        }
    }
}

/// `jadpo dev` runs before a fabric is made, whatever else the connection
/// reads; with one, a network it doesn't know is never made up.
#[test]
fn the_wifi_settings_are_wanted_once_there_is_a_fabric() {
    if !jadpo_test::live() {
        return;
    }
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let without = with_wifi("wifi-unset", false);
    let dev = crate::http::Dev::start_on(&without, &url);
    let ready = dev.send("GET", "/health/ready", &[], "").json();
    assert_eq!(
        ready["integrations"]["home"]["fabric"], "no_fabric",
        "{ready}"
    );
    drop(dev);

    let fabric = with_wifi("wifi-unset-fabric", true);
    let said = refused(&fabric, &url);
    assert!(said.contains("WIFI_NAME"), "{said}");
    assert!(said.contains("WIFI_PASSWORD"), "{said}");
}

/// A radio of the app's own needs OpenThread, which this `jadpo` is built
/// without unless it was asked for (chunk MT12): the start says so, rather
/// than run with no radio.
#[cfg(not(feature = "radio"))]
#[test]
fn a_radio_this_jadpo_cant_run_stops_the_start() {
    let root = with_radio("thread-radio");
    let whole = dataset();
    set(
        &root,
        &format!("THREAD_DATASET=\"{whole}\"\nTHREAD_RADIO=\"/dev/null\"\n"),
    );
    // Refused before any database is asked for.
    let said = refused(&root, "postgresql://jadpo@127.0.0.1:1/none");
    assert!(
        said.contains("The app's own Thread radio can't be used"),
        "{said}"
    );
    let why = if cfg!(unix) {
        "--features radio"
    } else {
        "works on Linux and macOS alone"
    };
    assert!(said.contains(why), "{said}");
    assert!(!shows(&said, &whole), "the refusal shows the dataset");
}

/// A dataset that isn't one stops the start, whoever wrote it there, and
/// what is wrong is said without it.
#[test]
fn a_dataset_that_isnt_one_stops_the_start_and_is_never_shown() {
    if !jadpo_test::live() {
        return;
    }
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let whole = dataset();
    let cut = &whole[..whole.len() - 2];
    let twice = format!("{whole}{whole}");
    for (name, value) in [("cut", cut), ("twice", &twice)] {
        let root = with_thread(&format!("thread-{name}"), true);
        set(&root, &format!("THREAD_DATASET=\"{value}\"\n"));
        let said = refused(&root, &url);
        assert!(said.contains("THREAD_DATASET"), "{said}");
        assert!(!shows(&said, &whole), "{said}");
    }
}

/// As the Wi-Fi settings are: not before there is a fabric, and never made
/// up once there is one.
#[test]
fn the_dataset_is_wanted_once_there_is_a_fabric() {
    if !jadpo_test::live() {
        return;
    }
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let without = with_thread("thread-unset", false);
    let dev = crate::http::Dev::start_on(&without, &url);
    let ready = dev.send("GET", "/health/ready", &[], "").json();
    assert_eq!(
        ready["integrations"]["home"]["fabric"], "no_fabric",
        "{ready}"
    );
    drop(dev);

    let fabric = with_thread("thread-unset-fabric", true);
    let said = refused(&fabric, &url);
    assert!(said.contains("THREAD_DATASET"), "{said}");
}

/// The Bluetooth controllers this machine has, or why the test can't run.
fn controllers() {
    let root = Path::new("/sys/class/bluetooth");
    let missing: Vec<&str> = ["hci0", DEVICE_ADAPTER]
        .into_iter()
        .filter(|name| !root.join(name).exists())
        .collect();
    assert!(
        missing.is_empty(),
        "this test needs Linux with two Bluetooth controllers, and {} isn't here: the top of {} says how to make a pair",
        missing.join(" or "),
        file!()
    );
}

/// Has the device advertise once the app is scanning for it: the virtual
/// controllers pass an advertisement on only as it starts.
fn advertise(device: &mut Device) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let said = Command::new("busctl")
            .args(["--system", "get-property", "org.bluez", "/org/bluez/hci0"])
            .args(["org.bluez.Adapter1", "Discovering"])
            .output()
            .expect("systemd's `busctl` runs");
        if String::from_utf8_lossy(&said.stdout).trim() == "b true" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the app never scanned: {}",
            String::from_utf8_lossy(&said.stderr)
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    device.tell("advertise", "advertising");
}

#[test]
#[ignore = "needs Linux with BlueZ and two Bluetooth controllers, as hci_vhci makes"]
fn a_device_out_of_its_box_pairs_over_bluetooth_and_joins_the_network() {
    controllers();
    let root = with_wifi("bluetooth", true);
    set(
        &root,
        &format!("WIFI_NAME=\"{NAME}\"\nWIFI_PASSWORD=\"{PASSWORD}\"\n"),
    );
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let dev = holding(&root, &url);
    let mut plug = Device::start("plug", &["--bluetooth", DEVICE_ADAPTER]);
    let code = plug.manual_code();

    let asked = jadpo(&root, &["matter", "pair", "--label", "Desk plug"], true);
    let Some(Session::Matter(args)) = asked.session else {
        panic!("a pairing session: {}{}", asked.stdout, asked.stderr);
    };
    let environment = environment(&root);
    let paired = std::thread::scope(|scope| {
        scope.spawn(|| advertise(&mut plug));
        jadpo_cli::matter_devices::pair_with(&args, &code, &environment)
    });
    assert_eq!(
        paired.code,
        0,
        "{}{}\n{}",
        paired.stdout,
        paired.stderr,
        dev.log()
    );
    for step in [
        "Found the device over Bluetooth, discriminator ",
        "Verified its attestation",
        "Issued its certificate, node 0x",
        "Gave it the Wi-Fi network",
    ] {
        assert!(paired.stderr.contains(step), "{step}: {}", paired.stderr);
    }

    let added = events(&url, "DeviceAdded", 1, Duration::from_secs(10));
    assert_eq!(added[0]["device"]["label"], "Desk plug", "{}", added[0]);
    assert_eq!(
        plug.said("wifi"),
        json!({"ssid": NAME, "password": PASSWORD})
    );
    for shown in [&paired.stdout, &paired.stderr, &dev.log()] {
        for secret in [PASSWORD, &code] {
            assert!(!shown.contains(secret), "{shown}");
        }
    }
}

/// A Thread device is given the dataset over Bluetooth, byte for byte, and
/// is then reached where it advertises itself on the network, as one is
/// through its border router: it answers there, and is removed there.
#[test]
#[ignore = "needs Linux with BlueZ and two Bluetooth controllers, as hci_vhci makes"]
fn a_thread_device_is_given_the_dataset_and_reached_where_it_advertises() {
    controllers();
    let root = with_thread("bluetooth-thread", true);
    let dataset = dataset();
    set(&root, &format!("THREAD_DATASET=\"{dataset}\"\n"));
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let dev = holding(&root, &url);
    let mut bulb = Device::start(
        "plug",
        &["--bluetooth", DEVICE_ADAPTER, "--needs", "thread"],
    );
    let code = bulb.manual_code();

    let asked = jadpo(&root, &["matter", "pair", "--label", "Hall plug"], true);
    let Some(Session::Matter(args)) = asked.session else {
        panic!("a pairing session: {}{}", asked.stdout, asked.stderr);
    };
    let environment = environment(&root);
    let paired = std::thread::scope(|scope| {
        scope.spawn(|| advertise(&mut bulb));
        jadpo_cli::matter_devices::pair_with(&args, &code, &environment)
    });
    assert_eq!(
        paired.code,
        0,
        "{}{}\n{}",
        paired.stdout,
        paired.stderr,
        dev.log()
    );
    for step in [
        "Found the device over Bluetooth, discriminator ",
        "Verified its attestation",
        "Gave it the Thread network",
    ] {
        assert!(paired.stderr.contains(step), "{step}: {}", paired.stderr);
    }
    assert_eq!(bulb.said("thread"), json!(dataset));
    bulb.fabrics_until(labelled, Duration::from_secs(10));

    let added = events(&url, "DeviceAdded", 1, Duration::from_secs(10));
    let device = &added[0]["device"];
    assert_eq!(device["network"], "thread", "{device}");
    let id = device["id"].as_str().expect("an id");
    let shown = jadpo(&root, &["matter", "devices", "show", "Hall plug"], false);
    assert_eq!(shown.code, 0, "{}", shown.stderr);
    let removed = dev.send("DELETE", &format!("/devices/{id}"), &[], "");
    assert_eq!(removed.status, 200, "{}\n{}", removed.text(), dev.log());
    assert_eq!(removed.json()["reason"], "removed", "{}", removed.text());
    bulb.fabrics_until(<[_]>::is_empty, Duration::from_secs(10));

    for shown in [&paired.stdout, &paired.stderr, &shown.stdout, &dev.log()] {
        assert!(!shows(shown, &dataset), "{shown}");
        assert!(!shown.contains(&code), "{shown}");
    }
}

#[test]
#[ignore = "needs Linux with BlueZ and two Bluetooth controllers, as hci_vhci makes"]
fn a_device_that_needs_wifi_fails_no_network_without_it() {
    controllers();
    let root = project("bluetooth-no-wifi", true);
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let dev = holding(&root, &url);
    let mut plug = Device::start("plug", &["--bluetooth", DEVICE_ADAPTER]);
    let started = pair(&dev, &plug.manual_code(), None);
    advertise(&mut plug);
    let failed = events(&url, "PairingFailed", 1, Duration::from_secs(120));
    assert_eq!(
        *of_pairing(&failed, &started),
        json!({"pairing": started, "reason": "no_network"}),
        "{}",
        dev.log()
    );
    // It was given nothing: no certificate, and no network.
    for line in plug.unread() {
        assert!(line["wifi"].is_null(), "{line}");
        assert!(
            line["fabrics"].as_array().is_none_or(Vec::is_empty),
            "{line}"
        );
    }
}

/// The same with a radio of the app's own (chunk MT13): the device joins
/// the network `jadpo dev` runs and registers with it, which is the only
/// place it is found, and what ends its pairing and its removal go through the
/// radio. Its commands and reports are jadpo-host-native's `tests/radio.rs`.
#[cfg(all(unix, feature = "radio"))]
#[test]
#[ignore = "needs Linux with BlueZ and two Bluetooth controllers, as hci_vhci makes"]
fn a_thread_device_joins_the_apps_own_network_and_is_reached_through_its_radio() {
    controllers();
    let air = crate::simulated::Air::new(9);
    let (own, others) = (air.radio(1), air.radio(2));
    let root = with_radio("bluetooth-radio");
    let dataset = dataset();
    set(
        &root,
        &format!(
            "THREAD_DATASET=\"{dataset}\"\nTHREAD_RADIO=\"{}\"\n",
            own.path().display()
        ),
    );
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let dev = holding(&root, &url);
    let radio = thread_device();
    let mut bulb = Device::start(
        "plug",
        &[
            "--bluetooth",
            DEVICE_ADAPTER,
            "--needs",
            "thread",
            "--thread",
            radio.to_str().expect("a path"),
            others.path().to_str().expect("a path"),
        ],
    );
    let code = bulb.manual_code();

    let asked = jadpo(&root, &["matter", "pair", "--label", "Hall plug"], true);
    let Some(Session::Matter(args)) = asked.session else {
        panic!("a pairing session: {}{}", asked.stdout, asked.stderr);
    };
    let environment = environment(&root);
    let paired = std::thread::scope(|scope| {
        scope.spawn(|| advertise(&mut bulb));
        jadpo_cli::matter_devices::pair_with(&args, &code, &environment)
    });
    assert_eq!(
        paired.code,
        0,
        "{}{}\n{}",
        paired.stdout,
        paired.stderr,
        dev.log()
    );
    let added = events(&url, "DeviceAdded", 1, Duration::from_secs(10));
    let device = &added[0]["device"];
    assert_eq!(device["network"], "thread", "{device}");
    let id = device["id"].as_str().expect("an id");
    let removed = dev.send("DELETE", &format!("/devices/{id}"), &[], "");
    assert_eq!(removed.status, 200, "{}\n{}", removed.text(), dev.log());
    assert_eq!(removed.json()["reason"], "removed", "{}", removed.text());
    bulb.fabrics_until(<[_]>::is_empty, Duration::from_secs(10));
    for shown in [&paired.stdout, &paired.stderr, &dev.log()] {
        assert!(!shows(shown, &dataset), "{shown}");
        assert!(!shown.contains(&code), "{shown}");
    }
}

/// jadpo-thread's example that is a virtual device's radio, built if it
/// isn't.
#[cfg(all(unix, feature = "radio"))]
fn thread_device() -> PathBuf {
    let built = Command::new(env!("CARGO"))
        .args(["build", "--locked", "-p", "jadpo-thread"])
        .args(["--example", "thread_device", "--features", "testing"])
        .status()
        .expect("cargo runs");
    assert!(built.success(), "the device's radio builds");
    let exe = std::env::current_exe().expect("the test binary's path");
    let profile = exe.ancestors().nth(2).expect("the profile folder");
    profile.join("examples").join("thread_device")
}
