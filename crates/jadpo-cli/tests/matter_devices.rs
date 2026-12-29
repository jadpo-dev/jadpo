//! Pairing and removing Matter devices (area 11, "Pairing Matter devices",
//! "Devices and endpoints" and "Where it runs"; area 14, "`jadpo matter`";
//! chunk MT3), against the test rig's virtual devices: jadpo-matter's
//! `examples/virtual_device.rs`, each a process of its own on this
//! machine's network with a test certificate, found by mDNS as a device in
//! the house is.
//!
//! On `jadpo dev`, each device pairs from its code, through `home.devices
//! .pair` or `jadpo matter pair`, and `Matter.DeviceAdded` carries its
//! endpoints, device types and features; a wrong code fails `wrong_code`;
//! `jadpo matter devices` lists them and `remove` takes them off, the
//! device holding the fabric no more; one that doesn't answer is removed
//! with `--forget` only; a server stopped mid-pairing leaves the device
//! holding no certificate Jadpo doesn't know. The stand-in answers the
//! calls as a fabric with no devices. Compiled, a native deployable holds
//! the fabric and pairs, and its second server, started with the fabric
//! rotated since (chunk MT11), takes it over within ten seconds of the
//! first stopping, and shares the device with another controller, each
//! commanding it.

use std::fs;
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use jadpo_cli::{Output, Session, run};
use jadpo_term::Environment;
use serde_json::{Value, json};

use crate::http::Dev;

pub(super) const APP: &str = "application {\n    connections: {\n        main: {\n            driver: Driver.postgres\n        }\n        home: {\n            driver: Driver.matter\n            fabric: config.home_fabric\n            label: \"Jadpo tests\"\n            test_devices: true\n            domains: [lighting]\n        }\n    }\n    events: {\n        store: main\n    }\n    receiving: {\n        home: {\n            events: [Matter.DeviceAdded, Matter.DeviceRemoved, Matter.PairingFailed]\n        }\n    }\n}\n";

pub(super) const CONFIG: &str = "config {\n    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.\n    home_fabric: Matter.Fabric\n}\n";

const FILES: &[(&str, &str)] = &[
    (
        "policy.jadpo",
        "use lighting\n\npolicy {\n    actions: {\n        lighting.add_device: [Access.public]\n        lighting.list_devices: [Access.public]\n        lighting.show_device: [Access.public]\n        lighting.remove_device: [Access.public]\n    }\n}\n",
    ),
    (
        "domains/lighting/entities/lamp.jadpo",
        "/// A lamp.\nentity Lamp {\n    id: Uuid\n    on: Bool\n\n    policy: {\n        read: [Access.authenticated]\n    }\n}\n",
    ),
    (
        "domains/lighting/types/device_pairing.jadpo",
        "/// What a person typed to pair a device.\ntype DevicePairing = Input {\n    /// The pairing code the device or its app shows.\n    code: Matter.SetupCode\n    /// What to call it.\n    label: Matter.DeviceLabel?\n}\n",
    ),
    (
        "domains/lighting/types/pairing_started.jadpo",
        "/// A pairing under way.\ntype PairingStarted = Output {\n    /// Its id, which its event carries.\n    pairing: Matter.PairingId\n}\n",
    ),
    (
        "domains/lighting/types/device_view.jadpo",
        "/// A device, as the app's clients see it.\ntype DeviceView = Output {\n    /// Jadpo's id for it.\n    id: Matter.DeviceId\n    /// What it is called.\n    label: Matter.DeviceLabel?\n}\n",
    ),
    (
        "domains/lighting/types/removal_view.jadpo",
        "/// Why a device left.\ntype RemovalView = Output {\n    /// How it went.\n    reason: Matter.RemovalReason\n}\n",
    ),
    (
        "domains/lighting/failures/device_missing.jadpo",
        "/// The device isn't on the fabric.\ntype DeviceMissing = Failure {\n    kind: FailureKind.not_found\n    message: \"That device isn't paired.\"\n}\n",
    ),
    (
        "domains/lighting/failures/device_away.jadpo",
        "/// The device didn't answer.\ntype DeviceAway = Failure {\n    kind: FailureKind.unavailable\n    message: \"That device didn't answer.\"\n}\n",
    ),
    (
        "domains/lighting/actions/add_device.jadpo",
        "use app { home }\nuse lighting/types { DevicePairing, PairingStarted }\n\n/// Starts pairing the device whose code a person typed.\naction add_device(pairing: DevicePairing) -> PairingStarted {\n    var started: Matter.PairingId = home.devices.pair(pairing.code, label: pairing.label)\n    return PairingStarted {\n        pairing: started\n    }\n}\n",
    ),
    (
        "domains/lighting/actions/show_device.jadpo",
        "use app { home }\nuse lighting/failures { DeviceMissing }\nuse lighting/types { DeviceView }\n\n/// One device on the fabric.\naction show_device(device_id: Matter.DeviceId) fails DeviceMissing -> DeviceView {\n    var device: Matter.Device = attempt home.devices.get(device_id) {\n        device_gone: DeviceMissing\n    }\n    return DeviceView {\n        id: device.id\n        label: device.label\n    }\n}\n",
    ),
    (
        "domains/lighting/actions/list_devices.jadpo",
        "use app { home }\nuse lighting/types { DeviceView }\n\n/// The devices on the fabric, newest first.\naction list_devices() -> List<DeviceView> {\n    var page: Page<Matter.Device> = home.devices.list()\n    return list.map(page.items, device -> DeviceView {\n        id: device.id\n        label: device.label\n    })\n}\n",
    ),
    (
        "domains/lighting/actions/remove_device.jadpo",
        "use app { home }\nuse lighting/failures { DeviceAway, DeviceMissing }\nuse lighting/types { RemovalView }\n\n/// Takes a device off the fabric.\naction remove_device(device_id: Matter.DeviceId) fails DeviceMissing, DeviceAway -> RemovalView {\n    var reason: Matter.RemovalReason = attempt home.devices.remove(device_id) {\n        device_gone: DeviceMissing\n        unreachable: DeviceAway\n    }\n    return RemovalView {\n        reason: reason\n    }\n}\n",
    ),
    (
        "domains/lighting/actions/note_joined.jadpo",
        "/// Hears a device that joined.\naction note_joined(device: Matter.Device) -> Unit {\n}\n",
    ),
    (
        "domains/lighting/actions/note_left.jadpo",
        "/// Hears a device that left.\naction note_left(reason: Matter.RemovalReason) -> Unit {\n}\n",
    ),
    (
        "domains/lighting/actions/note_failure.jadpo",
        "/// Hears a pairing that didn't finish.\naction note_failure(reason: Matter.PairingRefusal) -> Unit {\n}\n",
    ),
    (
        "domains/lighting/subscribers/note_added.jadpo",
        "use lighting/actions { note_joined }\n\n/// Hears each device that joins.\nsubscriber note_added {\n    on: Matter.DeviceAdded\n    run: note_joined(event.device)\n}\n",
    ),
    (
        "domains/lighting/subscribers/note_removed.jadpo",
        "use lighting/actions { note_left }\n\n/// Hears each device that leaves.\nsubscriber note_removed {\n    on: Matter.DeviceRemoved\n    run: note_left(event.reason)\n}\n",
    ),
    (
        "domains/lighting/subscribers/note_failed.jadpo",
        "use lighting/actions { note_failure }\n\n/// Hears each pairing that didn't finish.\nsubscriber note_failed {\n    on: Matter.PairingFailed\n    run: note_failure(event.reason)\n}\n",
    ),
    (
        "domains/lighting/routes/devices.jadpo",
        "use lighting/types { DevicePairing, DeviceView, PairingStarted, RemovalView }\nuse lighting/actions { add_device, list_devices, remove_device, show_device }\n\n/// The fabric's devices.\nroutes Devices {\n    prefix: /devices\n\n    /// Starts pairing a device.\n    POST / {\n        authentication: RouteAuthentication.none\n        input: DevicePairing\n        output: PairingStarted\n        status: SuccessStatus.accepted\n        run: add_device(input)\n    }\n\n    /// The devices, newest first.\n    GET / {\n        authentication: RouteAuthentication.none\n        output: List<DeviceView>\n        run: list_devices()\n    }\n\n    /// One device.\n    GET /{device_id: Matter.DeviceId} {\n        authentication: RouteAuthentication.none\n        output: DeviceView\n        run: show_device(device_id)\n    }\n\n    /// Takes one off the fabric.\n    DELETE /{device_id: Matter.DeviceId} {\n        authentication: RouteAuthentication.none\n        output: RemovalView\n        run: remove_device(device_id)\n    }\n}\n",
    ),
];

