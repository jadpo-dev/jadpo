//! `jadpo thread` (area 14, "`jadpo thread`"; chunk MT15): what it prints
//! in each state of the app's radio, what it refuses, and, over
//! OpenThread's simulated radio, a running app's own: refused as the app
//! starts, on its network, lost, and in use again with no restart, with
//! `/health/ready` following it and nothing secret in any of it.
//!
//! The last needs `--features radio`, which takes CMake and libclang to
//! build, and PostgreSQL:
//!
//! ```text
//! cargo test -p jadpo-cli --features radio --test integration thread_radio
//! ```

use jadpo_cli::thread_radio::{data, screen};
use jadpo_matter::border_router::BorderRouter;
use jadpo_term::{Mode, Style};
use serde_json::{Value, json};

use crate::matter_devices::{jadpo, project};

type Searched = Result<Vec<BorderRouter>, String>;

fn shown(radio: &Value, devices: &Value, routers: Option<&Searched>) -> String {
    let thread = json!({"connection": "home", "radio": radio, "devices": devices});
    screen(&thread, routers).render(&Style::new(Mode::Plain))
}

fn devices(radio: u64, router: u64, unreachable: u64) -> Value {
    json!({
        "reached": radio + router,
        "through_radio": radio,
        "through_border_router": router,
        "unreachable": unreachable,
    })
}

/// While the radio isn't on its network nobody knows which way.
fn devices_somehow(reached: u64, unreachable: u64) -> Value {
    json!({
        "reached": reached,
        "through_radio": null,
        "through_border_router": null,
        "unreachable": unreachable,
    })
}

const RADIO: &str = "/dev/serial/by-id/usb-Nordic_Semiconductor_nRF52840-if00";

fn radio(state: &str, role: Option<&str>, reason: Option<(&str, &str)>) -> Value {
    let known = !["opening", "refused"].contains(&state);
    json!({
        "device": RADIO,
        "state": state,
        "firmware": known.then_some("OPENTHREAD/20261201; NRF52840"),
        "network": known.then(|| json!({"name": "jadpo-4f1e", "channel": 15, "pan_id": 0x4f1e})),
        "role": role,
        "reason": reason.map(|(reason, _)| reason),
        "next": reason.map(|(_, next)| next),
    })
}

#[test]
fn each_state_of_the_radio_has_its_screen() {
    let on = [
        "  radio: /dev/serial/by-id/usb-Nordic_Semiconductor_nRF52840-if00",
        "  firmware: OPENTHREAD/20261201; NRF52840",
        "  network: jadpo-4f1e · channel 15 · PAN 0x4f1e",
    ];
    let is = |radio: Value, devices: Value, expected: &[&str]| {
        let mut lines = expected.join("\n");
        lines.push('\n');
        assert_eq!(shown(&radio, &devices, None), lines);
    };
    let [device, firmware, network] = on;
    is(
        radio("joined", Some("router"), None),
        devices(4, 2, 0),
        &[
            device,
            firmware,
            network,
            "  role: router",
            "  devices: 6 reached · 4 through the radio · 2 through a border router",
            "",
            "thread up: router, 6 devices",
        ],
    );
    is(
        radio("joined", Some("leader"), None),
        devices(1, 0, 1),
        &[
            device,
            firmware,
            network,
            "  role: leader",
            "  devices: 1 reached · 1 through the radio · 1 unreachable",
            "",
            "thread up: leader, 2 devices, 1 unreachable",
            "",
            "next: jadpo matter devices  says which don't answer",
        ],
    );
    is(
        radio("joined", Some("leader"), None),
        devices(0, 0, 0),
        &[
            device,
            firmware,
            network,
            "  role: leader",
            "  devices: none on Thread yet",
            "",
            "thread up: leader, no devices",
            "",
            "next: jadpo matter pair  pairs a device",
        ],
    );
    is(
        radio("opening", None, None),
        devices_somehow(0, 0),
        &[
            device,
            "  devices: none on Thread yet",
            "",
            "radio opening: home, no devices",
            "",
            "next: jadpo thread  shows the network once it is on it",
        ],
    );
    is(
        radio("joining", None, None),
        devices_somehow(2, 0),
        &[
            device,
            firmware,
            network,
            "  devices: 2 reached",
            "",
            "thread joining: home, 2 devices",
            "",
            "next: jadpo thread  shows the network once it is on it",
        ],
    );
    // Which is what the app holding the port already gives another program.
    let busy = (
        "Another program is using it.",
        "Stop that program, or give Jadpo a radio of its own",
    );
    is(
        radio("refused", None, Some(busy)),
        devices_somehow(0, 1),
        &[
            device,
            "  reason: Another program is using it.",
            "  next: Stop that program, or give Jadpo a radio of its own",
            "  devices: 0 reached · 1 unreachable",
            "",
            "radio refused: home, 1 device, 1 unreachable",
        ],
    );
    let gone = (
        "There is no such device.",
        "Check that the radio is plugged in",
    );
    for state in ["lost", "stopped"] {
        is(
            radio(state, None, Some(gone)),
            devices_somehow(2, 0),
            &[
                device,
                firmware,
                network,
                "  reason: There is no such device.",
                "  next: Check that the radio is plugged in",
                "  devices: 2 reached",
                "",
                &format!("radio {state}: home, 2 devices"),
            ],
        );
    }
}

