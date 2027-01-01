//! Pairing and removing devices (area 11, "Pairing Matter devices" and
//! "How the Matter controller works"; chunk MT3), against the virtual
//! devices in `examples/virtual_device.rs`, each a process of its own on
//! this machine's network, found by mDNS as a device in the house is.
//!
//! Each device pairs from the manual code it prints, read as the runtime
//! reads a `Matter.SetupCode`, and joins with its endpoints, device types
//! and features; a wrong code fails `wrong_code`; a test device is refused
//! without `test_devices: true`; a removed device no longer holds the
//! fabric; and a controller stopped mid-pairing leaves the device holding
//! no certificate of the fabric's.

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use jadpo_matter::controller::{Refusal, Step};
use jadpo_matter::{
    Bluetooth, Code, Config, Controller, DeviceReport, Discriminator, Fabric, Happening,
    PairRequest, Removal, ThreadDataset, TrustStore, Wifi, new_fabric,
};
use serde_json::Value;

pub(crate) const TEST_VENDOR: u16 = 0xFFF1;

/// A virtual device, stopped when dropped.
pub(crate) struct Device {
    child: Child,
    short: usize,
    stdin: Option<ChildStdin>,
    lines: mpsc::Receiver<Value>,
    ready: Value,
}

impl Device {
    pub(crate) fn start(kind: &str, extra: &[&str]) -> Device {
        let short = hold(None);
        Device::spawn(kind, discriminator(short), short, extra)
    }

    /// A device of `kind` advertising `discriminator`, another's.
    pub(crate) fn start_at(kind: &str, discriminator: u16, extra: &[&str]) -> Device {
        let short = hold(Some(usize::from(discriminator >> 8)));
        Device::spawn(kind, discriminator, short, extra)
    }

    fn spawn(kind: &str, discriminator: u16, short: usize, extra: &[&str]) -> Device {
        let path = examples_dir().join(format!("virtual_device{}", std::env::consts::EXE_SUFFIX));
        // A manual code names four bits of the discriminator, so the
        // devices of tests running beside each other differ by passcode.
        let mut child = Command::new(&path)
            .args(["--device", kind, "--port", "0", "--discriminator"])
            .arg(discriminator.to_string())
            .arg("--passcode")
            .arg(passcode().to_string())
            .args(extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap_or_else(|error| panic!("{} starts: {error}", path.display()));
        let stdin = child.stdin.take();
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
            short,
            stdin,
            lines,
            ready,
        }
    }

    /// Whether it still runs: one that failed has stopped.
    pub(crate) fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Sends it `command` on stdin and waits for the line saying it took
    /// it, the one with `answer` in it.
    pub(crate) fn tell(&mut self, command: &str, answer: &str) -> Value {
        let stdin = self.stdin.as_mut().expect("its stdin");
        writeln!(stdin, "{command}").expect("it reads its stdin");
        stdin.flush().expect("its stdin flushes");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) if !line[answer].is_null() => return line,
                Ok(_) => {}
                Err(_) => panic!("the device didn't take `{command}`"),
            }
        }
    }

    /// The next line it prints with `name` in it, or `None` after `within`.
    pub(crate) fn said(&self, name: &str, within: Duration) -> Option<Value> {
        let deadline = Instant::now() + within;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) if !line[name].is_null() => return Some(line[name].clone()),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    }

    /// The most tries one controller made to pair with it, of those it said
    /// since it was last asked for them. Another test's controller may find
    /// it by a code whose discriminator Jadpo drew ([`hold`] can't keep that
    /// one apart), and is counted on its own.
    pub(crate) fn asked(&self) -> u64 {
        let mut asked = 0;
        while let Some(count) = self.said("asked", Duration::from_secs(1)) {
            asked = asked.max(count.as_u64().expect("a count"));
        }
        asked
    }

    /// The port it answers at.
    #[cfg(target_os = "macos")]
    pub(crate) fn port(&self) -> u16 {
        let port = self.ready["port"].as_u64().expect("its port");
        u16::try_from(port).expect("a port")
    }

    /// What it said of itself as it started.
    pub(crate) fn ready(&self, name: &str) -> &Value {
        &self.ready[name]
    }

    /// Where a device started with `--bluetooth rig` is found.
    pub(crate) fn bluetooth(&self) -> std::net::SocketAddr {
        self.ready["bluetooth"]
            .as_str()
            .and_then(|at| at.parse().ok())
            .expect("its Bluetooth's address")
    }

    /// The code its QR code holds, read as `Matter.SetupCode` is. It names
    /// the whole discriminator, so no other run's device on the network is
    /// likely to be tried with it.
    pub(crate) fn code(&self) -> Code {
        self.read("qr_code")
    }

    /// Its manual code, which names four bits of the discriminator.
    pub(crate) fn manual_code(&self) -> Code {
        self.read("manual_code")
    }

    fn read(&self, name: &str) -> Code {
        let text = self.ready[name].as_str().expect("its code");
        let parts = jadpo_std::matter::setup_code::parse(text).expect("the device's code reads");
        let discriminator = match parts.discriminator {
            jadpo_std::matter::setup_code::Discriminator::Long(long) => Discriminator::Long(long),
            jadpo_std::matter::setup_code::Discriminator::Short(short) => {
                Discriminator::Short(short)
            }
        };
        Code::new(parts.passcode, discriminator)
    }

    /// A code that finds it, and whose passcode isn't its own.
    pub(crate) fn wrong_code(&self) -> Code {
        let passcode =
            u32::try_from(self.ready["passcode"].as_u64().expect("its passcode")).expect("27 bits");
        Code::new(passcode + 1, self.code().discriminator())
    }

    pub(crate) fn discriminator(&self) -> u16 {
        u16::try_from(
            self.ready["discriminator"]
                .as_u64()
                .expect("a discriminator"),
        )
        .expect("twelve bits")
    }

    /// The fabrics it holds once they settle to what `wanted` accepts.
    pub(crate) fn fabrics_until(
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
        drop(self.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
        HELD.lock().expect("the held discriminators")[self.short] -= 1;
    }
}

