//! Commands, reads and writes to Matter devices (area 11, "Commands, reads
//! and writes" and "Matter in development and tests"; area 9, "Commands to
//! a Matter device"; area 14, `jadpo matter log` and `simulate`; chunk
//! MT5), on `jadpo dev` against the test rig's virtual devices and a
//! simulated one. The app in `fixtures/matter-commands` keeps lamps, each
//! the endpoint of a paired device, that a caller may switch when the lamp
//! is shared, and reads and sets thermostats, a radiator valve and a
//! metering plug through their device ids.
//!
//! A shared lamp's plug is switched and an unshared one's is refused with
//! nothing sent; the metering plug's power and energy read as a `Power`
//! and an `Energy`; the thermostat's heating setpoint and system mode are
//! written and its away preset made active; the valve's setpoint and child
//! lock are written and its battery read as a `Percentage`. A toggle whose
//! answer is lost parks its delivery, while an `on` whose answer is lost
//! is sent again; the eleventh command in a second is `rate_limited` and
//! unsent; and every command sent has its entry in the log, which `jadpo
//! matter log` lists.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::http::Dev;
use crate::matter_devices::{Device, events, holding, jadpo, labelled, of_pairing, revokes};

/// The app at a fresh folder called `name`, its migration written and a
/// fabric made for it.
pub(super) fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("matter-mt5-{name}"));
    let _ = fs::remove_dir_all(&root);
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/matter-commands");
    copy(&fixture, &root);
    let migrated = jadpo(&root, &["migrate", "new", "initial"], false);
    assert_eq!(migrated.code, 0, "{}{}", migrated.stdout, migrated.stderr);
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
    root
}

pub(super) fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("a folder");
    for entry in fs::read_dir(from).expect("the fixture") {
        let entry = entry.expect("an entry");
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            fs::copy(&path, &target).expect("a copy");
        }
    }
}

pub(super) fn post(dev: &Dev, path: &str, body: &Value) -> crate::http::Reply {
    dev.send(
        "POST",
        path,
        &[("content-type", "application/json")],
        &body.to_string(),
    )
}

/// Pairs `device` through the app's route, as `label`: its pairing's id.
pub(super) fn pair(dev: &Dev, device: &Device, label: &str) -> String {
    let started = post(
        dev,
        "/lamps/devices",
        &json!({"code": device.qr_code(), "label": label}),
    );
    assert_eq!(started.status, 202, "{}\n{}", started.text(), dev.log());
    started.json()["pairing"]
        .as_str()
        .expect("a pairing id")
        .to_string()
}

/// Adds a lamp switched by `device_id`'s first endpoint: its id.
pub(super) fn lamp(dev: &Dev, device_id: &str, shared: bool) -> String {
    let added = post(
        dev,
        "/lamps",
        &json!({"device_id": device_id, "shared": shared}),
    );
    assert_eq!(added.status, 201, "{}\n{}", added.text(), dev.log());
    added.json()["id"].as_str().expect("an id").to_string()
}

/// The log's outcomes for `device_id`, oldest first.
pub(super) fn outcomes(url: &str, device_id: &str) -> Vec<(String, String)> {
    crate::deployable::rows(
        url,
        &format!(
            "SELECT \"command\", \"outcome\" FROM \"jadpo_matter_log\" WHERE \"device_id\" = '{device_id}' ORDER BY \"sent_at\", \"id\""
        ),
    )
    .into_iter()
    .map(|row| (row[0].clone(), row[1].clone()))
    .collect()
}

/// A temperature as JSON gives it, in kelvin, and `celsius` in kelvin.
fn kelvin(value: &Value) -> f64 {
    assert_eq!(value["unit"], "kelvin", "{value}");
    value["value"]
        .as_str()
        .and_then(|text| text.parse().ok())
        .unwrap_or_else(|| panic!("a temperature: {value}"))
}

fn celsius(degrees: &str) -> Value {
    json!({"value": degrees, "unit": "degC"})
}

fn same(kelvin: f64, celsius: f64) -> bool {
    (kelvin - (celsius + 273.15)).abs() < 0.001
}