/// Jadpo as its network's border router (area 11, "Jadpo as a border
/// router"; chunk MT17): in its role only while it is one.
#[test]
fn a_border_router_says_so_and_what_it_announces() {
    let router = |state: &str, routing: Value| {
        let mut radio = radio(state, Some("router"), None);
        radio["border_router"] = routing;
        shown(&radio, &devices(1, 0, 0), None)
    };
    let lines = |shown: &str| -> Vec<String> {
        let said = shown.lines().skip(3).map(str::to_string);
        said.filter(|line| !line.is_empty() && !line.starts_with("  devices:"))
            .collect()
    };
    let announcing = |range: Option<&str>| {
        json!({
            "state": "announcing",
            "interface": "eth0",
            "route": "fded:1e33:f167:1::/64",
            "range": range,
            "reason": null,
            "next": null,
        })
    };
    let route = "  route: fded:1e33:f167:1::/64 · announced on eth0";
    let is = "  role: router · border router";
    assert_eq!(
        lines(&router("joined", announcing(None))),
        [is, route, "thread up: router, 1 device"]
    );
    assert_eq!(
        lines(&router(
            "joined",
            announcing(Some("fd01:2345:6789:cdef::/64"))
        )),
        [
            is,
            route,
            "  range: fd01:2345:6789:cdef::/64 · given to eth0",
            "thread up: router, 1 device"
        ]
    );
    let quiet = |state: &str| {
        json!({
            "state": state,
            "interface": null,
            "route": null,
            "range": null,
            "reason": null,
            "next": null,
        })
    };
    for state in ["idle", "looking"] {
        assert_eq!(
            lines(&router("joined", quiet(state))),
            ["  role: router", "thread up: router, 1 device"]
        );
    }
    assert_eq!(
        lines(&router("joined", quiet("another"))),
        [
            "  role: router",
            "  route: by another border router",
            "thread up: router, 1 device"
        ]
    );
    let mut waiting = quiet("waiting");
    waiting["reason"] = json!("This machine is on several networks.");
    waiting["next"] = json!("Name the home's with `interface:` in the Matter connection");
    assert_eq!(
        lines(&router("joined", waiting)),
        [
            "  role: router",
            "  reason: This machine is on several networks.",
            "  next: Name the home's with `interface:` in the Matter connection",
            "border router waiting: router, 1 device"
        ]
    );
    // Which devices the home's network finds, once there is one.
    let publishing = |mut routing: Value, devices: u32, elsewhere: u32| {
        routing["published"] = json!({
            "devices": devices,
            "elsewhere": elsewhere,
            "reason": null,
            "next": null,
        });
        routing
    };
    let published = |routing: Value| {
        let lines = lines(&router("joined", routing));
        lines
            .into_iter()
            .find(|line| line.starts_with("  published:"))
    };
    for (devices, elsewhere, expected) in [
        (0, 0, None),
        (1, 0, Some("  published: 1 device on eth0")),
        (
            4,
            1,
            Some("  published: 4 devices on eth0 · 1 by another machine"),
        ),
        (
            0,
            2,
            Some("  published: 0 devices on eth0 · 2 by another machine"),
        ),
    ] {
        let said = published(publishing(announcing(None), devices, elsewhere));
        assert_eq!(said.as_deref(), expected);
    }
    let by_another = published(publishing(quiet("another"), 2, 0));
    assert_eq!(by_another.as_deref(), Some("  published: 2 devices"));
    let mut taken = publishing(announcing(None), 0, 0);
    taken["published"]["reason"] = json!("Another program on this machine keeps it to itself.");
    taken["published"]["next"] = json!("Find it with `ss -ulpn 'sport = 5353'`");
    assert_eq!(
        lines(&router("joined", taken)),
        [
            is,
            route,
            "  reason: Another program on this machine keeps it to itself.",
            "  next: Find it with `ss -ulpn 'sport = 5353'`",
            "devices not published: router, 1 device"
        ]
    );
    // What passes between the two networks, by number.
    let passing = |to: u32, from: u32, refused: Value, nat64: Value| {
        let mut routing = announcing(None);
        routing["passing"] = json!({
            "open": true,
            "to_devices": to,
            "from_devices": from,
            "refused": refused,
            "nat64": nat64,
            "nat64_elsewhere": false,
            "reason": null,
            "next": null,
        });
        routing
    };
    let none = json!({"elsewhere": 0, "not_matter": 0, "here": 0, "too_many": 0, "broken": 0});
    let all = json!({"elsewhere": 3, "not_matter": 12, "here": 1, "too_many": 40, "broken": 2});
    let nat64 = json!({"range": "fd12:3456:789a:64::/96", "sessions": 1});
    assert_eq!(
        lines(&router("joined", passing(0, 0, none.clone(), Value::Null))),
        [
            is,
            route,
            "  passed: 0 to devices · 0 from them",
            "thread up: router, 1 device"
        ]
    );
    assert_eq!(
        lines(&router("joined", passing(214, 198, all, nat64))),
        [
            is,
            route,
            "  passed: 214 to devices · 198 from them",
            "  refused: 3 to or from elsewhere · 12 not Matter's · 1 to this machine · 40 too many at once · 2 broken",
            "  nat64: fd12:3456:789a:64::/96 · 1 session",
            "thread up: router, 1 device"
        ]
    );
    let mut closed = passing(0, 0, none.clone(), Value::Null);
    closed["passing"]["open"] = json!(false);
    closed["passing"]["nat64_elsewhere"] = json!(true);
    closed["passing"]["reason"] = json!("This machine has no IPv6 address on `eth0`.");
    closed["passing"]["next"] = json!("Set `net.ipv6.conf.eth0.accept_ra=2` with `sysctl`");
    assert_eq!(
        lines(&router("joined", closed)),
        [
            is,
            route,
            "  nat64: by another border router",
            "  reason: This machine has no IPv6 address on `eth0`.",
            "  next: Set `net.ipv6.conf.eth0.accept_ra=2` with `sysctl`",
            "nothing passed on: router, 1 device"
        ]
    );
    // More address ranges there than are passed between.
    let mut crowded = passing(0, 0, none, Value::Null);
    crowded["passing"]["reason"] = json!("This machine has addresses in more than 3 ranges.");
    crowded["passing"]["next"] = json!("Look for the ranges nobody set up");
    let crowded = lines(&router("joined", crowded)).join("\n");
    assert!(crowded.contains("  passed: "), "{crowded}");
    assert!(
        crowded.ends_with("\nnot every machine reached: router, 1 device"),
        "{crowded}"
    );
    // What it last announced is no news once the radio is off its network.
    let lost = router("lost", announcing(None));
    assert!(
        !lost.contains("route: fd") && !lost.contains("border router ·"),
        "{lost}"
    );
}

