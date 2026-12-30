//! Pairing a device out of its box (area 11, "Pairing a new device";
//! chunks MT8 and MT9), against virtual devices on no network: each is
//! found over the test rig's Bluetooth, given the Wi-Fi or Thread network
//! the connection names, and then found on this machine's network, where it
//! answers from then on, as a Thread device does through its border router.
//! The rig stands in for the radio alone (`jadpo_matter::Bluetooth::Rig`):
//! Matter's transport over Bluetooth and everything above it run as they
//! do over BlueZ, which jadpo-cli's `matter_bluetooth.rs` runs.

use std::time::Duration;

use jadpo_matter::controller::{Refusal, Step};
use jadpo_matter::{Bluetooth, Code, Controller, Happening, Network, ThreadDataset, Wifi};
use serde_json::{Value, json};

use crate::controller::{Device, controller_over, ended, has_node, request};

const SSID: &str = "A test network";
const PASSWORD: &str = "a password for tests";

/// A device out of its box, started with `extra` beside.
fn boxed(extra: &[&str]) -> Device {
    Device::start("plug", &[&["--bluetooth", "rig"], extra].concat())
}

fn wifi() -> Option<Wifi> {
    Some(Wifi::new(SSID, PASSWORD).expect("a network"))
}

/// A Thread network of this test's own: its dataset, as a border router
/// that knows a part this release doesn't gives it, and how it reads.
fn thread() -> (String, Option<ThreadDataset>) {
    let made = jadpo_std::matter::dataset::generate(&|bytes| getrandom::fill(bytes).is_ok())
        .expect("a dataset");
    let text = format!("4a0300000f{made}");
    let read = ThreadDataset::read(&text).expect("it reads");
    (text, Some(read))
}

fn over(devices: &[&Device], wifi: Option<Wifi>) -> Controller {
    networks(devices, wifi, None)
}

/// A controller that gives both networks to whichever device needs each.
fn networks(devices: &[&Device], wifi: Option<Wifi>, thread: Option<ThreadDataset>) -> Controller {
    let at = devices.iter().map(|device| device.bluetooth()).collect();
    controller_over(true, wifi, thread, Bluetooth::Rig(at))
}

/// Why pairing `device` failed, having shown neither the network nor the
/// device's passcode.
fn refused(controller: &Controller, device: &Device) -> (Vec<Step>, Refusal, String) {
    assert!(controller.pair(request(2, device.code())));
    match ended(controller, Duration::from_secs(120)) {
        (
            steps,
            Happening::Failed {
                refusal,
                detail,
                holds,
                ..
            },
        ) => {
            assert!(!holds, "{detail}");
            for hidden in [SSID, PASSWORD] {
                assert!(!detail.contains(hidden), "{detail}");
            }
            (steps, refusal, detail)
        }
        (_, other) => panic!("expected the pairing to fail, got {other:?}"),
    }
}

/// Every step of a device that joins `network`.
fn all(network: Network) -> [Step; 7] {
    [
        Step::Finding,
        Step::Opening,
        Step::Attesting,
        Step::Issuing,
        Step::Reading,
        Step::Joining(network),
        Step::Completing,
    ]
}

/// The steps of a device that needs `network`, which the connection has
/// none of to give it.
fn unjoined(network: Network) -> [Step; 4] {
    [
        Step::Finding,
        Step::Opening,
        Step::Attesting,
        Step::Joining(network),
    ]
}

/// `device` pairs as `node_id`, given the Wi-Fi network, through every
/// step.
fn joins(controller: &Controller, device: &Device, node_id: u64) {
    joins_by(controller, device, device.code(), node_id);
}

/// `device` pairs as `node_id` from `code`, given the Wi-Fi network.
fn joins_by(controller: &Controller, device: &Device, code: Code, node_id: u64) {
    pairs(controller, code, node_id, Network::Wifi);
    assert_eq!(
        device.said("wifi", Duration::from_secs(5)),
        Some(json!({ "ssid": SSID, "password": PASSWORD }))
    );
    device.fabrics_until(has_node(node_id), Duration::from_secs(10));
}

/// `device` pairs as `node_id`, given the Thread network `dataset` is, byte
/// for byte, through every step.
fn joins_thread(controller: &Controller, device: &Device, node_id: u64, dataset: &str) {
    pairs(controller, device.code(), node_id, Network::Thread);
    assert_eq!(
        device.said("thread", Duration::from_secs(5)),
        Some(json!(dataset))
    );
    device.fabrics_until(has_node(node_id), Duration::from_secs(10));
}