pub(super) fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, text).expect("write");
}

fn write_project(root: &Path) {
    write(root, "app.jadpo", APP);
    write(root, "config.jadpo", CONFIG);
    for (path, text) in FILES {
        write(root, path, text);
    }
}

/// The app at a fresh folder called `name`, its migration written and,
/// with `fabric`, a fabric made for it.
pub(super) fn project(name: &str, fabric: bool) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("matter-mt3-{name}"));
    let _ = fs::remove_dir_all(&root);
    write_project(&root);
    let migrated = jadpo(&root, &["migrate", "new", "initial"], false);
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
    if fabric {
        fs::create_dir_all(root.join("keys")).expect("keys");
        let made = jadpo(
            &root,
            &[
                "matter",
                "fabric",
                "new",
                "home_fabric",
                "--root-key",
                "keys/root.pem",
            ],
            false,
        );
        assert_eq!(made.code, 0, "{}{}", made.stdout, made.stderr);
    }
    root
}

pub(super) fn environment(cwd: &Path) -> Environment {
    Environment::empty()
        .with_var("SOURCE_DATE_EPOCH", "1798156800")
        .with_var("NO_COLOR", "1")
        .with_var("HOME", cwd.to_str().expect("a path"))
        .with_cwd(cwd)
}

pub(super) fn jadpo(cwd: &Path, args: &[&str], stdin_terminal: bool) -> Output {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    run(
        &args,
        &environment(cwd).with_terminals(stdin_terminal, false, false),
    )
}

/// The value `.env.local` gives `variable`.
fn local(root: &Path, variable: &str) -> Option<String> {
    let text = fs::read_to_string(root.join(".env.local")).ok()?;
    text.lines().find_map(|line| {
        line.strip_prefix(&format!("{variable}="))
            .map(|value| value.trim_matches('"').to_string())
    })
}

// --- the virtual devices ----------------------------------------------------------

/// A virtual device, stopped when dropped.
pub(super) struct Device {
    child: Child,
    lines: mpsc::Receiver<Value>,
    ready: Value,
    /// It is on a Bluetooth adapter, which it lets go of before it stops.
    on_adapter: bool,
}

