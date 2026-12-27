//! Sharing a device, and a fabric's new intermediate key (area 11,
//! "Sharing a device, and its access"; area 14, `jadpo matter share` and
//! `fabric rotate`; chunk MT11), on `jadpo dev` against the test rig's
//! virtual devices.
//!
//! Two apps, each `jadpo dev` of its own project, database and fabric,
//! command one plug from the code `jadpo matter share` prints, and
//! removing it from either leaves it in the other. The code is on that
//! screen alone. A fabric is rotated beside the running app, with one
//! device on and one off: each answers the app on its old keys and on its
//! new ones. `matter_devices` does both with a built deployable.

use std::path::Path;
use std::time::Duration;

use jadpo_cli::Session;
use serde_json::Value;

use crate::http::Dev;
use crate::matter_commands::{lamp, outcomes, pair, project};
use crate::matter_devices::{Device, environment, events, holding, jadpo, labelled};

/// `jadpo matter share <device> --json` on `root`'s app: what it opened.
pub(super) fn share(root: &Path, device: &str) -> Value {
    let shared = jadpo(root, &["matter", "share", device, "--json"], false);
    assert_eq!(shared.code, 0, "{}{}", shared.stdout, shared.stderr);
    let shared: Value = serde_json::from_str(&shared.stdout).expect("JSON");
    shared["data"]["shared"].clone()
}

fn text(value: &Value) -> String {
    value.as_str().expect("text").to_string()
}

/// Pairs the device `code` opens with `root`'s app through `jadpo matter
/// pair`, as `label`: its id there.
fn paired(root: &Path, url: &str, code: &str, label: &str, count: usize) -> String {
    let asked = jadpo(root, &["matter", "pair", "--label", label], true);
    let Some(Session::Matter(args)) = asked.session else {
        panic!("a pairing session: {}{}", asked.stdout, asked.stderr);
    };
    let paired = jadpo_cli::matter_devices::pair_with(&args, code, &environment(root));
    assert_eq!(paired.code, 0, "{}{}", paired.stdout, paired.stderr);
    added(url, count)
}

/// The id of the last of `count` devices to join.
fn added(url: &str, count: usize) -> String {
    let added = events(url, "DeviceAdded", count, Duration::from_secs(120));
    text(&added[count - 1]["device"]["id"])
}

/// Switches `lamp` on through its app, once its device answers.
fn switched_on(dev: &Dev, lamp: &str) {
    let on = dev.send("POST", &format!("/lamps/{lamp}/on"), &[], "");
    assert_eq!(on.status, 204, "{}\n{}", on.text(), dev.log());
}

fn removed(root: &Path, device: &str) {
    let gone = jadpo(root, &["matter", "remove", device], false);
    assert_eq!(gone.code, 0, "{}{}", gone.stdout, gone.stderr);
}