/// How many of this run's devices hold each short discriminator, 1 to 14,
/// the four bits a manual code names.
static HELD: std::sync::Mutex<[u32; 15]> = std::sync::Mutex::new([0; 15]);

/// Holds a short discriminator for a device: `shared`, another device's, or
/// one no device of this run holds, so tests running at once don't find
/// each other's devices. Free ones are taken in turn from a place the
/// process id picks, so runs beside each other differ too; below 0x100 the
/// short discriminator 0 is everyone's default, and 15 is for a device no
/// one advertises.
fn hold(shared: Option<usize>) -> usize {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        {
            let mut held = HELD.lock().expect("the held discriminators");
            if let Some(short) = shared {
                held[short] += 1;
                return short;
            }
            for _ in 0..14 {
                let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let short = 1 + (next + std::process::id() as usize) % 14;
                if held[short] == 0 {
                    held[short] = 1;
                    return short;
                }
            }
        }
        assert!(Instant::now() < deadline, "no discriminator came free");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A discriminator whose short form is `short`, the rest at random, so
/// another run on the network is unlikely to be using it.
fn discriminator(short: usize) -> u16 {
    let mut bytes = [0u8; 1];
    getrandom::fill(&mut bytes).expect("randomness");
    (u16::try_from(short).expect("four bits") << 8) | u16::from(bytes[0])
}

/// A passcode Matter allows, at random.
fn passcode() -> u32 {
    const FORBIDDEN: [u32; 12] = [
        0, 11_111_111, 22_222_222, 33_333_333, 44_444_444, 55_555_555, 66_666_666, 77_777_777,
        88_888_888, 99_999_999, 12_345_678, 87_654_321,
    ];
    loop {
        let mut bytes = [0u8; 4];
        getrandom::fill(&mut bytes).expect("randomness");
        // One under the largest, so the wrong code's one more is allowed too.
        let candidate = 1 + u32::from_le_bytes(bytes) % 99_999_997;
        if !FORBIDDEN.contains(&candidate) && !FORBIDDEN.contains(&(candidate + 1)) {
            return candidate;
        }
    }
}

fn examples_dir() -> std::path::PathBuf {
    let exe = std::env::current_exe().expect("the test binary's path");
    // target/<profile>/deps/integration-…
    exe.parent()
        .and_then(|deps| deps.parent())
        .expect("the profile folder")
        .join("examples")
}

pub(crate) fn controller(test_devices: bool) -> Controller {
    controller_over(test_devices, None, None, Bluetooth::System)
}

/// A controller that gives devices out of their box `wifi` and `thread`,
/// and finds them over `bluetooth`.
pub(crate) fn controller_over(
    test_devices: bool,
    wifi: Option<Wifi>,
    thread: Option<ThreadDataset>,
    bluetooth: Bluetooth,
) -> Controller {
    let (fabric, _root) =
        new_fabric(TEST_VENDOR, jadpo_matter::controller::now_unix()).expect("a fabric");
    started(fabric, None, test_devices, wifi, thread, bluetooth)
}

/// A controller of `fabric`, which takes test devices.
pub(crate) fn controller_of(fabric: Fabric, bluetooth: Bluetooth) -> Controller {
    started(fabric, None, true, None, None, bluetooth)
}

fn started(
    fabric: Fabric,
    interface: Option<&str>,
    test_devices: bool,
    wifi: Option<Wifi>,
    thread: Option<ThreadDataset>,
    bluetooth: Bluetooth,
) -> Controller {
    Controller::start(Config {
        fabric,
        label: "Jadpo tests".to_string(),
        interface: interface.map(str::to_string),
        test_devices,
        wifi,
        thread,
        bluetooth,
        mesh: None,
        trust: TrustStore::built_in().expect("the trust store"),
    })
    .expect("the controller starts")
}

pub(crate) fn request(node_id: u64, code: Code) -> PairRequest {
    let mut pairing = [0u8; 16];
    getrandom::fill(&mut pairing).expect("randomness");
    PairRequest {
        pairing,
        node_id,
        code,
    }
}

/// Every happening up to the pairing's end, or panics after `within`. As
/// the runtime does, it says that the pairing is kept before it completes.
#[track_caller]
pub(crate) fn ended(controller: &Controller, within: Duration) -> (Vec<Step>, Happening) {
    let happenings = controller.happenings();
    let mut steps = Vec::new();
    let deadline = Instant::now() + within;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let next =
            futures_lite::future::block_on(futures_lite::future::or(happenings.recv(), async {
                async_io::Timer::after(left).await;
                None
            }));
        match next {
            Some(Happening::Step { step, pairing, .. }) => {
                steps.push(step);
                if step == Step::Completing {
                    controller.handle().keeps(pairing, true);
                }
            }
            Some(other) => return (steps, other),
            None => panic!("the pairing didn't end within {within:?}; steps {steps:?}"),
        }
    }
}