#[test]
fn an_app_with_no_radio_shows_the_border_routers() {
    let one = |name: &str, network: Option<&str>| BorderRouter {
        name: name.to_string(),
        network: network.map(str::to_string),
    };
    let found = Ok(vec![
        one("Example Border Router #1A2B", Some("Example")),
        one("Hall hub", None),
    ]);
    let said = shown(&Value::Null, &devices(0, 3, 0), Some(&found));
    assert_eq!(
        said,
        "  border router                network\n  Example Border Router #1A2B  Example\n  Hall hub                     –\n\n2 border routers: home has no radio, 3 devices\n"
    );
    let none = Ok(Vec::new());
    let said = shown(&Value::Null, &devices(0, 0, 0), Some(&none));
    assert_eq!(said, "No border routers: home has no radio, no devices\n");
    let failed = Err("mDNS on eth0 can't start: Permission denied".to_string());
    let said = shown(&Value::Null, &devices(0, 1, 0), Some(&failed));
    assert!(said.contains("mDNS on eth0 can't start"), "{said}");

    let thread = json!({"connection": "home", "radio": null, "devices": devices(0, 3, 0)});
    let given = data(&thread, Some(&found));
    assert_eq!(
        given["border_routers"],
        json!([
            {"name": "Example Border Router #1A2B", "network": "Example"},
            {"name": "Hall hub", "network": null},
        ])
    );
    assert_eq!(given["search_failed"], Value::Null);
    let given = data(&thread, Some(&failed));
    assert_eq!(given["border_routers"], Value::Null);
    assert!(given["search_failed"].is_string(), "{given}");
}