#[test]
fn a_shared_device_answers_two_apps_and_leaves_only_the_one_that_removes_it() {
    if !jadpo_test::live() {
        return;
    }
    let (our_root, their_root) = (project("sharing-ours"), project("sharing-theirs"));
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let our_url = server.create_database("matter").expect("a database");
    let their_url = server.create_database("matter").expect("a database");
    let ours = holding(&our_root, &our_url);
    let theirs = holding(&their_root, &their_url);
    let mut plug = Device::start("plug", &[]);
    pair(&ours, &plug, "Kettle");
    let our_device = added(&our_url, 1);
    plug.fabrics_until(labelled, Duration::from_secs(10));
    let our_lamp = lamp(&ours, &our_device, true);

    // The screen, then the same device shared again, whose code is new.
    let first = jadpo(
        &our_root,
        &["matter", "share", "Kettle", "--window", "3"],
        false,
    );
    assert_eq!(first.code, 0, "{}{}", first.stdout, first.stderr);
    let shown: Vec<&str> = first.stdout.lines().collect();
    let first_code = shown[0].strip_prefix("  code: ").expect("the code");
    let first_qr = shown[1].strip_prefix("  qr code: ").expect("the QR code");
    let short = &our_device[..8];
    assert_eq!(
        shown[2..],
        [
            "  window: 3 minutes, or until an app pairs with the code",
            "",
            &format!("shared: Kettle, {short}"),
            "",
            &format!("next: jadpo matter share {short}  makes a new code if this one is lost"),
        ]
    );
    assert_eq!(first_code.len(), 13, "grouped as 3497-011-2332");
    let shared = share(&our_root, short);
    assert_eq!(shared["replaced"], true, "{}", shared["window_minutes"]);
    assert_eq!(shared["window_minutes"], 15);
    assert_eq!(shared["device"]["label"], "Kettle");
    let (code, qr) = (text(&shared["code"]), text(&shared["qr_code"]));
    assert_ne!(first_code.replace('-', ""), code);
    assert_ne!(first_qr, qr);

    // The other app pairs it from the newest code, and both command it.
    let their_device = paired(&their_root, &their_url, &code, "Kettle too", 1);
    plug.fabrics_until(|fabrics| fabrics.len() == 2, Duration::from_secs(10));
    let their_lamp = lamp(&theirs, &their_device, true);
    switched_on(&ours, &our_lamp);
    switched_on(&theirs, &their_lamp);
    for (url, device) in [(&our_url, &our_device), (&their_url, &their_device)] {
        assert_eq!(
            outcomes(url, device),
            [("on".to_string(), "done".to_string())]
        );
    }

    // Theirs removes it: ours still commands it.
    removed(&their_root, "Kettle too");
    plug.fabrics_until(|fabrics| fabrics.len() == 1, Duration::from_secs(10));
    switched_on(&ours, &our_lamp);

    // Shared once more, by the QR code's text, and ours removes it.
    let shared = share(&our_root, "Kettle");
    assert_eq!(shared["replaced"], false, "its window closed as it paired");
    let again_qr = text(&shared["qr_code"]);
    let their_device = paired(&their_root, &their_url, &again_qr, "Kettle again", 2);
    let their_lamp = lamp(&theirs, &their_device, true);
    removed(&our_root, "Kettle");
    plug.fabrics_until(|fabrics| fabrics.len() == 1, Duration::from_secs(10));
    switched_on(&theirs, &their_lamp);

    // Each code was on the screen that asked, and nowhere else.
    let again = text(&shared["code"]);
    let kept: Vec<String> = [&our_url, &their_url]
        .iter()
        .flat_map(|url| {
            crate::deployable::rows(
                url,
                "SELECT row_to_json(o)::text FROM jadpo_outbox AS o UNION ALL SELECT row_to_json(d)::text FROM jadpo_matter_devices AS d",
            )
        })
        .flatten()
        .collect();
    let first = first_code.replace('-', "");
    for secret in [first_code, &first, first_qr, &code, &qr, &again, &again_qr] {
        for said in [ours.log(), theirs.log()].iter().chain(&kept) {
            assert!(!said.contains(secret), "a code was kept or logged");
        }
    }

    // What can't be shared says why, each naming the device.
    let refused = |device: &str, rule: &str, says: &str| {
        let refused = jadpo(&their_root, &["matter", "share", device], false);
        let code = if rule == "cli.matter_arguments" { 2 } else { 1 };
        assert_eq!(refused.code, code, "{device}: {}", refused.stderr);
        assert!(
            refused.stderr.contains(rule) && refused.stderr.contains(says),
            "{device}: {}",
            refused.stderr
        );
    };
    plug.tell("window", "window");
    refused(
        "Kettle again",
        "matter.unavailable",
        "Kettle again's pairing window is already open",
    );
    refused("Kettle", "cli.matter_arguments", "has that name");
    let simulated = jadpo(
        &their_root,
        &["matter", "simulate", "on_off_light", "--label", "Pretend"],
        false,
    );
    assert_eq!(simulated.code, 0, "{}", simulated.stderr);
    refused("Pretend", "cli.matter_arguments", "is a simulated device");
    drop(plug);
    refused("Kettle again", "matter.unavailable", "can't be reached");
}

/// `fabric rotate` tells no device and no app anything. The app that runs
/// keeps the keys it started with, the next takes the new ones, and a
/// device that was off all the while answers as the rest do.
#[test]
fn every_device_answers_the_app_before_and_after_its_fabric_is_rotated() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("rotated");
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let dev = holding(&root, &url);
    let kept = root.join("device");
    let kept = kept.to_str().expect("a path that is text");
    let plug = Device::start("plug", &[]);
    pair(&dev, &plug, "Kettle");
    let kettle = lamp(&dev, &added(&url, 1), true);
    let away = Device::start("plug", &["--keep", kept]);
    pair(&dev, &away, "Fan");
    let fan = lamp(&dev, &added(&url, 2), true);
    away.fabrics_until(labelled, Duration::from_secs(10));
    drop(away);

    let shown = |root: &Path| jadpo(root, &["matter", "fabric", "show"], false).stdout;
    let before = shown(&root);
    let rotated = jadpo(
        &root,
        &[
            "matter",
            "fabric",
            "rotate",
            "home_fabric",
            "--root-key",
            "keys/root.pem",
        ],
        false,
    );
    assert_eq!(rotated.code, 0, "{}{}", rotated.stdout, rotated.stderr);
    // The app that runs, on its old keys.
    switched_on(&dev, &kettle);
    drop(dev);

    let dev = holding(&root, &url);
    assert_eq!(shown(&root), before, "the same fabric, and its devices");
    switched_on(&dev, &kettle);
    let _away = Device::start("plug", &["--keep", kept]);
    switched_on(&dev, &fan);
    // One paired under the new keys, among the rest.
    let late = Device::start("plug", &[]);
    pair(&dev, &late, "Heater");
    let heater = lamp(&dev, &added(&url, 3), true);
    for lamp in [&kettle, &fan, &heater] {
        switched_on(&dev, lamp);
    }
}