/// The status of the one delivery to `subscriber`, once `wanted` accepts
/// it, within `within`.
fn delivery(url: &str, subscriber: &str, wanted: &str, within: Duration) -> String {
    let deadline = Instant::now() + within;
    loop {
        let rows = crate::deployable::rows(
            url,
            &format!(
                "SELECT \"status\" FROM \"jadpo_deliveries\" WHERE \"subscriber\" LIKE '%{subscriber}' ORDER BY \"last_tried_at\" DESC NULLS LAST"
            ),
        );
        let status = rows.first().map(|row| row[0].clone()).unwrap_or_default();
        if status == wanted || Instant::now() >= deadline {
            return status;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The rig's plug, metering plug, thermostat and radiator valve, each
/// commanded through the app on `jadpo dev`.
#[test]
fn commands_reads_and_writes_reach_the_rigs_virtual_devices() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("rig");
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let dev = holding(&root, &url);

    let kinds = ["plug", "metering_plug", "thermostat", "radiator_valve"];
    let mut devices: Vec<Device> = kinds.iter().map(|kind| Device::start(kind, &[])).collect();
    let pairings: Vec<String> = kinds
        .iter()
        .zip(&devices)
        .map(|(kind, device)| pair(&dev, device, kind))
        .collect();
    let added = events(&url, "DeviceAdded", kinds.len(), Duration::from_secs(600));
    let id = |at: usize| {
        of_pairing(&added, &pairings[at])["device"]["id"]
            .as_str()
            .expect("a device id")
            .to_string()
    };
    let (plug, metering, thermostat, valve) = (id(0), id(1), id(2), id(3));
    for device in &devices {
        device.fabrics_until(labelled, Duration::from_secs(10));
    }

    // A shared lamp is switched; an unshared one is refused, nothing sent.
    let shared = lamp(&dev, &plug, true);
    let unshared = lamp(&dev, &metering, false);
    let on = dev.send("POST", &format!("/lamps/{shared}/on"), &[], "");
    assert_eq!(on.status, 204, "{}\n{}", on.text(), dev.log());
    let refused = dev.send("POST", &format!("/lamps/{unshared}/on"), &[], "");
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert_eq!(
        refused.json()["error"]["code"],
        "not_permitted",
        "{}",
        refused.text()
    );
    assert_eq!(outcomes(&url, &metering), []);

    // The metering plug's power and energy, as a `Power` and an `Energy`.
    let meter = dev.send("GET", &format!("/heating/meter/{metering}"), &[], "");
    assert_eq!(meter.status, 200, "{}\n{}", meter.text(), dev.log());
    let read = meter.json();
    assert_eq!(read["power"]["unit"], "W", "{read}");
    assert_eq!(read["energy"]["unit"], "J", "{read}");

    // The thermostat: its heating setpoint, its mode, and its away preset.
    let set = post(
        &dev,
        "/heating/setpoint",
        &json!({"device_id": thermostat, "setpoint": celsius("19")}),
    );
    assert_eq!(set.status, 204, "{}\n{}", set.text(), dev.log());
    let mode = dev.send("POST", &format!("/heating/heat-only/{thermostat}"), &[], "");
    assert_eq!(mode.status, 204, "{}\n{}", mode.text(), dev.log());
    let shown = dev.send("GET", &format!("/heating/thermostat/{thermostat}"), &[], "");
    assert_eq!(shown.status, 200, "{}\n{}", shown.text(), dev.log());
    assert!(
        same(kelvin(&shown.json()["heating_setpoint"]), 19.0),
        "{}",
        shown.text()
    );
    assert_eq!(shown.json()["system_mode"], "heat", "{}", shown.text());
    let away = dev.send("POST", &format!("/heating/away/{thermostat}"), &[], "");
    assert_eq!(away.status, 204, "{}\n{}", away.text(), dev.log());
    let shown = dev.send("GET", &format!("/heating/thermostat/{thermostat}"), &[], "");
    assert_eq!(shown.json()["preset"], "unoccupied", "{}", shown.text());

    // The radiator valve: its setpoint, its child lock and its battery.
    let set = post(
        &dev,
        "/heating/setpoint",
        &json!({"device_id": valve, "setpoint": celsius("20.5")}),
    );
    assert_eq!(set.status, 204, "{}\n{}", set.text(), dev.log());
    let locked = dev.send("POST", &format!("/heating/lock/{valve}"), &[], "");
    assert_eq!(locked.status, 204, "{}\n{}", locked.text(), dev.log());
    let shown = dev.send("GET", &format!("/heating/valve/{valve}"), &[], "");
    assert_eq!(shown.status, 200, "{}\n{}", shown.text(), dev.log());
    assert!(
        same(kelvin(&shown.json()["heating_setpoint"]), 20.5),
        "{}",
        shown.text()
    );
    assert_eq!(shown.json()["locked"], true, "{}", shown.text());
    assert_eq!(shown.json()["battery"], "80%", "{}", shown.text());

    // A toggle whose answer is lost parks its delivery `outcome_unknown`.
    devices[0].lose(1);
    let asked = dev.send("POST", &format!("/lamps/{shared}/toggle-later"), &[], "");
    assert_eq!(asked.status, 204, "{}", asked.text());
    assert_eq!(
        delivery(
            &url,
            "toggle_when_asked",
            "outcome_unknown",
            Duration::from_secs(60)
        ),
        "outcome_unknown",
        "{}",
        dev.log()
    );
    // An `on` whose answer is lost is `unreachable`, and sent again.
    devices[0].lose(1);
    let asked = dev.send("POST", &format!("/lamps/{shared}/on-later"), &[], "");
    assert_eq!(asked.status, 204, "{}", asked.text());
    assert_eq!(
        delivery(
            &url,
            "switch_on_when_asked",
            "succeeded",
            Duration::from_secs(120)
        ),
        "succeeded",
        "{}",
        dev.log()
    );

    // The eleventh command in a second is `rate_limited`, and unsent.
    std::thread::sleep(Duration::from_millis(1100));
    let statuses: Vec<u16> = std::thread::scope(|scope| {
        let sent: Vec<_> = (0..11)
            .map(|_| {
                scope.spawn(|| {
                    dev.send("POST", &format!("/lamps/{shared}/on"), &[], "")
                        .status
                })
            })
            .collect();
        sent.into_iter()
            .map(|one| one.join().expect("a request"))
            .collect()
    });
    assert_eq!(
        statuses.iter().filter(|status| **status == 204).count(),
        10,
        "{statuses:?}"
    );
    assert_eq!(
        statuses.iter().filter(|status| **status == 429).count(),
        1,
        "{statuses:?}"
    );

    // Every command sent has its entry; reads have none.
    let mut plug_log = outcomes(&url, &plug);
    let rate_limited: Vec<_> = plug_log
        .iter()
        .filter(|(_, outcome)| outcome == "rate_limited")
        .cloned()
        .collect();
    assert_eq!(
        rate_limited,
        [("on".to_string(), "rate_limited".to_string())]
    );
    plug_log.retain(|(_, outcome)| outcome != "rate_limited");
    let mut wanted = vec![
        ("on", "done"),
        ("toggle", "outcome_unknown"),
        ("on", "unreachable"),
        ("on", "done"),
    ];
    wanted.extend(std::iter::repeat_n(("on", "done"), 10));
    let wanted: Vec<(String, String)> = wanted
        .into_iter()
        .map(|(command, outcome)| (command.to_string(), outcome.to_string()))
        .collect();
    assert_eq!(plug_log, wanted);
    let done = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(command, outcome)| (command.to_string(), outcome.to_string()))
            .collect()
    };
    assert_eq!(
        outcomes(&url, &thermostat),
        done(&[
            ("write_occupied_heating_setpoint", "done"),
            ("write_system_mode", "done"),
            ("set_active_preset_request", "done"),
        ])
    );
    assert_eq!(
        outcomes(&url, &valve),
        done(&[
            ("write_occupied_heating_setpoint", "done"),
            ("write_keypad_lockout", "done")
        ])
    );

    // Each is timed as it was sent and as it was answered.
    assert_ne!(
        crate::deployable::count(&url, "jadpo_matter_log WHERE \"answered_at\" > \"sent_at\""),
        0
    );

    // `jadpo matter log` lists them, newest first.
    let short: String = plug.chars().take(8).collect();
    let listed = jadpo(&root, &["matter", "log", "--device", &short], false);
    assert_eq!(listed.code, 0, "{}{}", listed.stdout, listed.stderr);
    assert!(listed.stdout.contains("on_off.toggle"), "{}", listed.stdout);
    assert!(
        listed.stdout.contains("outcome unknown"),
        "{}",
        listed.stdout
    );
    assert!(listed.stdout.contains("15 commands"), "{}", listed.stdout);
    let json_listed = jadpo(
        &root,
        &["matter", "log", "--device", &short, "--json"],
        false,
    );
    let document: Value = serde_json::from_str(&json_listed.stdout).expect("JSON");
    let entries = document["data"]["entries"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(entries.len(), 15, "{}", json_listed.stdout);
    assert_eq!(entries[0]["command"], "on");
    assert_eq!(entries[0]["principal"], "system", "{}", entries[0]);
}

/// The files of `fixtures/matter-records`, whose lamps are everyone's to
/// see and their owner's to switch, and whose test sends each of a lamp's
/// endpoints a command however the endpoint was reached.
pub(crate) fn records_files() -> Vec<(String, String)> {
    fn read(root: &Path, folder: &Path, out: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(folder).expect("the fixture") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                read(root, &path, out);
            } else {
                let name = path.strip_prefix(root).expect("inside it");
                let text = fs::read_to_string(&path).expect("its text");
                out.push((name.to_string_lossy().replace('\\', "/"), text));
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/matter-records");
    let mut out = Vec::new();
    read(&root, &root, &mut out);
    out.sort();
    out
}

/// A command to a record's endpoint is refused to whoever may not update
/// the record, whether the endpoint is written in place, named first, held
/// in an object of the record's or bound by a `match`; one to an endpoint
/// an action is given is let in by that action's line; and someone refused
/// learns nothing of the device, neither that it can't do what they asked
/// nor that it is gone. `compiled.rs` runs the same test compiled.
#[test]
fn a_command_is_held_to_the_record_its_endpoint_was_read_from() {
    if !jadpo_test::live() {
        return;
    }
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("matter-records");
    let _ = fs::remove_dir_all(&root);
    for (path, text) in records_files() {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        fs::write(path, text).expect("a file");
    }
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"],
        &["test"],
    ] {
        let run = jadpo(&root, args, false);
        assert_eq!(run.code, 0, "{args:?}\n{}{}", run.stdout, run.stderr);
    }
}

/// `jadpo matter simulate` adds a device to `jadpo dev`'s fabric that
/// answers as its clusters say, and `jadpo matter log` lists what it was
/// sent; a deployable takes none.
#[test]
fn a_simulated_device_on_jadpo_dev_answers_as_its_clusters_say() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("simulated");
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let dev = holding(&root, &url);
    let simulated = jadpo(
        &root,
        &[
            "matter",
            "simulate",
            "on_off_plug_in_unit",
            "--label",
            "Desk plug",
        ],
        false,
    );
    assert_eq!(
        simulated.code, 0,
        "{}{}",
        simulated.stdout, simulated.stderr
    );
    assert!(
        simulated.stdout.contains("Desk plug"),
        "{}",
        simulated.stdout
    );
    let added = events(&url, "DeviceAdded", 1, Duration::from_secs(10));
    assert_eq!(added[0]["pairing"], Value::Null);
    let plug = added[0]["device"]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let shared = lamp(&dev, &plug, true);
    for command in ["on", "toggle", "toggle"] {
        let sent = dev.send("POST", &format!("/lamps/{shared}/{command}"), &[], "");
        assert_eq!(sent.status, 204, "{}\n{}", sent.text(), dev.log());
    }
    assert_eq!(
        outcomes(&url, &plug),
        [("on", "done"), ("toggle", "done"), ("toggle", "done")]
            .map(|(command, outcome)| (command.to_string(), outcome.to_string()))
    );
    // The thermostat a simulated device of that type is keeps its writes.
    let simulated = jadpo(&root, &["matter", "simulate", "thermostat"], false);
    assert_eq!(
        simulated.code, 0,
        "{}{}",
        simulated.stdout, simulated.stderr
    );
    let added = events(&url, "DeviceAdded", 2, Duration::from_secs(10));
    let thermostat = added[1]["device"]["id"]
        .as_str()
        .expect("an id")
        .to_string();
    let set = post(
        &dev,
        "/heating/setpoint",
        &json!({"device_id": thermostat, "setpoint": celsius("18")}),
    );
    assert_eq!(set.status, 204, "{}\n{}", set.text(), dev.log());
    let shown = dev.send("GET", &format!("/heating/thermostat/{thermostat}"), &[], "");
    assert_eq!(shown.status, 200, "{}\n{}", shown.text(), dev.log());
    assert!(
        same(kelvin(&shown.json()["heating_setpoint"]), 18.0),
        "{}",
        shown.text()
    );

    let listed = jadpo(&root, &["matter", "log"], false);
    assert_eq!(listed.code, 0, "{}{}", listed.stdout, listed.stderr);
    assert!(listed.stdout.contains("4 commands"), "{}", listed.stdout);
    assert!(listed.stdout.contains("on_off.toggle"), "{}", listed.stdout);
    let unknown = jadpo(&root, &["matter", "simulate", "on_off_plug"], false);
    assert_eq!(unknown.code, 2, "{}", unknown.stdout);
    assert!(
        unknown.stderr.contains("cli.matter_arguments"),
        "{}",
        unknown.stderr
    );
    assert!(
        unknown
            .stderr
            .contains("jadpo matter simulate on_off_plug_in_unit"),
        "{}",
        unknown.stderr
    );
    let elsewhere = jadpo(
        &root,
        &["matter", "simulate", "thermostat", "--deployable", "server"],
        false,
    );
    assert_eq!(elsewhere.code, 2, "{}", elsewhere.stdout);
    assert!(
        elsewhere.stderr.contains("takes no `--deployable`"),
        "{}",
        elsewhere.stderr
    );
}