#[track_caller]
pub(crate) fn paired(controller: &Controller, device: &Device, node_id: u64) -> DeviceReport {
    paired_by(controller, device.code(), node_id)
}

/// The device `code` opens, paired as node `node_id`.
#[track_caller]
pub(crate) fn paired_by(controller: &Controller, code: Code, node_id: u64) -> DeviceReport {
    assert!(controller.pair(request(node_id, code)));
    // Longer than the two minutes a pairing looks for its device, so that one
    // that doesn't find it says why.
    match ended(controller, Duration::from_secs(180)) {
        (
            steps,
            Happening::Paired {
                report,
                node_id: joined,
                certificate,
                ..
            },
        ) => {
            assert_eq!(joined, node_id);
            assert_eq!(
                steps,
                [
                    Step::Finding,
                    Step::Opening,
                    Step::Attesting,
                    Step::Issuing,
                    Step::Reading,
                    Step::Completing
                ]
            );
            assert!(!certificate.is_empty());
            *report
        }
        (_, other) => panic!("expected the device to pair, got {other:?}"),
    }
}

pub(crate) fn has_node(node_id: u64) -> impl Fn(&[Value]) -> bool {
    move |fabrics| {
        fabrics
            .iter()
            .any(|fabric| fabric["node_id"] == format!("{node_id:016X}"))
    }
}

fn endpoint(report: &DeviceReport, number: u16) -> &jadpo_matter::EndpointReport {
    report
        .description
        .endpoints
        .iter()
        .find(|endpoint| endpoint.number == number)
        .unwrap_or_else(|| panic!("endpoint {number} in {report:?}"))
}

fn feature(endpoint: &jadpo_matter::EndpointReport, cluster: u32) -> u32 {
    endpoint
        .features
        .iter()
        .find(|(id, _)| *id == cluster)
        .map(|(_, map)| *map)
        .unwrap_or_else(|| panic!("cluster {cluster:#06x}'s features in {endpoint:?}"))
}