fn pairs(controller: &Controller, code: Code, node_id: u64, network: Network) {
    assert!(controller.pair(request(node_id, code)));
    let (steps, end) = ended(controller, Duration::from_secs(200));
    let Happening::Paired { report, .. } = end else {
        panic!("expected the device to pair, got {end:?} after {steps:?}");
    };
    assert_eq!(steps, all(network));
    assert_eq!(report.network, network);
}

#[test]
fn a_device_out_of_its_box_is_given_the_wifi_network_and_joins() {
    let device = boxed(&[]);
    let controller = over(&[&device], wifi());
    joins(&controller, &device, 0x21);
    // It is on the network now, and answers there.
    let removal = futures_lite::future::block_on(controller.remove(0x21));
    assert_eq!(removal, jadpo_matter::Removal::Removed);
}

/// The radio of many a device does Bluetooth or Wi-Fi, not both, so its
/// answer that it joined never comes: the network says.
#[test]
fn a_device_that_drops_bluetooth_as_it_joins_still_pairs() {
    let device = boxed(&["--leaves"]);
    let controller = over(&[&device], wifi());
    joins(&controller, &device, 0x22);
}

#[test]
fn without_wifi_a_device_that_needs_it_fails_no_network() {
    let device = boxed(&[]);
    let (steps, refusal, detail) = refused(&over(&[&device], None), &device);
    assert_eq!(refusal, Refusal::NoNetwork, "{detail}");
    assert!(detail.contains("no `wifi:`"), "{detail}");
    // Joining is what failed, before it is given a certificate.
    assert_eq!(steps, unjoined(Network::Wifi));
    // It is as it was, and pairs once there is a network for it.
    joins(&over(&[&device], wifi()), &device, 0x23);
}

#[test]
fn a_thread_device_is_given_the_dataset_and_reached_where_it_joins() {
    let device = boxed(&["--needs", "thread"]);
    let (text, dataset) = thread();
    let controller = networks(&[&device], None, dataset);
    joins_thread(&controller, &device, 0x31, &text);
    // It is on the network now, and answers there.
    let described = futures_lite::future::block_on(controller.describe(0x31));
    let described = described.expect("it answers");
    assert_eq!(described.endpoints.len(), 1, "{described:?}");
    let removal = futures_lite::future::block_on(controller.remove(0x31));
    assert_eq!(removal, jadpo_matter::Removal::Removed);
}

#[test]
fn a_thread_device_that_drops_bluetooth_as_it_joins_still_pairs() {
    let device = boxed(&["--needs", "thread", "--leaves"]);
    let (text, dataset) = thread();
    let controller = networks(&[&device], None, dataset);
    joins_thread(&controller, &device, 0x32, &text);
}

/// One connection may have both networks: each device is given the one it
/// joins, and is told nothing of the other.
#[test]
fn each_device_is_given_the_network_it_needs() {
    let (plug, bulb) = (boxed(&[]), boxed(&["--needs", "thread"]));
    let (text, dataset) = thread();
    let controller = networks(&[&plug, &bulb], wifi(), dataset);
    joins(&controller, &plug, 0x33);
    joins_thread(&controller, &bulb, 0x34, &text);
    assert_eq!(plug.said("thread", Duration::from_millis(200)), None);
    assert_eq!(bulb.said("wifi", Duration::from_millis(200)), None);
}

#[test]
fn a_device_isnt_given_the_other_kind_of_network() {
    let (text, dataset) = thread();
    let bulb = boxed(&["--needs", "thread"]);
    let (steps, refusal, detail) = refused(&over(&[&bulb], wifi()), &bulb);
    assert_eq!(refusal, Refusal::NoNetwork, "{detail}");
    assert!(detail.contains("no `thread:`"), "{detail}");
    // Joining is what failed, before it is given a certificate.
    assert_eq!(steps, unjoined(Network::Thread));
    assert_eq!(bulb.said("wifi", Duration::from_millis(200)), None);
    // It is as it was, and pairs once there is a network for it.
    let controller = networks(&[&bulb], None, dataset.clone());
    joins_thread(&controller, &bulb, 0x35, &text);

    let plug = boxed(&[]);
    let (steps, refusal, detail) = refused(&networks(&[&plug], None, dataset), &plug);
    assert_eq!(refusal, Refusal::NoNetwork, "{detail}");
    assert_eq!(steps, unjoined(Network::Wifi));
    assert!(detail.contains("no `wifi:`"), "{detail}");
    assert_eq!(plug.said("thread", Duration::from_millis(200)), None);
}

