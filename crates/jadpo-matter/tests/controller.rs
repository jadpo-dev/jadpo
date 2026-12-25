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

use std::io::{BufRead as _, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use jadpo_matter::controller::{Refusal, Step};
use jadpo_matter::{
    Code, Config, Controller, DeviceReport, Discriminator, Happening, PairRequest, Removal,
    TrustStore, new_fabric,
};
use serde_json::Value;

const TEST_VENDOR: u16 = 0xFFF1;

/// A virtual device, stopped when dropped.
struct Device {
    child: Child,
    lines: mpsc::Receiver<Value>,
    ready: Value,
}

impl Device {
    fn start(kind: &str, extra: &[&str]) -> Device {
        Device::start_at(kind, discriminator(), extra)
    }

    /// A device of `kind` advertising `discriminator`.
    fn start_at(kind: &str, discriminator: u16, extra: &[&str]) -> Device {
        let path = examples_dir().join(format!("virtual_device{}", std::env::consts::EXE_SUFFIX));
        // A manual code names four bits of the discriminator, so the
        // devices of tests running beside each other differ by passcode.
        let mut child = Command::new(&path)
            .args(["--device", kind, "--port", "0", "--discriminator"])
            .arg(discriminator.to_string())
            .arg("--passcode")
            .arg(passcode().to_string())
            .args(extra)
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
        }
    }

    /// Its pairing code, read as `Matter.SetupCode` is.
    fn code(&self) -> Code {
        let text = self.ready["manual_code"].as_str().expect("a manual code");
        let parts = jadpo_std::matter::setup_code::parse(text).expect("the device's code reads");
        let discriminator = match parts.discriminator {
            jadpo_std::matter::setup_code::Discriminator::Long(long) => Discriminator::Long(long),
            jadpo_std::matter::setup_code::Discriminator::Short(short) => {
                Discriminator::Short(short)
            }
        };
        Code::new(parts.passcode, discriminator)
    }

    fn discriminator(&self) -> u16 {
        u16::try_from(
            self.ready["discriminator"]
                .as_u64()
                .expect("a discriminator"),
        )
        .expect("twelve bits")
    }

    /// The fabrics it holds once they settle to what `wanted` accepts.
    fn fabrics_until(&self, wanted: impl Fn(&[Value]) -> bool, within: Duration) -> Vec<Value> {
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
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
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

fn controller(test_devices: bool) -> Controller {
    let (fabric, _root) =
        new_fabric(TEST_VENDOR, jadpo_matter::controller::now_unix()).expect("a fabric");
    Controller::start(Config {
        fabric,
        label: "Jadpo tests".to_string(),
        interface: None,
        test_devices,
        trust: TrustStore::built_in().expect("the trust store"),
    })
    .expect("the controller starts")
}

fn request(node_id: u64, code: Code) -> PairRequest {
    let mut pairing = [0u8; 16];
    getrandom::fill(&mut pairing).expect("randomness");
    PairRequest {
        pairing,
        node_id,
        code,
    }
}

/// Every happening up to the pairing's end, or panics after `within`.
fn ended(controller: &Controller, within: Duration) -> (Vec<Step>, Happening) {
    let happenings = controller.happenings();
    let mut steps = Vec::new();
    let deadline = Instant::now() + within;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let next = futures_lite::future::block_on(futures_lite::future::or(
            async { happenings.recv().await.ok() },
            async {
                async_io::Timer::after(left).await;
                None
            },
        ));
        match next {
            Some(Happening::Step { step, .. }) => steps.push(step),
            Some(other) => return (steps, other),
            None => panic!("the pairing didn't end within {within:?}; steps {steps:?}"),
        }
    }
}

fn paired(controller: &Controller, device: &Device, node_id: u64) -> DeviceReport {
    assert!(controller.pair(request(node_id, device.code())));
    match ended(controller, Duration::from_secs(120)) {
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
            report
        }
        (_, other) => panic!("expected the device to pair, got {other:?}"),
    }
}

fn has_node(node_id: u64) -> impl Fn(&[Value]) -> bool {
    move |fabrics| {
        fabrics
            .iter()
            .any(|fabric| fabric["node_id"] == format!("{node_id:016X}"))
    }
}

fn endpoint(report: &DeviceReport, number: u16) -> &jadpo_matter::EndpointReport {
    report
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
    ] {
        let device = Device::start(kind, &[]);
        node_id += 1;
        let report = paired(&controller, &device, node_id);
        assert_eq!(report.vendor_id, TEST_VENDOR, "{kind}");
        assert_eq!(
            report.vendor_name.as_deref(),
            Some("Jadpo test rig"),
            "{kind}"
        );
        assert_eq!(
            report.serial_number.as_deref(),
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
    // The device still pairs from its own code.
    paired(&controller, &device, 3);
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
    let shared = discriminator();
    let other = Device::start_at("plug", shared, &[]);
    let meant = Device::start_at("plug", shared, &[]);
    paired(&controller, &meant, 11);
    meant.fabrics_until(has_node(11), Duration::from_secs(10));
    // The other is untouched, and pairs from its own code.
    paired(&controller, &other, 12);
    other.fabrics_until(has_node(12), Duration::from_secs(10));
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
    // Deaf for a while once it holds its certificate, so the controller is
    // stopped as it reads, before it can finish.
    let device = Device::start("light", &["--deaf-after-pairing-ms", "1500"]);
    assert!(controller.pair(request(5, device.code())));
    let happenings = controller.happenings();
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let next = futures_lite::future::block_on(futures_lite::future::or(
            async { happenings.recv().await.ok() },
            async {
                async_io::Timer::after(left).await;
                None
            },
        ));
        match next {
            Some(Happening::Step {
                step: Step::Reading,
                ..
            }) => break,
            Some(Happening::Step { .. }) => {}
            other => panic!("expected the pairing to reach its reading step, got {other:?}"),
        }
    }
    // The device holds its certificate, pending, now.
    device.fabrics_until(has_node(5), Duration::from_secs(10));
    controller.stop();
    let failed = happenings.try_recv();
    assert!(
        matches!(
            failed,
            Ok(Happening::Failed {
                refusal: Refusal::Interrupted,
                holds: false,
                ..
            })
        ),
        "{failed:?}"
    );
    device.fabrics_until(<[Value]>::is_empty, Duration::from_secs(10));
}