#[test]
fn each_virtual_device_pairs_from_its_code_with_its_endpoints() {
    let controller = controller(true);
    let mut node_id = 0x10;
    for kind in [
        "light",
        "plug",
        "metering_plug",
        "thermostat",
        "radiator_valve",
        "sensor",
        "presence_sensor",
    ] {
        let device = Device::start(kind, &[]);
        node_id += 1;
        let report = paired(&controller, &device, node_id);
        assert_eq!(report.vendor_id, TEST_VENDOR, "{kind}");
        assert_eq!(
            report.description.vendor_name.as_deref(),
            Some("Jadpo test rig"),
            "{kind}"
        );
        assert_eq!(
            report.description.serial_number.as_deref(),
            Some(format!("JADPO-{:04}", device.discriminator()).as_str()),
            "{kind}"
        );
        assert_eq!(
            report.attestation,
            jadpo_matter::Attestation::Test,
            "{kind}"
        );
        let first = endpoint(&report, 1);
        match kind {
            "light" => {
                assert_eq!(first.device_types, [0x0101], "dimmable_light");
                assert!(first.clusters.contains(&0x0006) && first.clusters.contains(&0x0008));
                assert_eq!(feature(first, 0x0006) & 1, 1, "on_off's lighting feature");
            }
            "plug" => {
                assert_eq!(first.device_types, [0x010A], "on_off_plug_in_unit");
                assert_eq!(feature(first, 0x0006), 0);
            }
            "metering_plug" => {
                assert!(first.device_types.contains(&0x010A));
                assert!(first.device_types.contains(&0x0510), "electrical_sensor");
                for cluster in [0x0006, 0x009C, 0x0090, 0x0091] {
                    assert!(first.clusters.contains(&cluster), "{cluster:#06x}");
                }
            }
            "thermostat" => {
                assert_eq!(first.device_types, [0x0301]);
                assert_eq!(feature(first, 0x0201) & 0b11, 0b11, "heating and cooling");
            }
            "radiator_valve" => {
                assert!(first.device_types.contains(&0x0301), "thermostat");
                assert!(first.device_types.contains(&0x0011), "power_source");
                assert_eq!(feature(first, 0x0201) & 0b11, 0b01, "heating alone");
                assert!(first.clusters.contains(&0x002F), "its battery");
            }
            "sensor" => {
                assert_eq!(first.device_types, [0x0302], "temperature_sensor");
                assert_eq!(
                    endpoint(&report, 2).device_types,
                    [0x0307],
                    "humidity_sensor"
                );
            }
            "presence_sensor" => {
                assert_eq!(first.device_types, [0x0107], "occupancy_sensor");
                assert_eq!(feature(first, 0x0406), 0x20, "by radar");
                assert_eq!(feature(first, 0x0080), 0x08, "sensitivity levels");
                let light = endpoint(&report, 2);
                assert_eq!(light.device_types, [0x0106], "light_sensor");
                assert!(light.clusters.contains(&0x0400));
            }
            _ => unreachable!(),
        }
        // Its label follows CommissioningComplete.
        let fabrics = device.fabrics_until(
            |fabrics| {
                has_node(node_id)(fabrics)
                    && fabrics
                        .iter()
                        .all(|fabric| fabric["label"] == "Jadpo tests")
            },
            Duration::from_secs(10),
        );
        assert_eq!(
            fabrics.len(),
            1,
            "{kind}: Jadpo's fabric alone, {fabrics:?}"
        );
    }
}

#[test]
fn a_wrong_code_fails_wrong_code_and_leaves_the_device_as_it_was() {
    let controller = controller(true);
    let device = Device::start("plug", &[]);
    let right = device.code();
    let passcode =
        u32::try_from(device.ready["passcode"].as_u64().expect("its passcode")).expect("27 bits");
    let wrong = Code::new(passcode + 1, right.discriminator());
    assert!(controller.pair(request(2, wrong)));
    match ended(&controller, Duration::from_secs(90)) {
        (
            _,
            Happening::Failed {
                refusal,
                detail,
                holds,
                ..
            },
        ) => {
            assert_eq!(refusal, Refusal::WrongCode, "{detail}");
            assert!(!holds);
            assert!(
                !detail.contains(&passcode.to_string())
                    && !detail.contains(&(passcode + 1).to_string()),
                "{detail}"
            );
        }
        (_, other) => panic!("expected wrong_code, got {other:?}"),
    }
    // Asked once, since a device closes its window after 20 failed tries.
    assert_eq!(device.asked(), 1);
    // The device still pairs from its own code.
    paired(&controller, &device, 3);
}

