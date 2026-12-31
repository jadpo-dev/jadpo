//! Sharing a device (area 11, "Sharing a device, and its access"; chunk
//! MT11), against the virtual devices in `examples/virtual_device.rs`: two
//! controllers of two fabrics, as two apps have, command one device from a
//! code one of them made, and either leaves it without the other noticing.
//! And a fabric's new intermediate key: every device paired before answers
//! a controller started with the rotated fabric, one started with the old,
//! and both beside each other.

use std::time::Duration;

use futures_lite::future::block_on;
use jadpo_matter::controller::{Refusal, now_unix};
use jadpo_matter::{
    Answered, Asking, Bluetooth, Code, Controller, Discriminator, Fabric, Happening, Removal,
    RootKey, ShareRequest, Shared, SharingCode, Tlv, new_fabric,
};
use jadpo_std::matter::setup_code;

use crate::controller::{
    Device, TEST_VENDOR, controller, controller_of, ended, has_node, paired, paired_by, request,
};

const ON_OFF: u32 = 0x0006;
const SOON: Duration = Duration::from_secs(10);

/// The test vendor's product the virtual devices are.
const PRODUCT: u16 = 0x8001;

fn share(controller: &Controller, node_id: u64) -> Shared {
    block_on(controller.share(ShareRequest {
        node_id,
        vendor_id: TEST_VENDOR,
        product_id: PRODUCT,
        window_secs: 180,
    }))
}

fn opened(controller: &Controller, node_id: u64) -> SharingCode {
    match share(controller, node_id) {
        Shared::Opened(code) => code,
        other => panic!("expected the window to open, got {other:?}"),
    }
}

/// `text`, a manual code or a QR code's, as the runtime reads one. A manual
/// code names four bits of a discriminator Jadpo draws, so it may find other
/// tests' devices too: a test pairs by the QR code's unless it is about the
/// manual one.
fn code(text: &str) -> Code {
    let parts = setup_code::parse(text).expect("the code reads");
    Code::new(
        parts.passcode,
        match parts.discriminator {
            setup_code::Discriminator::Long(long) => Discriminator::Long(long),
            setup_code::Discriminator::Short(short) => Discriminator::Short(short),
        },
    )
}

/// Switches `node_id`'s plug to `on` and reads it back.
#[track_caller]
fn switches(controller: &Controller, node_id: i64, on: bool) {
    let command = Asking::Invoke {
        endpoint: 1,
        cluster: ON_OFF,
        command: u32::from(on),
        fields: Vec::new(),
    };
    assert_eq!(
        block_on(controller.ask(node_id, command, 20_000)),
        Answered::Done
    );
    let read = Asking::Read {
        endpoint: 1,
        cluster: ON_OFF,
    };
    match block_on(controller.ask(node_id, read, 20_000)) {
        Answered::Attributes(attributes) => {
            assert!(attributes.contains(&(0, Tlv::Bool(on))), "{attributes:?}");
        }
        other => panic!("the read answered {other:?}"),
    }
}

/// The two apps' node ids for one device say nothing of each other.
#[test]
fn a_shared_device_answers_both_apps_and_removing_it_from_one_leaves_the_other() {
    let (ours, theirs) = (controller(true), controller(true));
    let plug = Device::start("plug", &[]);
    paired(&ours, &plug, 0x21);
    plug.fabrics_until(has_node(0x21), SOON);

    // Its manual code pairs it with the second app; both command it.
    let shared = opened(&ours, 0x21);
    assert!(!shared.replaced);
    paired_by(&theirs, code(&shared.manual), 0x31);
    plug.fabrics_until(|fabrics| fabrics.len() == 2, SOON);
    switches(&ours, 0x21, true);
    switches(&theirs, 0x31, false);
    switches(&ours, 0x21, true);

    // The second app leaves: the first still commands it.
    assert_eq!(block_on(theirs.remove(0x31)), Removal::Removed);
    let left = plug.fabrics_until(|fabrics| fabrics.len() == 1, SOON);
    assert!(has_node(0x21)(&left), "{left:?}");
    switches(&ours, 0x21, false);

    // Shared again, by the QR code's text this time, and the first app
    // leaves: the second still commands it, and can share it in turn.
    let shared = opened(&ours, 0x21);
    assert!(!shared.replaced, "the window closed as the device paired");
    paired_by(&theirs, code(&shared.qr), 0x32);
    plug.fabrics_until(|fabrics| fabrics.len() == 2, SOON);
    assert_eq!(block_on(ours.remove(0x21)), Removal::Removed);
    let left = plug.fabrics_until(|fabrics| fabrics.len() == 1, SOON);
    assert!(has_node(0x32)(&left), "{left:?}");
    switches(&theirs, 0x32, true);
    opened(&theirs, 0x32);
}