#[test]
fn it_says_what_it_needs_by_its_own_name() {
    let root = project("thread-alone", false);
    let said = jadpo(&root, &["thread"], false);
    assert_eq!(said.code, 1, "{}{}", said.stdout, said.stderr);
    let said = format!("{}{}", said.stdout, said.stderr);
    for words in [
        "No `jadpo dev` is running for this project",
        "`jadpo thread` asks the running app",
        "Start `jadpo dev`, then run `jadpo thread` again",
        "matter.unavailable",
    ] {
        assert!(said.contains(words), "{said}");
    }
    for (given, words) in [
        (&["thread", "--stdout"][..], "takes no `--stdout`"),
        (
            &["thread", "--deployable", "nothing"],
            "isn't one of the app's deployables",
        ),
        (&["thread", "up"], "isn't something `jadpo thread` does"),
    ] {
        let said = jadpo(&root, given, false);
        let said = format!("{}{}", said.stdout, said.stderr);
        assert!(said.contains(words), "{said}");
        assert!(said.contains("cli.thread_arguments"), "{said}");
    }
}

#[cfg(all(unix, feature = "radio"))]
mod running {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use serde_json::Value;

    use crate::http::Dev;
    use crate::matter_bluetooth::{dataset, set, shows, with_radio};
    use crate::matter_devices::{holding, jadpo};

    /// Forming the network again as its leader takes OpenThread half of it.
    const A_MINUTE: Duration = Duration::from_secs(60);

    fn health(dev: &Dev) -> Value {
        dev.send("GET", "/health/ready", &[], "").json()["integrations"]["home"].clone()
    }

    /// Longer than each of the server's workers gives its last answer again
    /// for, so that what every answer has said for this long is so.
    const STEADY: Duration = Duration::from_millis(1_500);

