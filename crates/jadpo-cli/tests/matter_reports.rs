//! What Matter devices report, as events (area 11, "What devices report"
//! and "Subscriptions"; area 12, "Matter devices"; chunk MT6), on `jadpo
//! dev` against the test rig's virtual devices and a simulated one. The
//! app in `fixtures/matter-reports` keeps a socket for each plug, whether
//! it is on, and each power reading in a time-series entity.
//!
//! Each device's first report arrives as its clusters' `Changed`: the
//! metering plug's power and energy, the thermostat's and the radiator
//! valve's local temperature, the sensor's temperature and humidity and
//! the valve's battery, and so does each value the device then changes. A
//! plug another controller switches emits one `Matter.OnOff.Changed`;
//! subscriptions renewed by a server started again emit none; a plug
//! stopped past its longest time without a report emits
//! `ReachabilityChanged`, and started again in another state and with
//! other software emits that, the change and `DeviceChanged`; and one
//! whose fabric another controller removes emits `DeviceRemoved`.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools, which must offer TimescaleDB
//! preloaded (CI's image does), and the tests are skipped where it
//! doesn't, except under CI, where they fail.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use jadpo_cli::Session;
use serde_json::{Value, json};

use crate::http::Dev;
use crate::matter_devices::{Device, environment, events, holding, jadpo};
use crate::time_series_retention::timescale_database;

/// The longest the rig's devices here go without a report, in seconds, as
/// the app's `max_interval:`.
const LONGEST: &str = "3";

/// The longest a report may take to be an event: a device found again on
/// a busy machine takes the longest.
const SOON: Duration = Duration::from_secs(120);

/// The app at a fresh folder called `name`, its migration written and a
/// fabric made for it.
fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("matter-mt6-{name}"));
    let _ = fs::remove_dir_all(&root);
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/matter-reports");
    crate::matter_commands::copy(&fixture, &root);
    ran(&root, &["migrate", "new", "initial"]);
    fs::create_dir_all(root.join("keys")).expect("keys");
    ran(
        &root,
        &[
            "matter",
            "fabric",
            "new",
            "home_fabric",
            "--root-key",
            "keys/root.pem",
        ],
    );
    root
}

/// What `jadpo` printed, when it did what `args` asked.
fn ran(root: &Path, args: &[&str]) -> String {
    let done = jadpo(root, args, false);
    assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    done.stdout
}

/// Pairs `device` as `label`, through `jadpo matter pair`: its id.
fn pair(root: &Path, url: &str, device: &Device, label: &str) -> String {
    let asked = jadpo(root, &["matter", "pair", "--label", label], true);
    let Some(Session::Matter(args)) = asked.session else {
        panic!("a pairing session: {}{}", asked.stdout, asked.stderr);
    };
    let paired = jadpo_cli::matter_devices::pair_with(&args, &device.qr_code(), &environment(root));
    assert_eq!(paired.code, 0, "{}{}", paired.stdout, paired.stderr);
    events(url, "DeviceAdded", 1, SOON)
        .iter()
        .map(|added| &added["device"])
        .find(|device| device["label"] == label)
        .and_then(|device| device["id"].as_str())
        .expect("its id")
        .to_string()
}

/// `device`'s `Matter.<cluster>.Changed` events, oldest first.
fn changes(url: &str, cluster: &str, device: &str) -> Vec<Value> {
    events(url, &format!("{cluster}.Changed"), 0, Duration::ZERO)
        .into_iter()
        .filter(|event| event["endpoint"]["device_id"] == device)
        .collect()
}