/// Each code is new, and only the newest opens the device: not the one it
/// replaced, and not the device's own.
#[test]
fn a_device_shared_again_takes_the_newest_code_alone() {
    let (ours, theirs) = (controller(true), controller(true));
    let plug = Device::start("plug", &[]);
    paired(&ours, &plug, 0x21);

    let first = opened(&ours, 0x21);
    let second = opened(&ours, 0x21);
    assert!(!first.replaced && second.replaced);
    assert_ne!(*first.manual, *second.manual);
    assert_ne!(*first.qr, *second.qr);
    // Both forms say the same, and the QR code's whose product it is.
    let (manual, qr) = (
        setup_code::parse(&second.manual).expect("a manual code"),
        setup_code::parse(&second.qr).expect("a QR code"),
    );
    assert!(manual.passcode == qr.passcode, "one passcode");
    let setup_code::Discriminator::Long(long) = qr.discriminator else {
        panic!("a QR code has the whole discriminator");
    };
    assert!(manual.discriminator.matches(long));
    assert_eq!(qr.vendor_product, Some((TEST_VENDOR, PRODUCT)));
    // Shown by nothing that prints it.
    let shown = format!("{second:?}");
    assert!(!shown.contains(&*second.manual) && !shown.contains(&*second.qr));

    let at = Discriminator::Long(long);
    let replaced = setup_code::parse(&first.manual).expect("a manual code");
    let own = u32::try_from(plug.ready("passcode").as_u64().expect("its own")).expect("27 bits");
    for (which, passcode) in [("replaced", replaced.passcode), ("own", own)] {
        assert!(theirs.pair(request(0x31, Code::new(passcode, at))));
        match ended(&theirs, Duration::from_secs(120)) {
            (_, Happening::Failed { refusal, .. }) => {
                assert_eq!(refusal, Refusal::WrongCode, "{which}");
            }
            (_, other) => panic!("the {which} code: expected a refusal, got {other:?}"),
        }
    }
    paired_by(&theirs, code(&second.qr), 0x32);
    switches(&theirs, 0x32, true);
    switches(&ours, 0x21, false);
}

/// A window the device's button or another app opened isn't Jadpo's to
/// close, whoever is using it.
#[test]
fn a_window_another_opened_is_left_open() {
    let (ours, theirs) = (controller(true), controller(true));
    let mut plug = Device::start("plug", &[]);
    paired(&ours, &plug, 0x21);

    // Opened at the device: its own code works, as it would have.
    plug.tell("window", "window");
    assert!(matches!(share(&ours, 0x21), Shared::WindowOpen));
    paired(&theirs, &plug, 0x31);

    // Opened by the other app: its code still works.
    let shared = opened(&theirs, 0x31);
    assert!(matches!(share(&ours, 0x21), Shared::WindowOpen));
    let third = controller(true);
    paired_by(&third, code(&shared.qr), 0x41);
    for (controller, node_id) in [(&ours, 0x21), (&theirs, 0x31), (&third, 0x41)] {
        switches(controller, node_id, true);
        switches(controller, node_id, false);
    }
}

/// Another app changing the device holds its fail-safe with no window
/// open: the device is busy, and nothing of that app's is undone.
#[test]
fn a_device_being_changed_is_busy_and_one_that_is_gone_is_unreachable() {
    let (ours, theirs) = (controller(true), controller(true));
    let plug = Device::start("plug", &[]);
    paired(&ours, &plug, 0x21);
    paired_by(&theirs, code(&opened(&ours, 0x21).qr), 0x31);
    let fail_safe = |seconds: u64| Asking::Invoke {
        endpoint: 0,
        cluster: 0x0030,
        command: 0,
        fields: vec![(0, Tlv::Unsigned(seconds)), (1, Tlv::Unsigned(0))],
    };
    assert_eq!(
        block_on(theirs.ask(0x31, fail_safe(60), 10_000)),
        Answered::Done
    );
    assert!(matches!(share(&ours, 0x21), Shared::Busy));
    assert_eq!(
        block_on(theirs.ask(0x31, fail_safe(0), 10_000)),
        Answered::Done
    );
    opened(&ours, 0x21);

    drop(plug);
    assert!(matches!(share(&ours, 0x21), Shared::Unreachable));
}

/// A fabric and its root key, as `jadpo matter fabric new` makes them.
fn fabric() -> (Fabric, RootKey) {
    new_fabric(TEST_VENDOR, now_unix()).expect("a fabric")
}

/// `fabric rotate` sends no device anything, so a device that is off
/// meanwhile, or a server still on the old setting, is no special case:
/// whichever setting a controller starts with, every device answers it.
#[test]
fn every_device_answers_whichever_side_of_a_rotation_a_controller_is_on() {
    let folder = crate::reports::tempfile();
    let kept = folder.join("offline");
    let kept = kept.to_str().expect("a path that is text");
    let (before, root) = fabric();
    let after = before.rotated(&root, now_unix()).expect("rotated");
    let old = controller_of(before.clone(), Bluetooth::System);
    let plug = Device::start("plug", &[]);
    let away = Device::start("plug", &["--keep", kept]);
    paired(&old, &plug, 0x21);
    paired(&old, &away, 0x22);
    away.fabrics_until(has_node(0x22), SOON);
    switches(&old, 0x21, true);
    // Off while the fabric is rotated and the app is started again.
    drop(away);

    // The new one beside the old, as a second server or an app not yet
    // restarted is.
    let new = controller_of(after.clone(), Bluetooth::System);
    switches(&new, 0x21, false);
    switches(&old, 0x21, true);
    drop(old);
    let away = Device::start("plug", &["--keep", kept]);
    away.fabrics_until(has_node(0x22), SOON);
    switches(&new, 0x22, true);

    // One paired by the new certificates, and a second rotation.
    let late = Device::start("plug", &[]);
    paired(&new, &late, 0x23);
    drop(new);
    let again = after.rotated(&root, now_unix()).expect("rotated again");
    let newest = controller_of(again, Bluetooth::System);
    for node_id in [0x21, 0x22, 0x23] {
        switches(&newest, node_id, false);
    }
    drop(newest);

    // Gone back to the first setting, from a backup: they all answer it,
    // the one paired since among them, and one can be taken off.
    let back = controller_of(before, Bluetooth::System);
    for node_id in [0x21, 0x22, 0x23] {
        switches(&back, node_id, true);
    }
    assert_eq!(block_on(back.remove(0x23)), Removal::Removed);
    late.fabrics_until(|fabrics| fabrics.is_empty(), SOON);
    let _ = std::fs::remove_dir_all(&folder);
}
