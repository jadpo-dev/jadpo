//! Pairing a device out of its box (area 11, "Pairing a new device";
//! chunk MT8), against virtual devices on no network: each is found over
//! the test rig's Bluetooth, given the Wi-Fi network the connection names,
//! and then found on this machine's network, where it answers from then on.
//! The rig stands in for the radio alone (`jadpo_matter::Bluetooth::Rig`):
//! Matter's transport over Bluetooth and everything above it run as they
//! do over BlueZ, which jadpo-cli's `matter_bluetooth.rs` runs.

use std::time::Duration;

use jadpo_matter::controller::{Refusal, Step};
use jadpo_matter::{Bluetooth, Controller, Happening, Wifi};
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

fn over(devices: &[&Device], wifi: Option<Wifi>) -> Controller {
    let at = devices.iter().map(|device| device.bluetooth()).collect();
    controller_over(true, wifi, Bluetooth::Rig(at))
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

const ALL: [Step; 7] = [
    Step::Finding,
    Step::Opening,
    Step::Attesting,
    Step::Issuing,
    Step::Reading,
    Step::Joining,
    Step::Completing,
];

/// `device` pairs as `node_id`, given the network, through every step.
fn joins(controller: &Controller, device: &Device, node_id: u64) {
    assert!(controller.pair(request(node_id, device.code())));
    let (steps, end) = ended(controller, Duration::from_secs(120));
    let Happening::Paired { report, .. } = end else {
        panic!("expected the device to pair, got {end:?} after {steps:?}");
    };
    assert_eq!(steps, ALL);
    assert_eq!(report.network, jadpo_matter::Network::Wifi);
    assert_eq!(
        device.said("wifi", Duration::from_secs(5)),
        Some(json!({ "ssid": SSID, "password": PASSWORD }))
    );
    device.fabrics_until(has_node(node_id), Duration::from_secs(10));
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
    // Before it is given a certificate.
    assert_eq!(steps, ALL[..3]);
    // It is as it was, and pairs once there is a network for it.
    joins(&over(&[&device], wifi()), &device, 0x23);
}

#[test]
fn a_thread_device_isnt_given_wifi() {
    let device = boxed(&["--needs", "thread"]);
    let (_, refusal, detail) = refused(&over(&[&device], wifi()), &device);
    assert_eq!(refusal, Refusal::NoNetwork, "{detail}");
    assert!(detail.contains("Thread"), "{detail}");
}

#[test]
fn a_network_that_refuses_the_password_is_named_without_it() {
    let device = boxed(&["--unwelcome"]);
    let (steps, refusal, detail) = refused(&over(&[&device], wifi()), &device);
    assert_eq!(refusal, Refusal::Refused, "{detail}");
    assert!(detail.contains("password"), "{detail}");
    assert_eq!(steps, ALL[..6]);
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
    joins(&controller, &meant, 0x24);
    assert_eq!(other.said("wifi", Duration::from_millis(200)), None);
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
    let controller = controller_over(true, wifi(), Bluetooth::Rig(vec![at, device.bluetooth()]));
    joins(&controller, &device, 0x25);
}