/// A device that is busy, or ends the pairing before the passcode is tried,
/// has said nothing of the code, and is asked again.
#[test]
fn a_device_that_hasnt_tried_the_passcode_is_asked_again_and_pairs() {
    let controller = controller(true);
    for (node_id, untried) in [(4, "--busy"), (5, "--cuts-short")] {
        let device = Device::start("plug", &[untried, "2"]);
        paired(&controller, &device, node_id);
        assert_eq!(device.asked(), 3, "{untried}");
    }
}

/// One that never gets as far as the passcode fails for that, and soon.
#[test]
fn a_device_that_always_ends_the_pairing_first_fails_refused() {
    let controller = controller(true);
    let device = Device::start("plug", &["--cuts-short", "1000"]);
    assert!(controller.pair(request(6, device.code())));
    match ended(&controller, Duration::from_secs(120)) {
        (
            _,
            Happening::Failed {
                refusal, detail, ..
            },
        ) => {
            assert_eq!(refusal, Refusal::Refused, "{detail}");
            assert!(detail.contains("other than the passcode"), "{detail}");
        }
        (_, other) => panic!("expected refused, got {other:?}"),
    }
    assert_eq!(device.asked(), 3);
}

#[test]
fn a_test_device_is_refused_without_test_devices() {
    let controller = controller(false);
    let device = Device::start("plug", &[]);
    assert!(controller.pair(request(2, device.code())));
    match ended(&controller, Duration::from_secs(90)) {
        (_, Happening::Failed { refusal, holds, .. }) => {
            assert_eq!(refusal, Refusal::TestDevice);
            assert!(!holds);
        }
        (_, other) => panic!("expected test_device, got {other:?}"),
    }
    let fabrics = device.fabrics_until(<[Value]>::is_empty, Duration::from_secs(5));
    assert!(fabrics.is_empty());
}

#[test]
fn a_device_no_one_advertises_is_not_found() {
    let controller = controller(true);
    let code = Code::new(20_202_021, Discriminator::Long(0xFFE));
    assert!(controller.pair(request(2, code)));
    match ended(&controller, Duration::from_secs(90)) {
        (_, Happening::Failed { refusal, .. }) => assert_eq!(refusal, Refusal::NotFound),
        (_, other) => panic!("expected not_found, got {other:?}"),
    }
}

/// A manual code names four bits of the discriminator, so another device
/// advertising the same ones, whose passcode the code doesn't open, is
/// passed over for the one it does.
#[test]
fn a_device_sharing_its_discriminator_with_another_still_pairs() {
    let controller = controller(true);
    let other = Device::start("plug", &[]);
    let meant = Device::start_at("plug", other.discriminator(), &[]);
    paired_by(&controller, meant.manual_code(), 11);
    meant.fabrics_until(has_node(11), Duration::from_secs(10));
    // The other is untouched, and pairs from its own code.
    paired_by(&controller, other.manual_code(), 12);
    other.fabrics_until(has_node(12), Duration::from_secs(10));
}

/// So are those that don't answer, though they were the only ones there when
/// the pairing began. Each has several addresses, and costs a try at one of
/// them before the next search: all of them at every address would take a
/// pairing's two minutes.
#[test]
fn devices_that_dont_answer_are_passed_over() {
    let controller = controller(true);
    let silent = Device::start("plug", &["--silent"]);
    let _another = Device::start_at("plug", silent.discriminator(), &["--silent"]);
    let passcode = passcode();
    let short = Discriminator::Short((silent.discriminator() >> 8) as u8);
    let began = Instant::now();
    assert!(controller.pair(request(13, Code::new(passcode, short))));
    // The device meant starts only once another is being tried, so that they
    // aren't found together.
    let happenings = controller.happenings();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        match happenings.try_recv() {
            Some(Happening::Step {
                step: Step::Opening,
                ..
            }) => break,
            Some(Happening::Step { .. } | Happening::Trouble { .. }) => {}
            Some(other) => panic!("expected a silent device to be tried, got {other:?}"),
            None => std::thread::sleep(Duration::from_millis(50)),
        }
        assert!(Instant::now() < deadline, "no silent device was found");
    }
    let passcode = passcode.to_string();
    let meant = Device::start_at(
        "plug",
        silent.discriminator(),
        &["--passcode", passcode.as_str()],
    );
    match ended(&controller, Duration::from_secs(120)) {
        (_, Happening::Paired { node_id, .. }) => assert_eq!(node_id, 13),
        (_, other) => panic!("expected the device to pair, got {other:?}"),
    }
    assert!(
        began.elapsed() < Duration::from_secs(60),
        "{:?}",
        began.elapsed()
    );
    meant.fabrics_until(has_node(13), Duration::from_secs(10));
}