    /// Waits until `/health/ready` says that the radio is `word`, and no
    /// worker says otherwise: how long until the first of those.
    fn until(dev: &Dev, word: &str) -> Duration {
        let began = Instant::now();
        let mut since = None;
        loop {
            let home = health(dev);
            if home["radio"] == word {
                let first = *since.get_or_insert_with(Instant::now);
                if first.elapsed() > STEADY {
                    return first - began;
                }
            } else {
                since = None;
            }
            assert!(
                since.is_some() || began.elapsed() < A_MINUTE,
                "not `{word}` but {home}\n{}",
                dev.log()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// What `jadpo logs` reads of the `jadpo dev` at `root`.
    fn logged(root: &Path) -> String {
        std::fs::read_to_string(root.join("build/dev/telemetry/logs.jsonl")).unwrap_or_default()
    }

    fn copied(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).expect("a folder");
        for entry in std::fs::read_dir(from).expect("a folder") {
            let entry = entry.expect("an entry");
            let into = to.join(entry.file_name());
            if entry.path().is_dir() {
                copied(&entry.path(), &into);
            } else {
                std::fs::copy(entry.path(), into).expect("copied");
            }
        }
    }

    /// One test, since a process has one OpenThread.
    #[test]
    fn it_shows_a_running_apps_radio_and_network_as_they_come_and_go() {
        if !jadpo_test::live() {
            return;
        }
        let air = crate::simulated::Air::new(6);
        let mut own = air.radio(1);
        let root = with_radio("thread-status");
        let waiting = root.with_extension("standby");
        let _ = std::fs::remove_dir_all(&waiting);
        // The radio's name, as udev gives one while it is plugged in.
        let name = root.join("radio");
        let dataset = dataset();
        set(
            &root,
            &format!(
                "THREAD_DATASET=\"{dataset}\"\nTHREAD_RADIO=\"{}\"\n",
                name.display()
            ),
        );
        copied(&root, &waiting);
        let server = jadpo_test::database::server().expect("a PostgreSQL server");
        let url = server.create_database("matter").expect("a database");
        let mut all = String::new();
        let mut thread = |root: &Path, args: &[&str]| {
            let said = jadpo(root, &[&["thread"], args].concat(), false);
            all.push_str(&said.stdout);
            all.push_str(&said.stderr);
            (said.code, format!("{}{}", said.stdout, said.stderr))
        };

        // Not plugged in as the app starts, which runs without it.
        let dev = holding(&root, &url);
        until(&dev, "refused");
        let (code, said) = thread(&root, &[]);
        assert_eq!(code, 0, "{said}");
        for words in [
            "  reason: There is no such device.\n",
            "  next: Connect the radio, or give the setting its serial device's name\n",
            "radio refused: home, no devices\n",
        ] {
            assert!(said.contains(words), "{said}");
        }
        // A standby has looked too, though it runs no radio.
        let standby = Dev::start_on(&waiting, &url);
        let began = Instant::now();
        while !logged(&waiting).contains("matter.radio_refused") {
            assert!(began.elapsed() < A_MINUTE, "{}", logged(&waiting));
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(health(&standby)["fabric"], "standby");
        assert_eq!(health(&standby)["radio"], Value::Null);
        let (code, said) = thread(&waiting, &[]);
        assert_eq!(code, 1, "{said}");
        assert!(said.contains("waits as a standby"), "{said}");
        drop(standby);

        // Plugged in, and on the network the dataset describes.
        std::os::unix::fs::symlink(own.path(), &name).expect("a name");
        until(&dev, "joined");
        let (code, said) = thread(&root, &["--json"]);
        assert_eq!(code, 0, "{said}");
        let given: Value = serde_json::from_str(&said).expect("JSON");
        let given = &given["data"];
        let pan_id = given["radio"]["network"]["pan_id"].as_u64().expect("a PAN");
        let pan_id = format!("{pan_id:04x}");
        assert!(dataset.contains(&format!("0102{pan_id}")), "{given}");
        assert_eq!(given["radio"]["role"], "leader", "{given}");
        let (_, said) = thread(&root, &[]);
        let network = format!("  network: jadpo-{pan_id} · channel ");
        for words in [
            &format!("  radio: {}\n", name.display()),
            "  firmware: OPENTHREAD/",
            &network,
            &format!(" · PAN 0x{pan_id}\n"),
            "  role: leader\n",
            "\nthread up: leader, no devices\n",
        ] {
            assert!(said.contains(words), "no `{words}` in\n{said}");
        }

        // Asking takes nothing from the app that has the radio.
        assert_eq!(health(&dev)["radio"], "joined", "{}", logged(&root));

        own.stop();
        until(&dev, "lost");
        let (code, said) = thread(&root, &[]);
        assert_eq!(code, 0, "{said}");
        for words in [&network, "  next: Check that", "radio lost: home"] {
            assert!(said.contains(words), "no `{words}` in\n{said}");
        }
        own.start();
        let back = until(&dev, "joined");
        assert!(back < A_MINUTE, "{back:?}");
        let (_, said) = thread(&root, &[]);
        assert!(said.contains("\nthread up: leader, no devices\n"), "{said}");

        for shown in [&all, &dev.log(), &logged(&root), &health(&dev).to_string()] {
            assert!(!shows(shown, &dataset), "{shown}");
        }
        // Strangers may read the one word, and no more.
        let mut home = health(&dev);
        let fields = home.as_object_mut().expect("a record");
        fields.retain(|name, _| !["fabric", "reachable", "devices", "radio"].contains(&&**name));
        assert!(fields.is_empty(), "{fields:?}");
    }
}