/// `device`'s first `Matter.<cluster>.Changed` event after the first
/// `after` of them that `wanted` accepts, or panics once [`SOON`] passes.
fn change(
    dev: &Dev,
    url: &str,
    (cluster, device, after): (&str, &str, usize),
    wanted: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + SOON;
    loop {
        let heard = changes(url, cluster, device);
        if let Some(event) = heard.iter().skip(after).find(|event| wanted(event)) {
            return event.clone();
        }
        assert!(
            Instant::now() < deadline,
            "`Matter.{cluster}.Changed` wasn't emitted in time: {heard:?}\n{}",
            dev.log()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The names in an event's `changed`, in order.
fn changed(event: &Value) -> Vec<&str> {
    let mut names: Vec<&str> = event["changed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    names.sort_unstable();
    names
}

/// Whether `event` says that `attribute`, and nothing else, changed.
fn only<'a>(attribute: &'a str) -> impl Fn(&Value) -> bool + 'a {
    move |event| changed(event) == [attribute]
}

/// A quantity in an event, in `unit`.
fn quantity(value: &Value, unit: &str) -> f64 {
    assert_eq!(value["unit"], unit, "{value}");
    value["value"]
        .as_str()
        .and_then(|text| text.parse().ok())
        .unwrap_or_else(|| panic!("a quantity: {value}"))
}

fn assert_celsius(value: &Value, degrees: f64) {
    let kelvin = quantity(value, "kelvin");
    assert!((kelvin - (degrees + 273.15)).abs() < 0.001, "{value}");
}

/// Every event kept of the devices, by name.
fn counts(url: &str) -> BTreeMap<String, String> {
    crate::deployable::rows(
        url,
        "SELECT event, count(*)::text FROM jadpo_outbox GROUP BY event",
    )
    .into_iter()
    .map(|row| (row[0].clone(), row[1].clone()))
    .collect()
}

/// `jadpo matter devices`, by each device's label.
fn listed(root: &Path) -> BTreeMap<String, Value> {
    let listed: Value =
        serde_json::from_str(&ran(root, &["matter", "devices", "--json"])).expect("JSON");
    listed["data"]["devices"]
        .as_array()
        .expect("the devices")
        .iter()
        .map(|device| {
            (
                device["label"].as_str().expect("a label").to_string(),
                device.clone(),
            )
        })
        .collect()
}

/// The time now, in milliseconds.
fn now_ms() -> i64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a clock past 1970");
    i64::try_from(since.as_millis()).expect("a time that fits")
}

/// Waits until each of the `count` devices has reported again.
fn heard_again(root: &Path, dev: &Dev, count: usize) {
    let since = now_ms();
    let deadline = Instant::now() + SOON;
    loop {
        let devices = listed(root);
        let heard = |device: &Value| {
            device["reachable"] == true
                && device["last_report_at"]
                    .as_str()
                    .and_then(jadpo_std::instant_millis)
                    .is_some_and(|at| at > since)
        };
        if devices.len() == count && devices.values().all(heard) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "a device wasn't heard from again: {devices:?}\n{}",
            dev.log()
        );
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Another app's controller, on a fabric of its own.
struct Another {
    runtime: jadpo_host_native::Runtime,
    controller: jadpo_matter::Controller,
}

const NODE: u64 = 0x99;

impl Another {
    /// It, with `device` paired to it too.
    fn holding(device: &mut Device) -> Another {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("a clock past 1970");
        let (fabric, _root) = jadpo_matter::new_fabric(0xFFF1, now.as_secs()).expect("a fabric");
        let controller = jadpo_matter::Controller::start(jadpo_matter::Config {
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
        .expect("the controller starts");
        device.tell("window", "window");
        let mut pairing = [0u8; 16];
        getrandom::fill(&mut pairing).expect("randomness");
        assert!(controller.pair(jadpo_matter::PairRequest {
            pairing,
            node_id: NODE,
            code: device.code(),
        }));
        let another = Another {
            runtime: jadpo_host_native::Runtime::new().expect("a runtime"),
            controller,
        };
        let happenings = another.controller.happenings();
        let paired = another.runtime.block_on(async {
            loop {
                match happenings.recv().await {
                    Some(jadpo_matter::Happening::Step { step, .. }) => {
                        if step == jadpo_matter::Step::Completing {
                            another.controller.handle().keeps(pairing, true);
                        }
                    }
                    other => return other,
                }
            }
        });
        assert!(
            matches!(paired, Some(jadpo_matter::Happening::Paired { .. })),
            "{paired:?}"
        );
        another
    }

    fn invoke(
        &self,
        (endpoint, cluster, command): (u16, u32, u32),
        fields: Vec<(u8, jadpo_matter::Tlv)>,
    ) -> jadpo_matter::Answered {
        let ask = jadpo_matter::Asking::Invoke {
            endpoint,
            cluster,
            command,
            fields,
        };
        let node = i64::try_from(NODE).expect("a small node id");
        self.runtime
            .block_on(self.controller.ask(node, ask, 10_000))
    }
}

/// The rig's plug, metering plug, thermostat, radiator valve and sensor,
/// each heard by the app on `jadpo dev`.
#[test]
fn the_rigs_devices_report_as_events() {
    if !jadpo_test::live() {
        return;
    }
    let Some(url) = timescale_database("matter-reports") else {
        return;
    };
    let root = project("rig");
    let kept = root.join("plug.device");
    let kept = kept.to_str().expect("a path that is text").to_string();
    let dev = holding(&root, &url);

    let longest = ["--max-interval", LONGEST];
    let mut plug_device = Device::start("plug", &[&longest[..], &["--keep", &kept]].concat());
    let mut metering_device = Device::start("metering_plug", &longest);
    let mut thermostat_device = Device::start("thermostat", &longest);
    let mut valve_device = Device::start("radiator_valve", &longest);
    let mut sensor_device = Device::start("sensor", &longest);
    let plug = pair(&root, &url, &plug_device, "plug");
    let metering = pair(&root, &url, &metering_device, "metering plug");
    let thermostat = pair(&root, &url, &thermostat_device, "thermostat");
    let valve = pair(&root, &url, &valve_device, "valve");
    let sensor = pair(&root, &url, &sensor_device, "sensor");

    // What each is as it joins: nothing was kept of it, so all of it is a
    // change.
    let any = |_: &Value| true;
    let first = change(&dev, &url, ("OnOff", &plug, 0), any);
    assert_eq!(first["state"]["on_off"], false, "{first}");
    assert!(changed(&first).contains(&"on_off"), "{first}");
    assert_eq!(first["endpoint"]["number"], 1, "{first}");
    let first = change(
        &dev,
        &url,
        ("ElectricalPowerMeasurement", &metering, 0),
        any,
    );
    assert_eq!(quantity(&first["state"]["active_power"], "W"), 0.0);
    let energy = change(
        &dev,
        &url,
        ("ElectricalEnergyMeasurement", &metering, 0),
        any,
    );
    assert!(
        !energy["state"]["cumulative_energy_imported"].is_null(),
        "{energy}"
    );
    for device in [&thermostat, &valve] {
        let first = change(&dev, &url, ("Thermostat", device, 0), any);
        assert!(changed(&first).contains(&"local_temperature"), "{first}");
        quantity(&first["state"]["local_temperature"], "kelvin");
    }
    let first = change(&dev, &url, ("TemperatureMeasurement", &sensor, 0), any);
    quantity(&first["state"]["measured_value"], "kelvin");
    let first = change(&dev, &url, ("RelativeHumidityMeasurement", &sensor, 0), any);
    assert!(first["state"]["measured_value"].is_string(), "{first}");
    let first = change(&dev, &url, ("PowerSource", &valve, 0), any);
    assert_eq!(first["state"]["bat_percent_remaining"], "80%", "{first}");

    // Each value the device then changes, alone.
    thermostat_device.tell("temperature 2230", "temperature");
    let warmer = change(
        &dev,
        &url,
        ("Thermostat", &thermostat, 1),
        only("local_temperature"),
    );
    assert_celsius(&warmer["state"]["local_temperature"], 22.3);
    valve_device.tell("temperature 1875", "temperature");
    let cooler = change(
        &dev,
        &url,
        ("Thermostat", &valve, 1),
        only("local_temperature"),
    );
    assert_celsius(&cooler["state"]["local_temperature"], 18.75);
    sensor_device.tell("temperature 2015", "temperature");
    let read = change(
        &dev,
        &url,
        ("TemperatureMeasurement", &sensor, 1),
        only("measured_value"),
    );
    assert_celsius(&read["state"]["measured_value"], 20.15);
    sensor_device.tell("humidity 4550", "humidity");
    let read = change(
        &dev,
        &url,
        ("RelativeHumidityMeasurement", &sensor, 1),
        only("measured_value"),
    );
    assert_eq!(read["state"]["measured_value"], "45.5%", "{read}");
    valve_device.tell("battery 38", "battery");
    let read = change(
        &dev,
        &url,
        ("PowerSource", &valve, 1),
        only("bat_percent_remaining"),
    );
    assert_eq!(read["state"]["bat_percent_remaining"], "19%", "{read}");

    // The metering plug, pressed on: its load and what it has used.
    metering_device.tell("on", "on");
    change(&dev, &url, ("OnOff", &metering, 1), only("on_off"));
    let drawing = change(
        &dev,
        &url,
        ("ElectricalPowerMeasurement", &metering, 1),
        |event| quantity(&event["state"]["active_power"], "W") > 0.0,
    );
    let watts = quantity(&drawing["state"]["active_power"], "W");
    let used = change(
        &dev,
        &url,
        ("ElectricalEnergyMeasurement", &metering, 1),
        only("cumulative_energy_imported"),
    );
    assert!(
        quantity(&used["state"]["cumulative_energy_imported"]["energy"], "J") > 0.0,
        "{used}"
    );
    metering_device.tell("off", "on");
    change(
        &dev,
        &url,
        ("ElectricalPowerMeasurement", &metering, 2),
        |event| quantity(&event["state"]["active_power"], "W") == 0.0,
    );
    // Its reading is kept in the time series, by its socket.
    let deadline = Instant::now() + SOON;
    let reading = format!(
        "SELECT (count(*) > 0)::text FROM power_reading JOIN socket ON socket.id = power_reading.socket_id WHERE power = {watts}"
    );
    while crate::deployable::rows(&url, &reading) != [["true"]] {
        assert!(
            Instant::now() < deadline,
            "the reading wasn't kept\n{}",
            dev.log()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(
        crate::deployable::rows(
            &url,
            "SELECT hypertable_name::text FROM timescaledb_information.hypertables",
        ),
        [["power_reading"]]
    );

    // Another controller switches the plug: one event, with one change.
    let theirs = Another::holding(&mut plug_device);
    let before = changes(&url, "OnOff", &plug).len();
    assert_eq!(before, 1);
    assert_eq!(
        theirs.invoke((1, 0x0006, 0x01), Vec::new()),
        jadpo_matter::Answered::Done
    );
    let switched = change(&dev, &url, ("OnOff", &plug, 1), any);
    assert_eq!(switched["state"]["on_off"], true, "{switched}");
    assert_eq!(changed(&switched), ["on_off"]);
    // Its outbox id is its own, made from its data version.
    let made = crate::deployable::rows(
        &url,
        &format!(
            "SELECT DISTINCT substring(id::text, 15, 1) FROM jadpo_outbox WHERE event LIKE '%Matter.OnOff.Changed' AND payload->'endpoint'->>'device_id' = '{plug}'"
        ),
    );
    assert_eq!(made, [["8"]]);

    // Nothing changes: each subscription goes on, and the server started
    // again opens each anew, whose first report is the whole state.
    let emitted = counts(&url);
    heard_again(&root, &dev, 5);
    assert_eq!(counts(&url), emitted);
    drop(dev);
    let dev = holding(&root, &url);
    heard_again(&root, &dev, 5);
    assert_eq!(counts(&url), emitted);
    assert!(
        !emitted
            .keys()
            .any(|name| name.ends_with("ReachabilityChanged") || name.ends_with("DeviceChanged")),
        "{emitted:?}"
    );

    // The plug stops, past its longest time without a report.
    drop(plug_device);
    let away = events(&url, "ReachabilityChanged", 1, SOON);
    assert_eq!(away, [json!({"device_id": plug, "reachable": false})]);
    let ready = dev.send("GET", "/health/ready", &[], "");
    assert_eq!(ready.status, 200, "{}", ready.text());
    assert_eq!(
        ready.json()["integrations"]["home"],
        json!({"fabric": "held", "reachable": 4, "devices": 5})
    );
    let shown = ran(&root, &["matter", "devices"]);
    assert!(
        shown.contains("5 devices: 4 reachable, 1 unreachable"),
        "{shown}"
    );
    assert!(
        shown.contains(&format!("jadpo matter devices show {}", &plug[..8])),
        "{shown}"
    );
    let shown = ran(&root, &["matter", "devices", "show", "plug"]);
    assert!(shown.contains("unreachable"), "{shown}");
    assert!(shown.contains("answered"), "{shown}");

    // Started again: off, where it was on, and with other software.
    let before = changes(&url, "OnOff", &plug).len();
    let plug_device = Device::start(
        "plug",
        &[
            &longest[..],
            &["--keep", &kept, "--switch", "off", "--software", "1.1"],
        ]
        .concat(),
    );
    let back = events(&url, "ReachabilityChanged", 2, SOON);
    assert_eq!(back[1], json!({"device_id": plug, "reachable": true}));
    let off = change(&dev, &url, ("OnOff", &plug, before), any);
    assert_eq!(off["state"]["on_off"], false, "{off}");
    assert_eq!(changed(&off), ["on_off"]);
    let other = events(&url, "DeviceChanged", 1, SOON);
    assert_eq!(other.len(), 1, "{other:?}");
    assert_eq!(other[0]["device"]["id"], json!(plug));
    assert_eq!(other[0]["device"]["software_version"], "1.1");
    assert_eq!(other[0]["device"]["label"], "plug");
    let deadline = Instant::now() + SOON;
    let kept_off =
        format!("SELECT \"on\"::text FROM socket WHERE (endpoint->>'device_id') = '{plug}'");
    while crate::deployable::rows(&url, &kept_off) != [["false"]] {
        assert!(
            Instant::now() < deadline,
            "the socket's record isn't off\n{}",
            dev.log()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(listed(&root)["plug"]["reachable"], true);

    // Another app removes this one from the plug.
    let ours = plug_device.fabrics_until(|fabrics| fabrics.len() == 2, SOON);
    let index = ours
        .iter()
        .find(|fabric| fabric["node_id"] != format!("{NODE:016X}"))
        .and_then(|fabric| fabric["index"].as_u64())
        .expect("the index of the app's fabric on the plug");
    // Its session with the plug ended when that was stopped, so the first
    // it sends may find no answer.
    let deadline = Instant::now() + SOON;
    while matches!(
        theirs.invoke(
            (0, 0x003E, 0x0A),
            vec![(0, jadpo_matter::Tlv::Unsigned(index))],
        ),
        jadpo_matter::Answered::Unreachable | jadpo_matter::Answered::Lost
    ) {
        assert!(Instant::now() < deadline, "the plug doesn't answer");
    }
    let gone = events(&url, "DeviceRemoved", 1, SOON);
    assert_eq!(gone, [json!({"device_id": plug, "reason": "left"})]);
    assert!(!listed(&root).contains_key("plug"));
    drop(dev);
}

/// A presence and light sensor: someone coming and going is an event each,
/// and so is the light, a dark room told from no reading; its hold time and
/// sensitivity are written and read back. One paired by a release that knew
/// none of its clusters is known by them once it answers, not paired again,
/// and its record reads before that.
#[test]
fn a_presence_sensor_reports_and_one_an_earlier_release_paired_does_too() {
    if !jadpo_test::live() {
        return;
    }
    let Some(url) = timescale_database("matter-presence") else {
        return;
    };
    let root = project("presence");
    let kept = root.join("sensor.device");
    let kept = kept.to_str().expect("a path that is text").to_string();
    let dev = holding(&root, &url);
    let flags = ["--max-interval", LONGEST, "--keep", &kept];
    let mut device = Device::start("presence_sensor", &flags);
    let sensor = pair(&root, &url, &device, "hall");
    let any = |_: &Value| true;
    let presence = |after: usize| change(&dev, &url, ("OccupancySensing", &sensor, after), any);
    let light = |after: usize| change(&dev, &url, ("IlluminanceMeasurement", &sensor, after), any);

    let asked = device.said("locating");
    let first = presence(0);
    assert_eq!(first["state"]["occupancy"], json!([]), "{first}");
    assert_eq!(first["state"]["hold_time_limits"]["hold_time_max"], "PT5M");
    let first = light(0);
    assert_eq!(quantity(&first["state"]["measured_value"], "lx"), 100.0);
    assert_eq!(first["endpoint"]["number"], 2, "{first}");

    device.tell("occupied 1", "occupied");
    let there = presence(1);
    assert_eq!(there["state"]["occupancy"], json!(["occupied"]), "{there}");
    assert_eq!(changed(&there), ["occupancy"]);
    device.tell("occupied 0", "occupied");
    assert_eq!(presence(2)["state"]["occupancy"], json!([]));

    // Where people are, from the sensor's own way of saying it.
    let place = |person: &Value| {
        assert_eq!(person["across"]["unit"], "metre", "{person}");
        (
            person["number"].as_i64().expect("a number"),
            quantity(&person["across"], "metre"),
            quantity(&person["away"], "metre"),
        )
    };
    assert_eq!(asked, 3_600, "it is asked for as long as it may be");
    device.tell("people 4,-231,667 0,141,100", "people");
    let placed = events(&url, "PositionsChanged", 1, SOON);
    assert_eq!(placed[0]["endpoint"]["device_id"], sensor.as_str());
    assert_eq!(placed[0]["endpoint"]["number"], 1);
    let people = placed[0]["people"].as_array().expect("people");
    let people: Vec<_> = people.iter().map(place).collect();
    assert_eq!(people, [(0, 1.41, 1.0), (4, -2.31, 6.67)]);
    // The same again isn't news, and no one is an empty list.
    device.tell("people 0,141,100 4,-231,667", "people");
    std::thread::sleep(Duration::from_secs(2));
    device.tell("people", "people");
    let placed = events(&url, "PositionsChanged", 2, SOON);
    assert_eq!(placed.len(), 2, "{placed:?}");
    assert_eq!(placed[1]["people"], json!([]));

    // Too dark to measure is 0 lux, and no reading is none.
    device.tell("light 0", "light");
    let dark = light(1);
    assert_eq!(quantity(&dark["state"]["measured_value"], "lx"), 0.0);
    device.tell("light -1", "light");
    assert!(light(2)["state"]["measured_value"].is_null());

    for setting in ["hold", "sense"] {
        let set = dev.send("POST", &format!("/sensors/{sensor}/{setting}"), &[], "");
        assert_eq!(set.status, 204, "{}\n{}", set.text(), dev.log());
    }
    let read = |cluster: &str, attribute: &str| -> Value {
        let read: Value = serde_json::from_str(&ran(
            &root,
            &["matter", "read", "hall", "1", cluster, attribute, "--json"],
        ))
        .expect("JSON");
        read["data"]["attributes"][0]["value"].clone()
    };
    assert_eq!(read("occupancy_sensing", "hold_time"), 30);
    assert_eq!(read("0x0080", "0"), 2);
    let shown = ran(&root, &["matter", "read", "hall", "1", "occupancy_sensing"]);
    assert!(shown.contains("hold_time_limits"), "{shown}");
    assert!(shown.contains("feature_map"), "{shown}");
    let none = jadpo(&root, &["matter", "read", "hall", "1", "on_off"], false);
    assert_eq!(none.code, 1, "{}", none.stdout);
    assert!(none.stderr.contains("no such cluster"), "{}", none.stderr);

    // As an earlier release kept it: its clusters by number alone.
    drop(dev);
    drop(device);
    let known = "SELECT record::text FROM jadpo_matter_devices";
    let mut record: Value =
        serde_json::from_str(&crate::deployable::rows(&url, known)[0][0]).expect("its record");
    for endpoint in record["endpoints"].as_array_mut().expect("its endpoints") {
        for cluster in endpoint["clusters"].as_array_mut().expect("its clusters") {
            let number = match cluster.as_str() {
                Some("occupancy_sensing") => 0x0406,
                Some("illuminance_measurement") => 0x0400,
                Some("boolean_state_configuration") => 0x0080,
                _ => continue,
            };
            *cluster = json!({"tag": "other", "value": number});
        }
        let features = endpoint["features"].as_object_mut().expect("its features");
        for name in [
            "occupancy_sensing",
            "illuminance_measurement",
            "boolean_state_configuration",
        ] {
            assert!(features.remove(name).is_some(), "{name}");
        }
    }
    crate::deployable::rows(
        &url,
        &format!(
            "WITH kept AS (UPDATE jadpo_matter_devices SET record = '{record}' RETURNING 1), gone AS (DELETE FROM jadpo_matter_state RETURNING 1) SELECT count(*)::text FROM kept"
        ),
    );
    let before = changes(&url, "OccupancySensing", &sensor).len();
    let dev = holding(&root, &url);
    let seen = dev.send("GET", &format!("/sensors/{sensor}"), &[], "");
    assert_eq!(seen.status, 200, "{}\n{}", seen.text(), dev.log());
    assert_eq!(seen.json(), json!({"parts": 2}));
    let mut device = Device::start("presence_sensor", &flags);
    device.said("locating");
    let known = events(&url, "DeviceChanged", 1, SOON);
    let endpoint = &known[0]["device"]["endpoints"][0];
    assert_eq!(endpoint["features"]["occupancy_sensing"], json!(["radar"]));
    change(&dev, &url, ("OccupancySensing", &sensor, before), any);
    device.tell("occupied 1", "occupied");
    let there = change(&dev, &url, ("OccupancySensing", &sensor, before + 1), any);
    assert_eq!(there["state"]["occupancy"], json!(["occupied"]), "{there}");
    device.tell("people 1,-5,70", "people");
    let placed = events(&url, "PositionsChanged", 3, SOON);
    let one = placed[2]["people"].as_array().expect("people");
    assert_eq!(one.iter().map(place).collect::<Vec<_>>(), [(1, -0.05, 0.7)]);
}

/// A simulated device reports as one on the network does: what it is as
/// it joins, then each change a command makes, and nothing for a command
/// that changes nothing.
#[test]
fn a_simulated_device_on_jadpo_dev_reports_what_its_commands_change() {
    if !jadpo_test::live() {
        return;
    }
    let Some(url) = timescale_database("matter-simulated") else {
        return;
    };
    let root = project("simulated");
    let dev = holding(&root, &url);
    ran(
        &root,
        &[
            "matter",
            "simulate",
            "on_off_plug_in_unit",
            "--label",
            "plug",
        ],
    );
    let added = events(&url, "DeviceAdded", 1, SOON);
    let plug = added[0]["device"]["id"].as_str().expect("its id");
    let first = change(&dev, &url, ("OnOff", plug, 0), |_| true);
    assert_eq!(first["state"]["on_off"], false, "{first}");

    let deadline = Instant::now() + SOON;
    let socket = loop {
        if let [row] = crate::deployable::rows(&url, "SELECT id::text FROM socket").as_slice() {
            break row[0].clone();
        }
        assert!(
            Instant::now() < deadline,
            "the plug's socket wasn't added\n{}",
            dev.log()
        );
        std::thread::sleep(Duration::from_millis(200));
    };
    for _ in 0..2 {
        let on = dev.send("POST", &format!("/sockets/{socket}/on"), &[], "");
        assert_eq!(on.status, 204, "{}\n{}", on.text(), dev.log());
    }
    let switched = changes(&url, "OnOff", plug);
    assert_eq!(switched.len(), 2, "{switched:?}");
    assert_eq!(switched[1]["state"]["on_off"], true);
    assert_eq!(changed(&switched[1]), ["on_off"]);
    let shown = ran(&root, &["matter", "devices"]);
    assert!(shown.contains("1 device: 1 reachable"), "{shown}");
}