/// The passcode is wrong whatever another device that shares the
/// discriminator, found afterwards, does.
#[test]
fn a_wrong_code_is_the_reason_though_another_device_then_doesnt_answer() {
    let controller = controller(true);
    let device = Device::start("plug", &[]);
    assert!(controller.pair(request(2, device.wrong_code())));
    // The other starts only once the device is asked, so that they aren't
    // found together.
    let asked = device.said("asked", Duration::from_secs(60));
    assert!(asked.is_some(), "the device was never asked");
    let _silent = Device::start_at("plug", device.discriminator(), &["--silent"]);
    match ended(&controller, Duration::from_secs(120)) {
        (
            _,
            Happening::Failed {
                refusal, detail, ..
            },
        ) => {
            assert_eq!(refusal, Refusal::WrongCode, "{detail}");
        }
        (_, other) => panic!("expected wrong_code, got {other:?}"),
    }
}

/// With no other to find, that it didn't answer is the reason given.
#[test]
fn a_device_that_doesnt_answer_fails_timed_out() {
    let controller = controller(true);
    let silent = Device::start("plug", &["--silent"]);
    assert!(controller.pair(request(2, silent.code())));
    match ended(&controller, Duration::from_secs(120)) {
        (steps, Happening::Failed { refusal, .. }) => {
            assert_eq!(refusal, Refusal::TimedOut);
            assert_eq!(steps, [Step::Finding, Step::Opening]);
        }
        (_, other) => panic!("expected timed_out, got {other:?}"),
    }
}

#[test]
fn a_removed_device_holds_the_fabric_no_more() {
    let controller = controller(true);
    let device = Device::start("plug", &[]);
    paired(&controller, &device, 7);
    device.fabrics_until(has_node(7), Duration::from_secs(10));
    let removal = futures_lite::future::block_on(controller.remove(7));
    assert_eq!(removal, Removal::Removed);
    device.fabrics_until(<[Value]>::is_empty, Duration::from_secs(10));
    // Asked again, the device has left.
    let again = futures_lite::future::block_on(controller.remove(7));
    assert_ne!(again, Removal::Removed);
}

#[test]
fn a_controller_stopped_mid_pairing_leaves_the_device_without_its_certificate() {
    let mut controller = controller(true);
    // Deaf for a while once it holds its certificate, so the controller,
    // stopped as soon as it does, can't finish first; then it hears the
    // controller's disarm, which MRP sends again for longer than that.
    let device = Device::start("light", &["--deaf-after-pairing-ms", "1500"]);
    assert!(controller.pair(request(5, device.code())));
    let happenings = controller.happenings();
    // The device holds its certificate, pending, now.
    device.fabrics_until(has_node(5), Duration::from_secs(90));
    controller.stop();
    // The steps it reported before it stopped, then how it ended.
    let failed = loop {
        match happenings.try_recv() {
            Some(Happening::Step { .. }) => {}
            other => break other,
        }
    };
    assert!(
        matches!(
            failed,
            Some(Happening::Failed {
                refusal: Refusal::Interrupted,
                holds: false,
                ..
            })
        ),
        "{failed:?}"
    );
    device.fabrics_until(<[Value]>::is_empty, Duration::from_secs(10));
}

/// A device pairs and is reached again by the interface `interface:` names.
#[test]
fn a_device_is_reached_by_the_interface_named() {
    let (fabric, _root) =
        new_fabric(TEST_VENDOR, jadpo_matter::controller::now_unix()).expect("a fabric");
    let named = jadpo_matter::mdns::interfaces(None)
        .expect("an interface")
        .remove(0)
        .name;
    let on = || {
        let bluetooth = Bluetooth::Rig(Vec::new());
        started(fabric.clone(), Some(&named), true, None, None, bluetooth)
    };
    let device = Device::start("plug", &[]);
    let mut first = on();
    paired(&first, &device, 0x51);
    first.stop();

    // This one opens a session of its own.
    let again = on();
    let asking = jadpo_matter::Asking::Invoke {
        endpoint: 1,
        cluster: 0x0006,
        command: 1,
        fields: Vec::new(),
    };
    let answered = futures_lite::future::block_on(again.ask(0x51, asking, 10_000));
    assert_eq!(answered, jadpo_matter::Answered::Done);
}