/// Makes `statement` on `table` run `body`, a trigger's in PL/pgSQL, until
/// [`undone`].
fn whenever(url: &str, statement: &str, table: &str, body: &str) {
    crate::deployable::rows(
        url,
        &format!(
            "CREATE FUNCTION probed_{table}() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN {body} RETURN NEW; END $$"
        ),
    );
    crate::deployable::rows(
        url,
        &format!(
            "CREATE TRIGGER probed BEFORE {statement} ON \"{table}\" FOR EACH ROW EXECUTE FUNCTION probed_{table}()"
        ),
    );
}

fn undone(url: &str, table: &str) {
    crate::deployable::rows(url, &format!("DROP FUNCTION probed_{table}() CASCADE"));
}

/// Adds a simulated plug to `root`'s fabric: its id.
fn simulated_plug(root: &Path, url: &str, count: usize) -> String {
    let simulated = jadpo(root, &["matter", "simulate", "on_off_plug_in_unit"], false);
    assert_eq!(
        simulated.code, 0,
        "{}{}",
        simulated.stdout, simulated.stderr
    );
    let added = events(url, "DeviceAdded", count, Duration::from_secs(10));
    added[count - 1]["device"]["id"]
        .as_str()
        .expect("an id")
        .to_string()
}

/// Asks for `lamp` to be switched later, as `command`, and waits for the
/// delivery that does it to be `wanted`.
fn later(dev: &Dev, url: &str, lamp: &str, command: &str, wanted: &str) {
    crate::deployable::rows(
        url,
        "DELETE FROM jadpo_deliveries WHERE status NOT IN ('running', 'sending')",
    );
    let asked = dev.send("POST", &format!("/lamps/{lamp}/{command}-later"), &[], "");
    assert_eq!(asked.status, 204, "{}", asked.text());
    let subscriber = match command {
        "on" => "switch_on_when_asked",
        _ => "toggle_when_asked",
    };
    assert_eq!(
        delivery(url, subscriber, wanted, Duration::from_secs(20)),
        wanted,
        "{}",
        dev.log()
    );
}