impl Device {
    pub(super) fn start(kind: &str, extra: &[&str]) -> Device {
        let path = virtual_device();
        let mut child = Command::new(&path)
            .args(["--device", kind, "--port", "0", "--discriminator"])
            .arg(discriminator().to_string())
            .arg("--passcode")
            .arg(passcode().to_string())
            .args(extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap_or_else(|error| panic!("{} starts: {error}", path.display()));
        let stdout = child.stdout.take().expect("its output");
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { return };
                if let Ok(value) = serde_json::from_str::<Value>(&line)
                    && send.send(value).is_err()
                {
                    return;
                }
            }
        });
        let ready = lines
            .recv_timeout(Duration::from_secs(30))
            .expect("the device says it is ready");
        assert_eq!(ready["ready"], true, "{ready}");
        Device {
            child,
            lines,
            ready,
            on_adapter: extra.contains(&"--bluetooth"),
        }
    }

    /// Its manual pairing code.
    pub(super) fn manual_code(&self) -> String {
        self.ready["manual_code"]
            .as_str()
            .expect("a manual code")
            .to_string()
    }

    /// Its QR code's text, which names its whole discriminator, so no other
    /// device on the network is likely to be tried with it.
    pub(super) fn qr_code(&self) -> String {
        self.ready["qr_code"]
            .as_str()
            .expect("a QR code")
            .to_string()
    }

    /// A manual code with its discriminator and the passcode after its
    /// own: one that finds it and doesn't open it.
    fn wrong_code(&self) -> String {
        let passcode =
            u32::try_from(self.ready["passcode"].as_u64().expect("a passcode")).expect("27 bits");
        let discriminator = u16::try_from(
            self.ready["discriminator"]
                .as_u64()
                .expect("a discriminator"),
        )
        .expect("12 bits");
        manual_code(passcode + 1, discriminator)
    }

    /// Makes the next `count` commands it is sent act and go unanswered,
    /// once it says it has taken that.
    pub(super) fn lose(&mut self, count: u32) {
        assert_eq!(self.tell(&format!("lose {count}"), "losing"), count);
    }

    /// Sends it `command`, and gives what it says of `answer` once it has
    /// taken it.
    pub(super) fn tell(&mut self, command: &str, answer: &str) -> Value {
        use std::io::Write as _;
        let stdin = self.child.stdin.as_mut().expect("its input");
        writeln!(stdin, "{command}").expect("the device reads its input");
        stdin.flush().expect("the device reads its input");
        self.said(answer)
    }

    /// What it says next of `what`, within ten seconds.
    pub(super) fn said(&self, what: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = self
                .lines
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("the device said nothing of `{what}`"));
            if !line[what].is_null() {
                return line[what].clone();
            }
        }
    }

    /// All it has said that nothing here has read.
    pub(super) fn unread(&self) -> Vec<Value> {
        self.lines.try_iter().collect()
    }

    /// Its passcode and discriminator, for a controller that isn't the
    /// app's.
    pub(super) fn code(&self) -> jadpo_matter::Code {
        let number = |name: &str| self.ready[name].as_u64().expect("a number");
        jadpo_matter::Code::new(
            u32::try_from(number("passcode")).expect("27 bits"),
            jadpo_matter::Discriminator::Long(
                u16::try_from(number("discriminator")).expect("12 bits"),
            ),
        )
    }

    /// The fabrics it holds once they settle to what `wanted` accepts.
    #[track_caller]
    pub(super) fn fabrics_until(
        &self,
        wanted: impl Fn(&[Value]) -> bool,
        within: Duration,
    ) -> Vec<Value> {
        let deadline = Instant::now() + within;
        let mut last = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => {
                    if let Some(fabrics) = line["fabrics"].as_array() {
                        last = fabrics.clone();
                        if wanted(&last) {
                            return last;
                        }
                    }
                }
                Err(_) => panic!("the device's fabrics didn't settle; last {last:?}"),
            }
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        use std::io::Write as _;
        if self.on_adapter
            && let Some(stdin) = &mut self.child.stdin
            && writeln!(stdin, "quiet").is_ok()
        {
            let deadline = Instant::now() + Duration::from_secs(5);
            while let Ok(line) = self
                .lines
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                && line["quiet"].is_null()
            {}
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The virtual device's program, built beside this test binary when a run
/// of this package alone didn't build jadpo-matter's examples.
fn virtual_device() -> PathBuf {
    let exe = std::env::current_exe().expect("the test binary's path");
    let profile = exe
        .parent()
        .and_then(|deps| deps.parent())
        .expect("the profile folder")
        .to_path_buf();
    let path = profile
        .join("examples")
        .join(format!("virtual_device{}", std::env::consts::EXE_SUFFIX));
    if !path.exists() {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
        let mut command = Command::new(cargo);
        command.args([
            "build",
            "--locked",
            "-p",
            "jadpo-matter",
            "--example",
            "virtual_device",
        ]);
        if profile.file_name().is_some_and(|name| name == "release") {
            command.arg("--release");
        }
        let built = command.status().expect("cargo runs");
        assert!(built.success(), "the virtual device builds");
    }
    path
}

/// A discriminator no other run on the network is likely to be using,
/// and no other device this run starts shares the four bits a manual code
/// names, so tests running at once don't find each other's devices: each
/// takes the next of the short discriminators 1 to 14, from a place the
/// process id picks. Below 0x100 the short discriminator 0 is everyone's
/// default.
fn discriminator() -> u16 {
    static NEXT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
    let mut bytes = [0u8; 1];
    getrandom::fill(&mut bytes).expect("randomness");
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let short = 1 + (next.wrapping_add(std::process::id() as u16)) % 14;
    (short << 8) | u16::from(bytes[0])
}

/// A passcode Matter allows, at random, whose next is allowed too.
fn passcode() -> u32 {
    const FORBIDDEN: [u32; 12] = [
        0, 11_111_111, 22_222_222, 33_333_333, 44_444_444, 55_555_555, 66_666_666, 77_777_777,
        88_888_888, 99_999_999, 12_345_678, 87_654_321,
    ];
    loop {
        let mut bytes = [0u8; 4];
        getrandom::fill(&mut bytes).expect("randomness");
        let candidate = 1 + u32::from_le_bytes(bytes) % 99_999_997;
        if !FORBIDDEN.contains(&candidate) && !FORBIDDEN.contains(&(candidate + 1)) {
            return candidate;
        }
    }
}

/// The 11-digit manual code of `passcode` and `discriminator`'s top four
/// bits, its last digit Verhoeff's check digit (Matter 1.4, 5.1.4.1).
fn manual_code(passcode: u32, discriminator: u16) -> String {
    let short = u32::from(discriminator >> 8);
    let first = short >> 2;
    let middle = ((short & 0b11) << 14) | (passcode & 0x3FFF);
    let last = passcode >> 14;
    let body = format!("{first}{middle:05}{last:04}");
    const D: [[u8; 10]; 10] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        [1, 2, 3, 4, 0, 6, 7, 8, 9, 5],
        [2, 3, 4, 0, 1, 7, 8, 9, 5, 6],
        [3, 4, 0, 1, 2, 8, 9, 5, 6, 7],
        [4, 0, 1, 2, 3, 9, 5, 6, 7, 8],
        [5, 9, 8, 7, 6, 0, 4, 3, 2, 1],
        [6, 5, 9, 8, 7, 1, 0, 4, 3, 2],
        [7, 6, 5, 9, 8, 2, 1, 0, 4, 3],
        [8, 7, 6, 5, 9, 3, 2, 1, 0, 4],
        [9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
    ];
    const P: [[u8; 10]; 8] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        [1, 5, 7, 6, 2, 8, 3, 0, 9, 4],
        [5, 8, 0, 3, 7, 9, 6, 1, 4, 2],
        [8, 9, 1, 6, 0, 4, 3, 5, 2, 7],
        [9, 4, 5, 3, 1, 2, 6, 8, 7, 0],
        [4, 2, 8, 6, 5, 7, 3, 9, 0, 1],
        [2, 7, 9, 3, 8, 0, 6, 4, 1, 5],
        [7, 0, 4, 6, 9, 1, 3, 2, 5, 8],
    ];
    const INV: [u8; 10] = [0, 4, 3, 2, 1, 5, 6, 7, 8, 9];
    let mut check = 0u8;
    for (at, digit) in body.bytes().rev().enumerate() {
        check = D[usize::from(check)][usize::from(P[(at + 1) % 8][usize::from(digit - b'0')])];
    }
    format!("{body}{}", INV[usize::from(check)])
}