#[test]
fn a_thread_network_that_refuses_the_key_is_named_without_it() {
    let device = boxed(&["--needs", "thread", "--unwelcome"]);
    let (text, dataset) = thread();
    let (steps, refusal, detail) = refused(&networks(&[&device], None, dataset), &device);
    assert_eq!(refusal, Refusal::Refused, "{detail}");
    assert!(detail.contains("the key `thread:` gives"), "{detail}");
    for at in (0..text.len() - 8).step_by(2) {
        assert!(!detail.contains(&text[at..at + 8]), "{detail}");
    }
    assert_eq!(steps, all(Network::Thread)[..6]);
    // The certificate it was given is undone.
    device.fabrics_until(<[Value]>::is_empty, Duration::from_secs(20));
}

/// A device that nobody certified isn't given the network's key, whatever
/// it says it needs.
#[test]
fn a_device_whose_attestation_fails_is_given_nothing() {
    let device = boxed(&["--needs", "thread"]);
    let (_, dataset) = thread();
    let controller = controller_over(
        false,
        wifi(),
        dataset,
        Bluetooth::Rig(vec![device.bluetooth()]),
    );
    let (steps, refusal, detail) = refused(&controller, &device);
    assert_eq!(refusal, Refusal::TestDevice, "{detail}");
    assert_eq!(steps, all(Network::Thread)[..3]);
    for network in ["thread", "wifi"] {
        assert_eq!(device.said(network, Duration::from_millis(200)), None);
    }
}

#[test]
fn a_network_that_refuses_the_password_is_named_without_it() {
    let device = boxed(&["--unwelcome"]);
    let (steps, refusal, detail) = refused(&over(&[&device], wifi()), &device);
    assert_eq!(refusal, Refusal::Refused, "{detail}");
    assert!(detail.contains("password"), "{detail}");
    assert_eq!(steps, all(Network::Wifi)[..6]);
    // The certificate it was given is undone.
    device.fabrics_until(<[Value]>::is_empty, Duration::from_secs(20));
}

/// A manual code names four bits of the discriminator, over Bluetooth as
/// on the network.
#[test]
fn a_device_whose_passcode_isnt_the_codes_is_passed_over() {
    let other = boxed(&[]);
    let meant = Device::start_at("plug", other.discriminator(), &["--bluetooth", "rig"]);
    let controller = over(&[&other, &meant], wifi());
    joins_by(&controller, &meant, meant.manual_code(), 0x24);
    assert_eq!(other.said("wifi", Duration::from_millis(200)), None);
}

/// Nor does one on the network that doesn't answer keep the device meant
/// from being found over Bluetooth.
#[test]
fn a_silent_device_on_the_network_is_passed_over_for_one_out_of_its_box() {
    let silent = Device::start("plug", &["--silent"]);
    let meant = Device::start_at("plug", silent.discriminator(), &["--bluetooth", "rig"]);
    let controller = over(&[&meant], wifi());
    joins_by(&controller, &meant, meant.manual_code(), 0x26);
}

/// As on the network: a device that is busy has said nothing of the code.
/// This one then holds the try it cut short for a minute, busy with it, since
/// the connection ended before it heard that no one waits for it.
#[test]
fn a_busy_device_is_asked_again_over_bluetooth() {
    let device = boxed(&["--busy", "2"]);
    let controller = over(&[&device], wifi());
    joins(&controller, &device, 0x27);
}

#[test]
fn a_wrong_code_fails_wrong_code_over_bluetooth() {
    let device = boxed(&[]);
    let controller = over(&[&device], wifi());
    assert!(controller.pair(request(2, device.wrong_code())));
    match ended(&controller, Duration::from_secs(120)) {
        (_, Happening::Failed { refusal, .. }) => assert_eq!(refusal, Refusal::WrongCode),
        (_, other) => panic!("expected wrong_code, got {other:?}"),
    }
    assert_eq!(device.asked(), 1);
}

/// Anything may listen where a device is looked for: what isn't one, or
/// says nothing, ends no pairing but its own.
#[test]
fn what_isnt_a_device_is_left_alone() {
    use std::io::Write as _;

    // The advertisement of a device with the code's discriminator, then
    // noise for as long as anyone listens.
    let device = boxed(&[]);
    let [low, high] = device.discriminator().to_le_bytes();
    let hostile = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let at = hostile.local_addr().expect("its address");
    std::thread::spawn(move || {
        for peer in hostile.incoming() {
            let Ok(mut peer) = peer else { return };
            std::thread::spawn(move || {
                let _ = peer.write_all(&[0, 8, 0, low, high, 0xF1, 0xFF, 1, 0x80, 0]);
                let mut noise = vec![0, 20];
                noise.extend([0xFF; 20]);
                while peer.write_all(&noise).is_ok() {}
            });
        }
    });
    let rig = Bluetooth::Rig(vec![at, device.bluetooth()]);
    let controller = controller_over(true, wifi(), None, rig);
    joins(&controller, &device, 0x25);
}