/// A toggle acts again each time it is sent, so its delivery is parked
/// whatever its outcome was lost to: a worker, whose delivery is marked
/// `sending` before the command goes out; the store, as the outcome is
/// written; or a concurrent change, found as the action commits. The log
/// keeps one entry for each, and the server holding the fabric ends the one
/// whose outcome was never written.
#[test]
fn a_toggle_whose_outcome_is_lost_is_never_sent_twice() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("outcomes");
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let dev = holding(&root, &url);
    let plug = simulated_plug(&root, &url, 1);
    let lamp = lamp(&dev, &plug, true);
    let sent = || outcomes(&url, &plug);
    let entry = |command: &str, outcome: &str| (command.to_string(), outcome.to_string());

    // What the sweep parks when the worker is lost: the delivery said
    // `sending` as the toggle went out. An `on` is safe to send again.
    crate::deployable::rows(&url, "CREATE TABLE probed (command text, status text)");
    whenever(
        &url,
        "INSERT",
        "jadpo_matter_log",
        "INSERT INTO probed SELECT NEW.command, d.status FROM jadpo_deliveries AS d WHERE d.status IN ('running', 'sending') AND d.subscriber LIKE '%when_asked';",
    );
    later(&dev, &url, &lamp, "toggle", "succeeded");
    later(&dev, &url, &lamp, "on", "succeeded");
    undone(&url, "jadpo_matter_log");
    assert_eq!(
        crate::deployable::rows(&url, "SELECT command, status FROM probed ORDER BY command"),
        [["on", "running"], ["toggle", "sending"]]
    );
    assert_eq!(sent(), [entry("toggle", "done"), entry("on", "done")]);

    // The store refuses the outcome.
    whenever(
        &url,
        "UPDATE",
        "jadpo_matter_log",
        "RAISE EXCEPTION 'no room';",
    );
    later(&dev, &url, &lamp, "toggle", "outcome_unknown");
    undone(&url, "jadpo_matter_log");
    assert_eq!(sent()[2..], [entry("toggle", "sending")]);

    // Another change comes between the toggle and the action's commit.
    whenever(
        &url,
        "INSERT",
        "jadpo_handled_deliveries",
        "RAISE EXCEPTION 'changed meanwhile' USING ERRCODE = '40001';",
    );
    later(&dev, &url, &lamp, "toggle", "outcome_unknown");
    undone(&url, "jadpo_handled_deliveries");
    assert_eq!(sent()[3..], [entry("toggle", "done")]);

    // The entry left `sending` is ended once what sent it is surely gone.
    crate::deployable::rows(
        &url,
        "UPDATE jadpo_matter_log SET sent_at = sent_at - interval '80 seconds' WHERE outcome = 'sending'",
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while sent().contains(&entry("toggle", "sending")) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(500));
    }
    let ended: Vec<_> = sent()
        .into_iter()
        .filter(|(_, outcome)| outcome != "done")
        .collect();
    assert_eq!(ended, [entry("toggle", "outcome_unknown")], "{}", dev.log());
    // And each entry is emitted as it ends, in the same transaction.
    let recorded: Vec<Value> = events(&url, "CommandRecorded", 4, Duration::from_secs(5))
        .into_iter()
        .map(|event| event["outcome"].clone())
        .collect();
    assert_eq!(recorded, ["done", "done", "done", "outcome_unknown"]);
}