#[test]
fn a_manual_code_is_made_as_matter_reads_it() {
    // rs-matter's own example's: passcode 20202021, discriminator 3840.
    assert_eq!(manual_code(20_202_021, 3840), "34970112332");
    let parts =
        jadpo_std::matter::setup_code::parse(&manual_code(12_345_670, 0x9A0)).expect("it reads");
    assert_eq!(parts.passcode, 12_345_670);
}

// --- what the app emitted ---------------------------------------------------------

/// The outbox's events of type `Matter.<name>`, their payloads, once
/// `count` of them are there, within `within`.
pub(super) fn events(url: &str, name: &str, count: usize, within: Duration) -> Vec<Value> {
    let deadline = Instant::now() + within;
    loop {
        let rows = crate::deployable::rows(
            url,
            &format!(
                "SELECT payload::text FROM jadpo_outbox WHERE event LIKE '%Matter.{name}' ORDER BY emitted_at"
            ),
        );
        let payloads: Vec<Value> = rows
            .iter()
            .map(|row| serde_json::from_str(&row[0]).expect("a payload is JSON"))
            .collect();
        if payloads.len() >= count {
            return payloads;
        }
        if Instant::now() >= deadline {
            // Every Matter event kept, so a pairing that failed says why.
            let all = crate::deployable::rows(
                url,
                "SELECT event, payload::text FROM jadpo_outbox WHERE event LIKE '%Matter.%' ORDER BY emitted_at",
            );
            panic!(
                "{} `Matter.{name}` of {count} emitted in time: {all:?}",
                payloads.len()
            );
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The event among `events` whose `pairing` is `pairing`.
pub(super) fn of_pairing<'a>(events: &'a [Value], pairing: &str) -> &'a Value {
    events
        .iter()
        .find(|event| event["pairing"] == pairing)
        .unwrap_or_else(|| panic!("no event of pairing {pairing}: {events:?}"))
}

/// Each endpoint's device types, in order.
fn device_types(device: &Value) -> Vec<Vec<String>> {
    device["endpoints"]
        .as_array()
        .expect("endpoints")
        .iter()
        .map(|endpoint| {
            endpoint["device_types"]
                .as_array()
                .expect("device types")
                .iter()
                .map(|ty| ty.as_str().map_or_else(|| ty.to_string(), str::to_string))
                .collect()
        })
        .collect()
}

/// The features `cluster` has on the first endpoint that lists any.
fn features(device: &Value, cluster: &str) -> Vec<String> {
    device["endpoints"]
        .as_array()
        .expect("endpoints")
        .iter()
        .filter_map(|endpoint| endpoint["features"][cluster].as_array())
        .find(|features| !features.is_empty())
        .map(|features| {
            features
                .iter()
                .map(|feature| {
                    feature
                        .as_str()
                        .map_or_else(|| feature.to_string(), str::to_string)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Whether a device holds the one fabric, under the connection's label.
pub(super) fn labelled(fabrics: &[Value]) -> bool {
    fabrics.len() == 1 && fabrics[0]["label"] == "Jadpo tests"
}

fn has(devices: &[Vec<String>], wanted: &str) -> bool {
    devices
        .iter()
        .any(|types| types.iter().any(|ty| ty == wanted))
}

// --- the stand-in -----------------------------------------------------------------

/// With no fabric set, `jadpo dev`'s stand-in answers the calls as a
/// fabric with no devices: an empty list, `device_gone`, and a pairing that
/// fails `not_found`, and `jadpo matter devices` says there is no fabric.
#[test]
fn the_stand_in_answers_the_calls_as_a_fabric_with_no_devices() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("stand-in", false);
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let dev = Dev::start_on(&root, &url);
    let listed = dev.send("GET", "/devices", &[], "");
    assert_eq!(listed.status, 200, "{}\n{}", listed.text(), dev.log());
    assert_eq!(listed.json(), json!([]), "{}", listed.text());
    let missing = dev.send(
        "GET",
        "/devices/4c1e77a0-0000-4000-8000-000000000001",
        &[],
        "",
    );
    assert_eq!(missing.status, 404, "{}", missing.text());
    let gone = dev.send(
        "DELETE",
        "/devices/4c1e77a0-0000-4000-8000-000000000001",
        &[],
        "",
    );
    assert_eq!(gone.status, 404, "{}", gone.text());
    let started = dev.send(
        "POST",
        "/devices",
        &[("content-type", "application/json")],
        r#"{"code": "34970112332", "label": null}"#,
    );
    assert_eq!(started.status, 202, "{}", started.text());
    let pairing = started.json()["pairing"]
        .as_str()
        .expect("a pairing id")
        .to_string();
    let failed = events(&url, "PairingFailed", 1, Duration::from_secs(10));
    assert_eq!(
        failed,
        [json!({"pairing": pairing, "reason": "not_found"})],
        "{failed:?}"
    );
    // The code is in no event and no log.
    assert!(!dev.log().contains("34970112332"));
    let devices = jadpo(&root, &["matter", "devices"], false);
    assert_eq!(devices.code, 1, "{}", devices.stdout);
    assert!(
        devices.stderr.contains("matter.unavailable"),
        "{}",
        devices.stderr
    );
    assert!(
        devices.stderr.contains("has no fabric"),
        "{}",
        devices.stderr
    );
}

// --- pairing on jadpo dev ---------------------------------------------------------

/// Each of the virtual devices pairs from its code on `jadpo dev`, from
/// the manual digits or the QR code's text, and joins with its endpoints,
/// device types and features; a wrong code fails `wrong_code`; and each
/// is removed, holding the fabric no more.
#[test]
fn each_virtual_device_pairs_from_its_code_and_is_removed() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("pairs", true);
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let dev = holding(&root, &url);

    // A wrong code, and the device holding nothing after it.
    let plug = Device::start("plug", &[]);
    let wrong = plug.wrong_code();
    let started = pair(&dev, &wrong, None);
    let failed = events(&url, "PairingFailed", 1, Duration::from_secs(120));
    assert_eq!(
        *of_pairing(&failed, &started),
        json!({"pairing": started, "reason": "wrong_code"})
    );
    assert!(
        plug.fabrics_until(<[Value]>::is_empty, Duration::from_secs(5))
            .is_empty()
    );

    // The light through `jadpo matter pair`, at a terminal.
    let light = Device::start("light", &[]);
    let asked = jadpo(&root, &["matter", "pair", "--label", "Desk lamp"], true);
    let Some(Session::Matter(args)) = asked.session else {
        panic!("a pairing session: {}{}", asked.stdout, asked.stderr);
    };
    let paired =
        jadpo_cli::matter_devices::pair_with(&args, &light.manual_code(), &environment(&root));
    assert_eq!(paired.code, 0, "{}{}", paired.stdout, paired.stderr);
    assert!(
        paired
            .stderr
            .contains("Found the device on the network, discriminator "),
        "{}",
        paired.stderr
    );
    assert!(
        paired.stderr.contains("Verified its attestation"),
        "{}",
        paired.stderr
    );
    assert!(
        paired.stderr.contains("Issued its certificate, node 0x"),
        "{}",
        paired.stderr
    );
    assert!(
        paired
            .stderr
            .contains("Read its 1 endpoint, dimmable_light"),
        "{}",
        paired.stderr
    );
    assert!(
        paired.stdout.starts_with("paired: Desk lamp, "),
        "{}",
        paired.stdout
    );
    for shown in [&paired.stdout, &paired.stderr, &dev.log()] {
        assert!(!shown.contains(&light.manual_code()), "{shown}");
    }
    let added = events(&url, "DeviceAdded", 1, Duration::from_secs(10));
    let light_record = &added[0]["device"];
    assert_eq!(added[0]["pairing"], Value::Null, "{}", added[0]);
    assert_eq!(light_record["label"], "Desk lamp");
    assert_eq!(light_record["attestation"], "test");
    assert_eq!(light_record["vendor_id"], 0xFFF1);
    assert_eq!(device_types(light_record), [["dimmable_light"]]);
    assert_eq!(features(light_record, "on_off"), ["lighting"]);
    // Its label follows `CommissioningComplete`.
    light.fabrics_until(labelled, Duration::from_secs(10));

    // The rest through the app's own route, one of them by its QR code.
    let kinds = [
        "plug",
        "metering_plug",
        "thermostat",
        "radiator_valve",
        "sensor",
    ];
    let devices: Vec<Device> = kinds.iter().map(|kind| Device::start(kind, &[])).collect();
    let mut pairings = Vec::new();
    for (kind, device) in kinds.iter().zip(&devices) {
        let code = if *kind == "thermostat" {
            device.qr_code()
        } else {
            device.manual_code()
        };
        pairings.push(pair(&dev, &code, Some(kind)));
    }
    let added = events(
        &url,
        "DeviceAdded",
        1 + kinds.len(),
        Duration::from_secs(600),
    );
    let record = |at: usize| of_pairing(&added, &pairings[at])["device"].clone();
    let plug_record = record(0);
    assert_eq!(device_types(&plug_record), [["on_off_plug_in_unit"]]);
    assert_eq!(features(&plug_record, "on_off"), Vec::<String>::new());
    let metering = record(1);
    assert!(
        has(&device_types(&metering), "electrical_sensor"),
        "{metering}"
    );
    assert_eq!(
        features(&metering, "electrical_power_measurement"),
        ["alternating_current"]
    );
    assert_eq!(
        features(&metering, "electrical_energy_measurement"),
        ["imported_energy", "cumulative_energy"]
    );
    let thermostat = record(2);
    assert_eq!(device_types(&thermostat), [["thermostat"]]);
    assert_eq!(
        features(&thermostat, "thermostat"),
        ["heating", "cooling", "presets"]
    );
    let valve = record(3);
    assert!(has(&device_types(&valve), "power_source"), "{valve}");
    assert_eq!(features(&valve, "thermostat"), ["heating"]);
    assert_eq!(features(&valve, "power_source"), ["battery", "replaceable"]);
    let sensor = record(4);
    assert_eq!(
        device_types(&sensor),
        [vec!["temperature_sensor"], vec!["humidity_sensor"]]
    );
    for device in &devices {
        device.fabrics_until(labelled, Duration::from_secs(10));
    }

    // The app's own calls see them, newest first.
    let listed = dev.send("GET", "/devices", &[], "");
    assert_eq!(listed.status, 200, "{}", listed.text());
    let items = listed.json().as_array().cloned().expect("items");
    assert_eq!(items.len(), 1 + kinds.len());
    assert_eq!(items[0]["label"], "sensor");
    let light_id = light_record["id"].as_str().expect("an id").to_string();
    let got = dev.send("GET", &format!("/devices/{light_id}"), &[], "");
    assert_eq!(got.status, 200, "{}", got.text());
    assert_eq!(got.json()["label"], "Desk lamp");

    // `jadpo matter devices` and `devices show`.
    let shown = jadpo(&root, &["matter", "devices"], false);
    assert_eq!(shown.code, 0, "{}", shown.stderr);
    assert!(
        shown.stdout.contains("6 devices: 6 reachable"),
        "{}",
        shown.stdout
    );
    assert!(shown.stdout.contains("Desk lamp"), "{}", shown.stdout);
    let one = jadpo(&root, &["matter", "devices", "show", "Desk lamp"], false);
    assert_eq!(one.code, 0, "{}", one.stderr);
    assert!(one.stdout.contains("dimmable_light"), "{}", one.stdout);
    assert!(
        one.stdout.contains("on_off, level_control"),
        "{}",
        one.stdout
    );

    // Removal: through the app, then through `jadpo matter remove`.
    let removed = dev.send("DELETE", &format!("/devices/{light_id}"), &[], "");
    assert_eq!(removed.status, 200, "{}", removed.text());
    assert_eq!(removed.json(), json!({"reason": "removed"}));
    assert!(
        light
            .fabrics_until(<[Value]>::is_empty, Duration::from_secs(10))
            .is_empty()
    );
    let plug_short: String = plug_record["id"]
        .as_str()
        .expect("an id")
        .chars()
        .take(8)
        .collect();
    let gone = jadpo(&root, &["matter", "remove", &plug_short], false);
    assert_eq!(gone.code, 0, "{}{}", gone.stdout, gone.stderr);
    assert!(
        gone.stdout.starts_with("removed: plug, "),
        "{}",
        gone.stdout
    );
    assert!(
        devices[0]
            .fabrics_until(<[Value]>::is_empty, Duration::from_secs(10))
            .is_empty()
    );
    let removals = events(&url, "DeviceRemoved", 2, Duration::from_secs(10));
    assert_eq!(
        removals[0],
        json!({"device_id": light_id, "reason": "removed"})
    );

    // One that doesn't answer is kept, until it is forgotten.
    drop(devices.into_iter().nth(4));
    let sensor_id = sensor["id"].as_str().expect("an id").to_string();
    let away = jadpo(&root, &["matter", "remove", "sensor"], false);
    assert_eq!(away.code, 1, "{}", away.stdout);
    assert!(
        away.stderr.contains("matter.remove_unreachable"),
        "{}",
        away.stderr
    );
    let again = format!("`jadpo matter remove {} --forget`", &sensor_id[..8]);
    assert!(away.stderr.contains(&again), "{}", away.stderr);
    let forgotten = jadpo(
        &root,
        &["matter", "remove", "sensor", "--forget", "--yes"],
        false,
    );
    assert_eq!(
        forgotten.code, 0,
        "{}{}",
        forgotten.stdout, forgotten.stderr
    );
    assert!(
        forgotten.stdout.contains("forgotten"),
        "{}",
        forgotten.stdout
    );
    let removals = events(&url, "DeviceRemoved", 3, Duration::from_secs(10));
    assert_eq!(
        removals[2],
        json!({"device_id": sensor_id, "reason": "forgotten"})
    );
    // The metering plug, the thermostat and the valve are left.
    let rows = crate::deployable::rows(&url, "SELECT count(*) FROM jadpo_matter_devices");
    assert_eq!(rows, [["3"]]);
    // Each kept with what a later release's revocation lists are asked by.
    let rows = crate::deployable::rows(
        &url,
        "SELECT count(*) FROM jadpo_matter_devices WHERE attested_by->'device'->>'serial' <> '' AND attested_by->'intermediate'->>'issuer_key_id' <> ''",
    );
    assert_eq!(rows, [["3"]]);
}

/// `jadpo dev` on `root` and `url`, once it holds the fabric: until then
/// it waits as a standby and answers nothing but its health checks (area
/// 11, "Where it runs").
pub(super) fn holding(root: &Path, url: &str) -> Dev {
    let dev = Dev::start_on(root, url);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let ready = dev.send("GET", "/health/ready", &[], "");
        let fabric = ready.json()["integrations"]["home"]["fabric"].clone();
        if fabric == "held" {
            return dev;
        }
        assert!(
            Instant::now() < deadline,
            "the server didn't take the fabric: {fabric}\n{}",
            dev.log()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Starts pairing `code` through the app's route: the pairing's id.
pub(super) fn pair(dev: &Dev, code: &str, label: Option<&str>) -> String {
    let body = json!({"code": code, "label": label}).to_string();
    let started = dev.send(
        "POST",
        "/devices",
        &[("content-type", "application/json")],
        &body,
    );
    assert_eq!(started.status, 202, "{}\n{}", started.text(), dev.log());
    started.json()["pairing"]
        .as_str()
        .expect("a pairing id")
        .to_string()
}

/// A server stopped as it pairs a device leaves the device holding no
/// certificate of the fabric's, and the server that holds the fabric next
/// fails the pairing `interrupted` once its fail-safe has passed.
#[test]
fn a_server_stopped_mid_pairing_leaves_no_certificate_jadpo_doesnt_know() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("stopped", true);
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let dev = holding(&root, &url);
    // Deaf once it holds its certificate for longer than a server takes to
    // stop, which it does as soon as the device holds it; the device drops
    // the certificate when its fail-safe ends, a minute after it was armed.
    let light = Device::start("light", &["--deaf-after-pairing-ms", "10000"]);
    let pairing = pair(&dev, &light.qr_code(), Some("Hall"));
    light.fabrics_until(|fabrics| !fabrics.is_empty(), Duration::from_secs(90));
    drop(dev);
    assert!(
        light
            .fabrics_until(<[Value]>::is_empty, Duration::from_secs(90))
            .is_empty()
    );
    let again = holding(&root, &url);
    let failed = events(&url, "PairingFailed", 1, Duration::from_secs(90));
    assert_eq!(
        failed,
        [json!({"pairing": pairing, "reason": "interrupted"})]
    );
    let rows = crate::deployable::rows(
        &url,
        "SELECT (SELECT count(*) FROM jadpo_matter_devices), (SELECT count(*) FROM jadpo_matter_pairings)",
    );
    assert_eq!(rows, [["0", "0"]]);
    drop(again);
}

// --- compiled ---------------------------------------------------------------------

/// A controller of a fabric of its own, as another app runs.
fn other_controller() -> jadpo_matter::Controller {
    let now = jadpo_host_native::matter::now_unix();
    let (fabric, _root) = jadpo_matter::new_fabric(0xFFF1, now).expect("a fabric");
    jadpo_matter::Controller::start(jadpo_matter::Config {
        fabric,
        label: "Another app".to_string(),
        interface: None,
        test_devices: true,
        wifi: None,
        thread: None,
        bluetooth: jadpo_matter::Bluetooth::System,
        mesh: None,
        trust: jadpo_matter::TrustStore::built_in().expect("the trust store"),
    })
    .expect("the controller starts")
}

/// Pairs the device `code` opens with `controller`, as node `node_id`.
fn joins(controller: &jadpo_matter::Controller, code: &str, node_id: u64) {
    let parts = jadpo_std::matter::setup_code::parse(code).expect("the code reads");
    let discriminator = match parts.discriminator {
        jadpo_std::matter::setup_code::Discriminator::Long(long) => {
            jadpo_matter::Discriminator::Long(long)
        }
        jadpo_std::matter::setup_code::Discriminator::Short(short) => {
            jadpo_matter::Discriminator::Short(short)
        }
    };
    assert!(controller.pair(jadpo_matter::PairRequest {
        pairing: [0x51; 16],
        node_id,
        code: jadpo_matter::Code::new(parts.passcode, discriminator),
    }));
    let happenings = controller.happenings();
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        assert!(Instant::now() < deadline, "the pairing didn't end in time");
        match happenings.try_recv() {
            Some(jadpo_matter::Happening::Step { step, pairing, .. }) => {
                if step == jadpo_matter::Step::Completing {
                    controller.handle().keeps(pairing, true);
                }
            }
            Some(jadpo_matter::Happening::Paired { .. }) => return,
            Some(other) => panic!("expected the device to pair, got {other:?}"),
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Switches `controller`'s plug `node_id` on, and it says that it did.
fn switches(controller: &jadpo_matter::Controller, node_id: i64) {
    let on = jadpo_matter::Asking::Invoke {
        endpoint: 1,
        cluster: 0x0006,
        command: 1,
        fields: Vec::new(),
    };
    let answered = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(controller.ask(node_id, on, 20_000));
    assert_eq!(answered, jadpo_matter::Answered::Done);
}

/// Changes what is kept of the certificates of `url`'s device labelled
/// `label` to ones the release's test revocation list names, as a device
/// is once a later release's lists revoke it.
pub(super) fn revokes(url: &str, label: &str) {
    let store: Value =
        serde_json::from_str(include_str!("../../jadpo-matter/src/trust/test.json")).expect("JSON");
    let list = &store["revoked"][0];
    let revoked = json!({
        "issuer_key_id": list["authority_key_id"],
        "issuer": list["issuer"],
        "serial": list["serials"][0],
    });
    let changed = crate::deployable::rows(
        url,
        &format!(
            "UPDATE jadpo_matter_devices SET attested_by = jsonb_set(attested_by::jsonb, '{{device}}', '{revoked}'::jsonb) WHERE record->>'label' = '{label}' RETURNING node_id"
        ),
    );
    assert_eq!(changed.len(), 1, "a device labelled {label}");
}

/// A built native deployable holds the fabric and pairs a device, and its
/// second server, a standby, takes the fabric over within ten seconds of
/// the first stopping and answers `jadpo matter devices`.
#[test]
fn a_built_deployable_pairs_and_its_second_server_takes_the_fabric() {
    if !jadpo_test::live() {
        return;
    }
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-compiled/deployable/matter");
    write_project(&root);
    // A built deployable reads its store's address from a setting.
    write(
        &root,
        "app.jadpo",
        &APP.replacen(
            "driver: Driver.postgres\n",
            "driver: Driver.postgres\n            url: config.database_url\n",
            1,
        ),
    );
    write(
        &root,
        "config.jadpo",
        &CONFIG.replacen(
            "config {\n",
            "config {\n    /// The app's database.\n    database_url: PostgresUrl\n",
            1,
        ),
    );
    crate::deployable::migrated(&root);
    if local(&root, "HOME_FABRIC").is_none() {
        fs::create_dir_all(root.join("keys")).expect("keys");
        let _ = fs::remove_file(root.join("keys/root.pem"));
        let made = run(
            &[
                "matter".to_string(),
                "fabric".to_string(),
                "new".to_string(),
                "home_fabric".to_string(),
                "--root-key".to_string(),
                "keys/root.pem".to_string(),
            ],
            &crate::deployable::at(&root, &crate::deployable::shared_cache()),
        );
        assert_eq!(made.code, 0, "{}{}", made.stdout, made.stderr);
    }
    let setting = local(&root, "HOME_FABRIC").expect("a fabric");
    let built = run(
        &["records".to_string(), "update".to_string()],
        &crate::deployable::at(&root, &crate::deployable::shared_cache()),
    );
    assert_eq!(built.code, 0, "{}{}", built.stdout, built.stderr);
    let built = run(
        &["build".to_string(), "--json".to_string()],
        &crate::deployable::at(&root, &crate::deployable::shared_cache()),
    );
    assert_eq!(built.code, 0, "{}{}", built.stdout, built.stderr);
    let binary = root.join("build/target/app/app");
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let database = server.create_database("matter").expect("a database");
    crate::deployable::apply(&database, &crate::deployable::migrations(&root));
    let url = crate::deployable::as_url(&database);
    // A socket's path is short (104 bytes on a Mac), so the folder is the
    // system's temporary one, not the target's.
    let sockets = std::env::temp_dir().join(format!("jadpo-mt3-{}", std::process::id()));
    fs::create_dir_all(&sockets).expect("the sockets' folder");
    let sockets_text = sockets.to_string_lossy().to_string();
    let variables = [
        ("DATABASE_URL", url.as_str()),
        ("HOME_FABRIC", setting.as_str()),
        ("HOST", "127.0.0.1"),
        ("PORT", "0"),
        (
            jadpo_host_native::matter::FOLDER_VARIABLE,
            sockets_text.as_str(),
        ),
    ];
    let (mut first, first_lines) = crate::deployable::start(&binary, &variables);
    let started = crate::deployable::next(&first_lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let first_address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();
    // A rotation half-way through a deployable's servers: the first holds
    // the fabric with the keys it started with, and the second has the new.
    let rotated = run(
        &[
            "matter".to_string(),
            "fabric".to_string(),
            "rotate".to_string(),
            "home_fabric".to_string(),
            "--root-key".to_string(),
            "keys/root.pem".to_string(),
        ],
        &crate::deployable::at(&root, &crate::deployable::shared_cache()),
    );
    assert_eq!(rotated.code, 0, "{}{}", rotated.stdout, rotated.stderr);
    let after = local(&root, "HOME_FABRIC").expect("the rotated fabric");
    assert_ne!(after, setting);
    let second_variables = variables.map(|(name, value)| match name {
        "HOME_FABRIC" => (name, after.as_str()),
        _ => (name, value),
    });
    let (mut second, second_lines) = crate::deployable::start(&binary, &second_variables);
    // The first answers `jadpo matter`'s socket, so the second says so.
    let waiting = crate::deployable::next(&second_lines, 60);
    assert_eq!(waiting["event"], "matter.control_failed", "{waiting}");
    let started = crate::deployable::next(&second_lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let second_address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();
    let ready = |address: &str| {
        let (status, body) = crate::deployable::exchange(address, "GET", "/health/ready", "");
        let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        (status, body["integrations"]["home"]["fabric"].clone())
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    while ready(&first_address).0 != 200 {
        assert!(
            Instant::now() < deadline,
            "the first server didn't take the fabric"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(ready(&second_address), (503, json!("standby")));

    // The first pairs a plug through the app's route.
    let plug = Device::start("plug", &[]);
    let body = json!({"code": plug.manual_code(), "label": "Kettle"}).to_string();
    let (status, pairing) = crate::deployable::exchange(&first_address, "POST", "/devices", &body);
    assert_eq!(status, 202, "{pairing}");
    let pairing: Value = serde_json::from_str(&pairing).expect("a pairing id");
    let added = events(&url, "DeviceAdded", 1, Duration::from_secs(120));
    assert_eq!(added[0]["pairing"], pairing["pairing"]);
    assert_eq!(device_types(&added[0]["device"]), [["on_off_plug_in_unit"]]);
    plug.fabrics_until(|fabrics| fabrics.len() == 1, Duration::from_secs(5));

    // And another, which the lists the second server has revoke.
    let other_plug = Device::start("plug", &[]);
    let body = json!({"code": other_plug.manual_code(), "label": "Toaster"}).to_string();
    let (status, pairing) = crate::deployable::exchange(&first_address, "POST", "/devices", &body);
    assert_eq!(status, 202, "{pairing}");
    events(&url, "DeviceAdded", 2, Duration::from_secs(120));
    revokes(&url, "Toaster");

    let stopped = Instant::now();
    let killed = Command::new("kill")
        .args(["-TERM", &first.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(killed.success());
    assert_eq!(crate::deployable::ended(&mut first, 30), Some(0));
    while ready(&second_address).0 != 200 {
        assert!(
            stopped.elapsed() < Duration::from_secs(10),
            "the second server didn't take the fabric within ten seconds"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    // It opens the socket the first answered once that one has stopped.
    let asked = Instant::now();
    let shown = loop {
        let shown = run(
            &[
                "matter".to_string(),
                "devices".to_string(),
                "--deployable".to_string(),
                "app".to_string(),
            ],
            &crate::deployable::at(&root, &crate::deployable::shared_cache())
                .with_var(jadpo_host_native::matter::FOLDER_VARIABLE, &sockets_text),
        );
        if shown.code == 0 || asked.elapsed() > Duration::from_secs(5) {
            break shown;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(shown.code, 0, "{}{}", shown.stdout, shown.stderr);
    assert!(shown.stdout.contains("Kettle"), "{}", shown.stdout);
    // It marked the one and said so, before it served.
    assert!(shown.stdout.contains("revoked"), "{}", shown.stdout);
    let told: Vec<Value> = second_lines
        .try_iter()
        .filter(|line| line["event"] == "matter.device_revoked")
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");

    // With its new certificate the second has the plug open its window for
    // another controller, which commands it; then the plug leaves the
    // deployable's fabric and stays on the other's.
    let asked = |args: &[&str]| {
        let mut args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        args.extend(["--deployable".to_string(), "app".to_string()]);
        run(
            &args,
            &crate::deployable::at(&root, &crate::deployable::shared_cache())
                .with_var(jadpo_host_native::matter::FOLDER_VARIABLE, &sockets_text),
        )
    };
    let shared = asked(&["matter", "share", "Toaster"]);
    assert_eq!(shared.code, 1, "{}{}", shared.stdout, shared.stderr);
    assert!(shared.stderr.contains("is revoked"), "{}", shared.stderr);
    let shared = asked(&["matter", "share", "Kettle", "--json"]);
    assert_eq!(shared.code, 0, "{}{}", shared.stdout, shared.stderr);
    let shared: Value = serde_json::from_str(&shared.stdout).expect("JSON");
    let code = shared["data"]["shared"]["code"].as_str().expect("a code");
    let other = other_controller();
    joins(&other, code, 0x51);
    plug.fabrics_until(|fabrics| fabrics.len() == 2, Duration::from_secs(10));
    switches(&other, 0x51);
    let removed = asked(&["matter", "remove", "Kettle"]);
    assert_eq!(removed.code, 0, "{}{}", removed.stdout, removed.stderr);
    plug.fabrics_until(|fabrics| fabrics.len() == 1, Duration::from_secs(10));
    switches(&other, 0x51);
    drop(other);
    let killed = Command::new("kill")
        .args(["-TERM", &second.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(killed.success());
    assert_eq!(crate::deployable::ended(&mut second, 30), Some(0));

    // The next server to take the fabric has the mark, and says no more.
    let (mut third, third_lines) = crate::deployable::start(&binary, &second_variables);
    let started = crate::deployable::next(&third_lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let third_address = started["address"].as_str().expect("its address");
    let deadline = Instant::now() + Duration::from_secs(20);
    while ready(third_address).0 != 200 {
        assert!(
            Instant::now() < deadline,
            "the third didn't take the fabric"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let shown = asked(&["matter", "devices", "show", "Toaster"]);
    assert_eq!(shown.code, 0, "{}{}", shown.stdout, shown.stderr);
    assert!(shown.stdout.contains("revoked"), "{}", shown.stdout);
    let told: Vec<Value> = third_lines
        .try_iter()
        .filter(|line| line["event"] == "matter.device_revoked")
        .collect();
    assert!(told.is_empty(), "{told:?}");
    let killed = Command::new("kill")
        .args(["-TERM", &third.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(killed.success());
    assert_eq!(crate::deployable::ended(&mut third, 30), Some(0));
    let _ = fs::remove_dir_all(&sockets);
}