/// The app's own subscribers run beside the work that holds the fabric, so
/// one that takes long keeps no operator waiting, nor the fabric's lock.
#[test]
fn a_slow_subscriber_holds_up_nothing_else_of_the_fabric() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("slow");
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let dev = holding(&root, &url);
    whenever(
        &url,
        "INSERT",
        "jadpo_handled_deliveries",
        "PERFORM pg_sleep(15);",
    );
    simulated_plug(&root, &url, 1);
    let running = "SELECT count(*) FROM jadpo_deliveries WHERE subscriber LIKE '%note_added' AND status = 'running'";
    let deadline = Instant::now() + Duration::from_secs(10);
    while crate::deployable::rows(&url, running)[0][0] != "1" && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    let asked = Instant::now();
    let listed = jadpo(&root, &["matter", "devices", "--json"], false);
    assert_eq!(listed.code, 0, "{}{}", listed.stdout, listed.stderr);
    assert!(
        asked.elapsed() < Duration::from_secs(8),
        "{:?}\n{}",
        asked.elapsed(),
        dev.log()
    );
    assert_eq!(
        crate::deployable::rows(&url, running)[0][0],
        "1",
        "it runs still"
    );
}

/// A device keeps its certificate, and with it its node id, for good, so a
/// store restored from an older copy gives none again; and a removal whose
/// caller is gone is finished by the server holding the fabric.
#[test]
fn a_restored_store_gives_no_node_id_again_and_a_removal_is_finished() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("restored");
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let dev = holding(&root, &url);
    let node = |device: &str| -> i64 {
        crate::deployable::rows(
            &url,
            &format!("SELECT node_id FROM jadpo_matter_devices WHERE device_id = '{device}'"),
        )[0][0]
            .parse()
            .expect("a node id")
    };
    let first = simulated_plug(&root, &url, 1);
    let given = node(&first);
    // As the copy says, made before the device joined.
    crate::deployable::rows(&url, "UPDATE jadpo_matter_fabric SET next_node_id = 2");
    let second = simulated_plug(&root, &url, 2);
    assert!(node(&second) > given, "{} after {given}", node(&second));

    crate::deployable::rows(
        &url,
        &format!(
            "UPDATE jadpo_matter_devices SET state = 'removing', changed_at = now() - interval '3 minutes' WHERE device_id = '{first}'"
        ),
    );
    let left = || crate::deployable::count(&url, "jadpo_matter_devices");
    let deadline = Instant::now() + Duration::from_secs(20);
    while left() > 1 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(500));
    }
    assert_eq!(left(), 1, "{}", dev.log());
    assert!(node(&second) > given);
}

/// A paired device whose certificate a later release's lists revoke is
/// marked as the next server takes the fabric, and refused for good: a delivery already waiting, commands, writes, reads and sharing,
/// with nothing sent or logged, and nothing it reports is kept. A server
/// started again, whose lists don't name it, still refuses it. It is taken
/// off only by being removed. One that nothing was kept of works on, its
/// revocation unknown.
#[test]
fn a_device_revoked_since_it_paired_is_refused_until_it_is_removed() {
    if !jadpo_test::live() {
        return;
    }
    // The app, hearing its plugs too, so that it subscribes to them.
    let root = project("revoked");
    let app = fs::read_to_string(root.join("app.jadpo")).expect("the app");
    let hearing = app.replacen(
        "events: [Matter.DeviceAdded]",
        "events: [Matter.DeviceAdded, Matter.OnOff.Changed]\n            min_interval: 1s\n            max_interval: 3s",
        1,
    );
    assert_ne!(hearing, app);
    fs::write(root.join("app.jadpo"), hearing).expect("the app");
    let house = root.join("domains/house");
    fs::write(
        house.join("subscribers/hear_plug.jadpo"),
        "use house/actions { note_plug }\n\n/// Hears each plug.\nsubscriber hear_plug {\n    on: Matter.OnOff.Changed\n    run: note_plug(event)\n}\n",
    )
    .expect("a subscriber");
    fs::write(
        house.join("actions/note_plug.jadpo"),
        "/// Hears a plug that changed.\naction note_plug(change: Matter.OnOff.Changed) -> Unit {}\n",
    )
    .expect("an action");
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database("matter").expect("a database");
    let dev = holding(&root, &url);
    let mut revoked_device = Device::start("plug", &["--max-interval", "3"]);
    let mut kept_device = Device::start("plug", &["--max-interval", "3"]);
    let pairings = [
        pair(&dev, &revoked_device, "Revoked"),
        pair(&dev, &kept_device, "Kept"),
    ];
    let added = events(&url, "DeviceAdded", 2, Duration::from_secs(240));
    let id = |at: usize| {
        of_pairing(&added, &pairings[at])["device"]["id"]
            .as_str()
            .expect("a device id")
            .to_string()
    };
    let (revoked, kept) = (id(0), id(1));
    let (revoked_lamp, kept_lamp) = (lamp(&dev, &revoked, true), lamp(&dev, &kept, true));
    // What is kept of a device's reports.
    let state = |device: &str| {
        crate::deployable::rows(
            &url,
            &format!(
                "SELECT state::text, reported_at::text FROM jadpo_matter_state WHERE node_id = (SELECT node_id FROM jadpo_matter_devices WHERE device_id = '{device}') ORDER BY endpoint, cluster"
            ),
        )
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while (state(&revoked).is_empty() || state(&kept).is_empty()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(!state(&revoked).is_empty() && !state(&kept).is_empty());

    // A delivery that waits to try the device again as the server stops.
    revoked_device.lose(100);
    let asked = dev.send("POST", &format!("/lamps/{revoked_lamp}/on-later"), &[], "");
    assert_eq!(asked.status, 204, "{}", asked.text());
    let deadline = Instant::now() + Duration::from_secs(60);
    while !outcomes(&url, &revoked)
        .iter()
        .any(|(_, outcome)| outcome == "unreachable")
    {
        assert!(Instant::now() < deadline, "{}", dev.log());
        std::thread::sleep(Duration::from_millis(100));
    }
    drop(dev);
    // It answers again, so whatever reached it from here on would show.
    revoked_device.lose(0);
    let kept_of_it = crate::deployable::rows(
        &url,
        &format!(
            "SELECT attested_by::text FROM jadpo_matter_devices WHERE device_id = '{revoked}'"
        ),
    )[0][0]
        .clone();
    revokes(&url, "Revoked");
    crate::deployable::rows(
        &url,
        &format!("UPDATE jadpo_matter_devices SET attested_by = NULL WHERE device_id = '{kept}'"),
    );
    let (log_before, state_before) = (outcomes(&url, &revoked), state(&revoked));

    let shown = |device: &str| -> Value {
        let shown = jadpo(
            &root,
            &["matter", "devices", "show", device, "--json"],
            false,
        );
        assert_eq!(shown.code, 0, "{}{}", shown.stdout, shown.stderr);
        let shown: Value = serde_json::from_str(&shown.stdout).expect("JSON");
        shown["data"]["device"].clone()
    };
    let refuses = |dev: &Dev| {
        let on = dev.send("POST", &format!("/lamps/{revoked_lamp}/on"), &[], "");
        assert!(on.status >= 400, "{}", on.text());
        let set = post(
            dev,
            "/heating/setpoint",
            &json!({"device_id": revoked, "setpoint": celsius("19")}),
        );
        assert_eq!(
            set.json()["error"]["code"],
            "setting_refused",
            "{}",
            set.text()
        );
        let read = dev.send("GET", &format!("/heating/meter/{revoked}"), &[], "");
        assert!(read.status >= 400, "{}", read.text());
        let shared = jadpo(&root, &["matter", "share", &revoked], false);
        assert_eq!(shared.code, 1, "{}{}", shared.stdout, shared.stderr);
        assert!(shared.stderr.contains("is revoked"), "{}", shared.stderr);
        assert_eq!(shown(&revoked)["revocation"], "revoked");
        // The other works on.
        let on = dev.send("POST", &format!("/lamps/{kept_lamp}/on"), &[], "");
        assert_eq!(on.status, 204, "{}\n{}", on.text(), dev.log());
    };

    let dev = holding(&root, &url);
    refuses(&dev);
    assert_eq!(shown(&kept)["revocation"], "unknown");
    let revoked_at = shown(&revoked)["revoked_at"].clone();
    assert!(revoked_at.is_string(), "{revoked_at}");
    let waiting = "SELECT status FROM jadpo_deliveries WHERE subscriber LIKE '%switch_on_when_asked' AND status IN ('succeeded', 'pending', 'running', 'sending')";
    let deadline = Instant::now() + Duration::from_secs(120);
    while !crate::deployable::rows(&url, waiting).is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(500));
    }
    assert!(
        crate::deployable::rows(&url, waiting).is_empty(),
        "the delivery failed: {:?}\n{}",
        crate::deployable::rows(&url, "SELECT subscriber, status FROM jadpo_deliveries"),
        dev.log()
    );
    // Both are pressed; only the other is heard.
    let heard = |device: &str| {
        events(&url, "OnOff.Changed", 0, Duration::ZERO)
            .iter()
            .filter(|event| event["endpoint"]["device_id"] == device)
            .count()
    };
    let (heard_revoked, heard_kept) = (heard(&revoked), heard(&kept));
    let before = state(&kept);
    revoked_device.tell("on", "on");
    kept_device.tell("off", "on");
    let deadline = Instant::now() + Duration::from_secs(60);
    while state(&kept) == before {
        assert!(Instant::now() < deadline, "{}", dev.log());
        std::thread::sleep(Duration::from_millis(200));
    }
    std::thread::sleep(Duration::from_secs(5));
    assert_eq!(state(&revoked), state_before);
    assert_eq!(heard(&revoked), heard_revoked);
    assert!(heard(&kept) > heard_kept);
    assert_eq!(outcomes(&url, &revoked), log_before);
    let listed = jadpo(&root, &["matter", "devices"], false);
    assert_eq!(listed.code, 0, "{}{}", listed.stdout, listed.stderr);
    assert!(listed.stdout.contains("revoked"), "{}", listed.stdout);
    drop(dev);

    // Lists that no longer name it clear nothing.
    crate::deployable::rows(
        &url,
        &format!(
            "UPDATE jadpo_matter_devices SET attested_by = '{kept_of_it}' WHERE device_id = '{revoked}'"
        ),
    );
    let dev = holding(&root, &url);
    refuses(&dev);
    assert_eq!(shown(&revoked)["revoked_at"], revoked_at);
    assert_eq!(outcomes(&url, &revoked), log_before);
    assert_eq!(state(&revoked), state_before);

    let removed = jadpo(&root, &["matter", "remove", &revoked], false);
    assert_eq!(removed.code, 0, "{}{}", removed.stdout, removed.stderr);
    revoked_device.fabrics_until(<[Value]>::is_empty, Duration::from_secs(20));
    assert_eq!(crate::deployable::count(&url, "jadpo_matter_devices"), 1);
}
