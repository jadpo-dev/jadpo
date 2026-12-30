//! A Matter connection (area 11, "Matter devices"; chunk MT1): it reads
//! its fabric's keys from a `Matter.Fabric` setting, which is always
//! secret and which code can never read; it may list the domains that
//! call it, a label of at most 32 characters and the network interface
//! devices are found on, and whether test devices may join (chunk MT2),
//! which the access record keeps so letting them in needs an acceptance;
//! an app has at most one; its devices are kept in the events store; and
//! the keys later chunks build are refused as not built yet.

use crate::support;

use jadpo_db::Layout;

const CONFIG: &str = "config {\n    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.\n    home_fabric: Matter.Fabric\n    other_fabric: Matter.Fabric\n    home_interface: Text\n    home_url: Url\n    /// The Wi-Fi network new devices join.\n    home_wifi_name: Text\n    home_wifi_password: Text { secret: true }\n    /// The Thread network new devices join.\n    home_thread_dataset: Matter.ThreadDataset\n    /// The serial device of Jadpo's own Thread radio.\n    thread_radio: FilePath\n}\n";

const LAMP: &str = "/// A lamp.\nentity Lamp {\n    id: Uuid\n    on: Bool\n\n    policy: {\n        read: [Access.authenticated]\n    }\n}\n";

const HOME: &str = "            driver: Driver.matter\n            fabric: config.home_fabric\n            domains: [lighting]\n";

/// Each problem of an app whose connection `home` holds `home`, with
/// `more` connections after it and `events` as its events section.
fn problems_with(home: &str, more: &str, events: &str) -> Vec<String> {
    problems_beside(home, more, events, &[])
}

/// The same, with `extra` files beside the app's.
fn problems_beside(home: &str, more: &str, events: &str, extra: &[(&str, &str)]) -> Vec<String> {
    let app = format!(
        "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{home}        }}\n{more}    }}\n{events}}}\n"
    );
    let mut files = vec![
        ("app.jadpo", app.as_str()),
        ("config.jadpo", CONFIG),
        ("domains/lighting/entities/lamp.jadpo", LAMP),
    ];
    files.extend_from_slice(extra);
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| {
            !["layout.unused_declaration", "config.unused"]
                .iter()
                .any(|rule| problem.contains(&format!(" {rule}:")))
                && !problem.contains(" migration.")
                && !problem.contains(" record.")
        })
        .collect()
}

fn problems(home: &str) -> Vec<String> {
    problems_with(home, "", "    events: {\n        store: main\n    }\n")
}

#[test]
fn a_matter_connection_reads_its_fabric_from_a_setting() {
    assert_eq!(problems(HOME), Vec::<String>::new());
    let labelled = format!(
        "{HOME}            label: \"Willow Lane house\"\n            interface: \"eth0\"\n"
    );
    assert_eq!(problems(&labelled), Vec::<String>::new());
    let from_setting = format!("{HOME}            interface: config.home_interface\n");
    assert_eq!(problems(&from_setting), Vec::<String>::new());
}

#[test]
fn a_matter_connections_settings_are_checked() {
    let cases: Vec<(String, &str)> = vec![
        (
            HOME.replace("            fabric: config.home_fabric\n", ""),
            "app.jadpo connection.key_missing: `home` doesn't say which fabric it runs",
        ),
        (
            HOME.replace("config.home_fabric", "config.home_url"),
            "app.jadpo connection.value_invalid: `home`'s `fabric:` must be a `Matter.Fabric` setting",
        ),
        (
            HOME.replace("config.home_fabric", "\"jadpo-matter-fabric:1:AQID\""),
            "app.jadpo connection.value_invalid: `home`'s `fabric:` must be a `Matter.Fabric` setting",
        ),
        (
            format!(
                "{HOME}            label: \"A label much longer than thirty-two characters\"\n"
            ),
            "app.jadpo connection.value_invalid: `home`'s `label:` is longer than 32 characters",
        ),
        (
            format!("{HOME}            label: config.home_interface\n"),
            "app.jadpo connection.value_invalid: `home`'s `label:` must be a name, written out",
        ),
        (
            format!("{HOME}            interface: \"eth 0\"\n"),
            "app.jadpo connection.value_invalid: `home`'s `interface:` isn't an interface's name",
        ),
        (
            format!("{HOME}            interface: config.home_url\n"),
            "app.jadpo connection.value_invalid: `home`'s `interface:` must be text",
        ),
        (
            HOME.replace("[lighting]", "[lightning]"),
            "app.jadpo connection.value_invalid: `home` lists `lightning`, which isn't a domain",
        ),
        (
            format!("{HOME}            fabrik: config.home_interface\n"),
            "app.jadpo connection.key_invalid: A connection with `driver: Driver.matter` takes no `fabrik:`",
        ),
    ];
    for (home, expected) in cases {
        assert_eq!(problems(&home), [expected], "{home}");
    }
}

const EVENTS: &str = "    events: {\n        store: main\n    }\n";

/// A schedule that looks at the fabric's devices each night.
const LOOKING: [(&str, &str); 3] = [
    (
        "policy.jadpo",
        "use lighting\n\npolicy {\n    actions: {\n        lighting.look_devices: [Access.system]\n    }\n}\n",
    ),
    (
        "domains/lighting/actions/look_devices.jadpo",
        "use app { home }\n\n/// Looks at the fabric's devices.\naction look_devices() -> Unit {\n    var page: Page<Matter.Device> = home.devices.list()\n    if (list.count(page.items) == 0) {\n        return\n    }\n}\n",
    ),
    (
        "domains/lighting/schedules/look_nightly.jadpo",
        "use lighting/actions { look_devices }\n\n/// Looks at the devices each night.\nschedule look_nightly {\n    every: 1d\n    run: look_devices()\n}\n",
    ),
];

/// `border_router: true` on a connection no deployable reaches would do
/// nothing, so it is refused (area 11, "Jadpo as a border router"): an
/// action nothing runs doesn't reach it, and a schedule that runs it, or
/// the devices' reports, does.
#[test]
fn a_border_router_nothing_reaches_is_refused() {
    let given = |flag: &str| {
        format!(
            "{HOME}            thread: {{\n                dataset: config.home_thread_dataset\n                radio: config.thread_radio\n                border_router: {flag}\n            }}\n"
        )
    };
    let unused = "app.jadpo connection.border_router_unused: `home` makes Jadpo a border router, and no code the app runs reaches `home`";
    assert_eq!(problems(&given("true")), [unused]);
    assert_eq!(problems(&given("false")), Vec::<String>::new());
    // The action alone, which nothing runs.
    assert_eq!(
        problems_beside(&given("true"), "", EVENTS, &LOOKING[..2]),
        [unused]
    );
    assert_eq!(
        problems_beside(&given("true"), "", EVENTS, &LOOKING),
        Vec::<String>::new()
    );
    // The devices' reports, which the deployable running subscribers takes.
    let receiving = format!(
        "{EVENTS}    receiving: {{\n        home: {{\n            events: [Matter.OnOff.Changed]\n        }}\n    }}\n"
    );
    let found = problems_beside(&given("true"), "", &receiving, &[]);
    assert!(
        !found
            .iter()
            .any(|problem| problem.contains(" connection.border_router_unused:")),
        "{found:#?}"
    );
}

/// `border_router: true` makes Jadpo the border router of the network its
/// own radio is on (area 11, "Jadpo as a border router"; chunk MT16): a
/// flag, written out, that is nothing without a radio.
#[test]
fn a_border_router_is_a_flag_beside_a_radio() {
    let thread = |within: &str| {
        format!(
            "{HOME}            thread: {{\n                dataset: config.home_thread_dataset\n{within}            }}\n"
        )
    };
    let radio = "                radio: config.thread_radio\n";
    for flag in ["true", "false"] {
        let given = thread(&format!("{radio}                border_router: {flag}\n"));
        assert_eq!(
            problems_beside(&given, "", EVENTS, &LOOKING),
            Vec::<String>::new(),
            "{given}"
        );
    }
    // `false` asks for nothing, so it needs no radio.
    let off = thread("                border_router: false\n");
    assert_eq!(problems(&off), Vec::<String>::new());

    for (within, expected) in [
        (
            "                border_router: true\n".to_string(),
            "app.jadpo connection.key_missing: `home`'s `thread:` has a border router and no radio",
        ),
        (
            format!("{radio}                border_router: \"yes\"\n"),
            "app.jadpo connection.value_invalid: `home`'s `border_router:` isn't `true` or `false`",
        ),
        (
            format!("{radio}                border_router: config.home_interface\n"),
            "app.jadpo connection.value_invalid: `home`'s `border_router:` isn't `true` or `false`",
        ),
        (
            format!("{radio}                border_routers: true\n"),
            "app.jadpo connection.key_invalid: `home`'s `thread:` takes no `border_routers:`",
        ),
    ] {
        assert_eq!(problems(&thread(&within)), [expected], "{within}");
    }
}

/// The network report lists the Thread network Jadpo is the border router
/// of, and the network record says it on a line of its own, so adding it
/// is a diff that `home: NetworkChange.border_router` accepts.
#[test]
fn the_network_report_and_record_say_who_is_a_border_router() {
    for (flag, row, line) in [
        (
            "true",
            "| `home` | its Thread network | always | Jadpo as its border router | none |\n",
            "\nconnection home\n    for Matter devices\n    host the local network\n    border_router true\n",
        ),
        (
            "false",
            "",
            "\nconnection home\n    for Matter devices\n    host the local network\n",
        ),
    ] {
        let app = format!(
            "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}            thread: {{\n                dataset: config.home_thread_dataset\n                radio: config.thread_radio\n                border_router: {flag}\n            }}\n        }}\n    }}\n    events: {{\n        store: main\n    }}\n}}\n"
        );
        let files = [
            ("app.jadpo", app.as_str()),
            ("config.jadpo", CONFIG),
            ("domains/lighting/entities/lamp.jadpo", LAMP),
        ];
        let db = jadpo_db::Database::default();
        let project = support::project(&db, Layout::Project, &files);
        let report = jadpo_check::connections::report(&db, project).markdown;
        assert_eq!(report.contains("border router"), flag == "true", "{report}");
        assert!(report.contains(row), "{report}");
        let record = jadpo_check::acceptances::network::record_text(&db, project)
            .clone()
            .flatten()
            .expect("a record");
        assert_eq!(record.contains("border_router"), flag == "true", "{record}");
        assert!(record.contains(line), "{record}");
        // And reads back, so acceptances compare it.
        let read = jadpo_db::record::read(
            &jadpo_db::record::normalise(&record),
            &jadpo_db::record::NETWORK,
        );
        assert!(read.is_ok(), "{read:?}");
    }
}

/// `thread: { dataset: }` gives the Thread network a new device joins
/// (area 11, "Pairing a new device"; chunk MT9): a `Matter.ThreadDataset`
/// setting, always secret, which no code reads and no source writes.
#[test]
fn thread_gives_a_networks_dataset() {
    let thread = |within: &str| format!("{HOME}            thread: {{{within}}}\n");
    let given = thread(" dataset: config.home_thread_dataset ");
    assert_eq!(problems(&given), Vec::<String>::new());
    // Through a radio of Jadpo's own (chunk MT12).
    let radio = thread(" dataset: config.home_thread_dataset\n radio: config.thread_radio ");
    assert_eq!(problems(&radio), Vec::<String>::new());
    // Beside a Wi-Fi network, for devices of either kind.
    let both = format!(
        "{given}            wifi: {{\n                ssid: config.home_wifi_name\n                password: config.home_wifi_password\n            }}\n"
    );
    assert_eq!(problems(&both), Vec::<String>::new());

    let refused = [
        (
            thread(" dataset: \"0e080000000000010000\" "),
            "app.jadpo connection.value_invalid: `home`'s `thread:` reads its `dataset:` from a setting",
        ),
        (
            thread(" dataset: config.home_wifi_password "),
            "app.jadpo connection.value_invalid: `home`'s `thread:` needs a `Matter.ThreadDataset` setting for its `dataset:`",
        ),
        (
            thread(" dataset: config.home_fabric "),
            "app.jadpo connection.value_invalid: `home`'s `thread:` needs a `Matter.ThreadDataset` setting for its `dataset:`",
        ),
        (
            thread(" dataset: config.home_thread_dataset\n radio: \"/dev/ttyACM0\" "),
            "app.jadpo connection.value_invalid: `home`'s `thread:` reads its `radio:` from a setting",
        ),
        (
            thread(" dataset: config.home_thread_dataset\n radio: config.home_interface "),
            "app.jadpo connection.value_invalid: `home`'s `thread:` needs a `FilePath` setting for its `radio:`",
        ),
        // A radio is on the network a dataset names, never on one of none.
        (
            thread(" radio: config.thread_radio "),
            "app.jadpo connection.key_missing: `home`'s `thread:` doesn't say which network it is",
        ),
        (
            thread(" dataset: config.home_thread_dataset\n radios: config.thread_radio "),
            "app.jadpo connection.key_invalid: `home`'s `thread:` takes no `radios:`",
        ),
        (
            thread(""),
            "app.jadpo connection.key_missing: `home`'s `thread:` doesn't say which network it is",
        ),
        (
            thread(" datasets: config.home_thread_dataset "),
            "app.jadpo connection.key_invalid: `home`'s `thread:` takes no `datasets:`",
        ),
        (
            format!("{HOME}            thread: config.home_thread_dataset\n"),
            "app.jadpo connection.value_invalid: `home`'s `thread:` holds no block",
        ),
    ];
    for (home, expected) in refused {
        let found = problems(&home);
        assert!(
            found.contains(&expected.to_string()),
            "{expected}\n{found:#?}\n{home}"
        );
    }
}

/// `wifi:` gives the network a new device joins (area 11, "Pairing a new
/// device"; chunk MT8): its name, a `Text` setting, and its password, a
/// `secret: true` setting, neither ever written in source.
#[test]
fn wifi_gives_a_networks_name_and_its_secret_password() {
    let wifi = |ssid: &str, password: &str| {
        format!(
            "{HOME}            wifi: {{\n{ssid}{password}            }}\n",
            ssid = line("ssid", ssid),
            password = line("password", password),
        )
    };
    fn line(key: &str, value: &str) -> String {
        match value {
            "" => String::new(),
            value => format!("                {key}: {value}\n"),
        }
    }
    let (name, password) = ("config.home_wifi_name", "config.home_wifi_password");
    assert_eq!(problems(&wifi(name, password)), Vec::<String>::new());
    // The name may be secret too.
    assert_eq!(problems(&wifi(password, password)), Vec::<String>::new());

    let refused = [
        (
            wifi("\"a network\"", password),
            "app.jadpo connection.value_invalid: `home`'s `wifi:` reads its `ssid:` from a setting",
        ),
        (
            wifi("config.home_url", password),
            "app.jadpo connection.value_invalid: `home`'s `wifi:` needs a `Text` setting for its `ssid:`",
        ),
        (
            wifi(name, "\"written in source\""),
            "app.jadpo connection.value_invalid: `home`'s `wifi:` reads its `password:` from a setting",
        ),
        (
            wifi(name, name),
            "app.jadpo connection.value_invalid: `home`'s `wifi:` needs a secret setting for its `password:`",
        ),
        (
            wifi(name, "config.home_fabric"),
            "app.jadpo connection.value_invalid: `home`'s `wifi:` needs a `Text` setting for its `password:`",
        ),
        (
            wifi("", password),
            "app.jadpo connection.key_missing: `home`'s `wifi:` doesn't say its network's name",
        ),
        (
            wifi(name, ""),
            "app.jadpo connection.key_missing: `home`'s `wifi:` doesn't say its network's password",
        ),
        (
            wifi(name, password).replace("ssid:", "name:"),
            "app.jadpo connection.key_invalid: `home`'s `wifi:` takes no `name:`",
        ),
        (
            format!("{HOME}            wifi: config.home_wifi_password\n"),
            "app.jadpo connection.value_invalid: `home`'s `wifi:` holds no block",
        ),
    ];
    for (home, expected) in refused {
        let found = problems(&home);
        assert!(
            found.contains(&expected.to_string()),
            "{expected}\n{found:#?}\n{home}"
        );
        assert!(
            !found
                .iter()
                .any(|problem| problem.contains("written in source")),
            "{found:#?}"
        );
    }
}

/// `test_devices:` is `true` or `false`, written out (area 11, "Test
/// devices"; chunk MT2).
#[test]
fn test_devices_is_a_flag() {
    for flag in ["true", "false"] {
        let home = format!("{HOME}            test_devices: {flag}\n");
        assert_eq!(problems(&home), Vec::<String>::new(), "{flag}");
    }
    for written in ["\"yes\"", "config.home_interface", "1"] {
        let home = format!("{HOME}            test_devices: {written}\n");
        assert_eq!(
            problems(&home),
            [
                "app.jadpo connection.value_invalid: `home`'s `test_devices:` isn't `true` or `false`"
            ],
            "{written}"
        );
    }
}

/// The access record says whether the connection lets in test devices,
/// so `test_devices: true` is a diff a person reviews and the acceptance
/// `home: PolicyChange.matter_test_devices` has a before side.
#[test]
fn the_access_record_says_whether_test_devices_are_let_in() {
    for (written, recorded) in [
        ("", "test_devices: false"),
        ("            test_devices: false\n", "test_devices: false"),
        ("            test_devices: true\n", "test_devices: true"),
    ] {
        let app = format!(
            "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}{written}        }}\n    }}\n    events: {{\n        store: main\n    }}\n}}\n"
        );
        let files = [
            ("app.jadpo", app.as_str()),
            ("config.jadpo", CONFIG),
            ("domains/lighting/entities/lamp.jadpo", LAMP),
        ];
        let db = jadpo_db::Database::default();
        let project = support::project(&db, Layout::Project, &files);
        let record = jadpo_check::acceptances::access::record_text(&db, project)
            .clone()
            .flatten()
            .expect("a record");
        assert!(
            record.contains(&format!("\nmatter home\n    {recorded}\n")),
            "{record}"
        );
        // And reads back, so acceptances compare it.
        let read = jadpo_db::record::read(
            &jadpo_db::record::normalise(&record),
            &jadpo_db::record::ACCESS,
        );
        assert!(read.is_ok(), "{read:?}");
    }
}

#[test]
fn an_app_has_one_matter_connection() {
    let office = "        office: {\n            driver: Driver.matter\n            fabric: config.other_fabric\n        }\n";
    assert_eq!(
        problems_with(HOME, office, "    events: {\n        store: main\n    }\n"),
        [
            "app.jadpo connection.matter_repeated: `office` is a second Matter connection, beside `home`"
        ]
    );
}

#[test]
fn its_devices_need_the_events_store() {
    // No store holds the app's records, so none can keep its devices.
    let app = format!(
        "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}        }}\n    }}\n}}\n"
    )
    .replace("            domains: [lighting]\n", "");
    let problems = support::problems(
        Layout::Project,
        &[("app.jadpo", app.as_str()), ("config.jadpo", CONFIG)],
    );
    assert!(
        problems.iter().any(|problem| problem
            == "app.jadpo event.store_required: `home` runs a fabric but has no store to keep its devices in"),
        "{problems:#?}"
    );
}

/// Nor the Thread network's credentials.
#[test]
fn code_never_reads_the_fabric() {
    let app = format!(
        "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}        }}\n    }}\n    events: {{\n        store: main\n    }}\n}}\n"
    );
    for setting in ["home_fabric", "home_thread_dataset"] {
        let leak = format!(
            "/// Shows a secret.\nfunction secret_text() -> Text {{\n    return text.from(config.{setting})\n}}\n"
        );
        let files = [
            ("app.jadpo", app.as_str()),
            ("config.jadpo", CONFIG),
            ("domains/lighting/entities/lamp.jadpo", LAMP),
            ("domains/lighting/functions/secret_text.jadpo", &leak),
        ];
        let problems = support::problems(Layout::Project, &files);
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains(" configuration.secret_flow:")),
            "{setting}: {problems:#?}"
        );
    }
}

/// The network report lists the connection as reaching the local network,
/// for the domains it lists, so a new one needs `NetworkChange.host_added`
/// (area 11, "The connection").
#[test]
fn the_network_report_lists_the_local_network() {
    let app = format!(
        "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}        }}\n    }}\n    events: {{\n        store: main\n    }}\n}}\n"
    );
    let files = [
        ("app.jadpo", app.as_str()),
        ("config.jadpo", CONFIG),
        ("domains/lighting/entities/lamp.jadpo", LAMP),
    ];
    let db = jadpo_db::Database::default();
    let project = support::project(&db, Layout::Project, &files);
    let report = jadpo_check::connections::report(&db, project);
    let rows: Vec<&str> = report
        .markdown
        .lines()
        .filter(|line| line.starts_with("| `home`"))
        .collect();
    assert_eq!(
        rows,
        ["| `home` | the local network | always | Matter devices | `lighting` |"],
        "{}",
        report.markdown
    );
}

// ---------------------------------------------------------------------
// The devices on the fabric (area 11, "Pairing Matter devices" and
// "Devices and endpoints"; chunk MT3).

const DEVICE_MISSING: &str = "/// The device isn't on the fabric.\ntype DeviceMissing = Failure {\n    kind: FailureKind.not_found\n    message: \"That device isn't paired.\"\n}\n";

const DEVICE_AWAY: &str = "/// The device didn't answer.\ntype DeviceAway = Failure {\n    kind: FailureKind.unavailable\n    message: \"That device didn't answer.\"\n}\n";

const DEVICE_PAIRING: &str = "/// What a person typed to pair a device.\ntype DevicePairing = Object {\n    /// The pairing code the device or its app shows.\n    code: Matter.SetupCode\n    /// What to call it.\n    label: Matter.DeviceLabel?\n}\n";

const ADD_DEVICE: &str = "use app { home }\nuse lighting/types { DevicePairing }\n\n/// Starts pairing the device whose code a person typed.\naction add_device(pairing: DevicePairing) -> Matter.PairingId {\n    return home.devices.pair(pairing.code, label: pairing.label)\n}\n";

const SHOW_DEVICE: &str = "use app { home }\nuse lighting/failures { DeviceMissing }\n\n/// One device on the fabric.\naction show_device(device_id: Matter.DeviceId) fails DeviceMissing -> Matter.Device {\n    return attempt home.devices.get(device_id) {\n        device_gone: DeviceMissing\n    }\n}\n";

const LIST_DEVICES: &str = "use app { home }\n\n/// The devices on the fabric, newest first.\naction list_devices() -> Page<Matter.Device> {\n    return home.devices.list()\n}\n";

const REMOVE_DEVICE: &str = "use app { home }\nuse lighting/failures { DeviceAway, DeviceMissing }\n\n/// Takes a device off the fabric.\naction remove_device(device_id: Matter.DeviceId) fails DeviceMissing, DeviceAway -> Matter.RemovalReason {\n    return attempt home.devices.remove(device_id) {\n        device_gone: DeviceMissing\n        unreachable: DeviceAway\n    }\n}\n";

const FORGET_DEVICE: &str = "use app { home }\nuse lighting/failures { DeviceMissing }\n\n/// Takes a device off the fabric, reached or not.\naction forget_device(device_id: Matter.DeviceId) fails DeviceMissing -> Matter.RemovalReason {\n    return attempt home.devices.remove(device_id, forget: true) {\n        device_gone: DeviceMissing\n    }\n}\n";

/// The app's problems with `extra` files beside the devices' actions.
fn device_problems(extra: &[(&str, &str)]) -> Vec<String> {
    let app = format!(
        "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}        }}\n    }}\n    events: {{\n        store: main\n    }}\n}}\n"
    );
    let mut files = vec![
        ("app.jadpo", app.as_str()),
        ("config.jadpo", CONFIG),
        ("domains/lighting/entities/lamp.jadpo", LAMP),
        (
            "domains/lighting/failures/device_missing.jadpo",
            DEVICE_MISSING,
        ),
        ("domains/lighting/failures/device_away.jadpo", DEVICE_AWAY),
        (
            "domains/lighting/types/device_pairing.jadpo",
            DEVICE_PAIRING,
        ),
    ];
    files.extend_from_slice(extra);
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| {
            ![
                "layout.unused_declaration",
                "layout.unknown_location",
                "import.unused",
                "config.unused",
                "policy.",
                "route.",
                "type.primitive_signature",
            ]
            .iter()
            .any(|rule| problem.contains(&format!(" {rule}")))
                && !problem.contains(" migration.")
                && !problem.contains(" record.")
        })
        .collect()
}

#[test]
fn an_action_pairs_reads_lists_and_removes_devices() {
    let problems = device_problems(&[
        ("domains/lighting/actions/add_device.jadpo", ADD_DEVICE),
        ("domains/lighting/actions/show_device.jadpo", SHOW_DEVICE),
        ("domains/lighting/actions/list_devices.jadpo", LIST_DEVICES),
        (
            "domains/lighting/actions/remove_device.jadpo",
            REMOVE_DEVICE,
        ),
        (
            "domains/lighting/actions/forget_device.jadpo",
            FORGET_DEVICE,
        ),
    ]);
    assert_eq!(problems, Vec::<String>::new());
}

#[test]
fn a_device_call_is_checked_as_an_outside_call() {
    let cases: [(&str, &str, &str); 6] = [
        (
            "domains/lighting/actions/show_device.jadpo",
            "use app { home }\n\n/// One device.\naction show_device(device_id: Matter.DeviceId) -> Matter.Device {\n    return home.devices.get(device_id)\n}\n",
            "failure.attempt_required: `home.devices.get(...)` can fail at runtime, and nothing handles it",
        ),
        (
            "domains/lighting/actions/remove_device.jadpo",
            "use app { home }\nuse lighting/failures { DeviceMissing }\n\n/// Takes a device off.\naction remove_device(device_id: Matter.DeviceId) fails DeviceMissing -> Matter.RemovalReason {\n    return attempt home.devices.remove(device_id) {\n        device_gone: DeviceMissing\n    }\n}\n",
            "failure.rule_unmapped: `home.devices.remove(...)` can fail on `unreachable`",
        ),
        (
            "domains/lighting/actions/add_device.jadpo",
            "use app { home }\n\n/// Pairs from a label.\naction add_device(label: Matter.DeviceLabel) -> Matter.PairingId {\n    return home.devices.pair(label)\n}\n",
            "type.mismatch:",
        ),
        (
            "domains/lighting/functions/pairing.jadpo",
            "use app { home }\nuse lighting/types { DevicePairing }\n\n/// Pairs from a function.\nfunction pairing(pairing: DevicePairing) -> Matter.PairingId {\n    return home.devices.pair(pairing.code)\n}\n",
            "effect.function_persistence: A function can't call `home.devices.pair`",
        ),
        (
            "domains/lighting/actions/list_devices.jadpo",
            "use app { home }\n\n/// Lists devices.\naction list_devices() -> Page<Matter.Device> {\n    return home.devices.list(10)\n}\n",
            "type.argument_count: `home.devices.list`",
        ),
        (
            "domains/lighting/actions/scan.jadpo",
            "use app { home }\n\n/// Scans.\naction scan() -> Page<Matter.Device> {\n    return home.devices.scan()\n}\n",
            "semantic.unknown_callee: `home.devices` has no `scan`",
        ),
    ];
    for (path, text, expected) in cases {
        let problems = device_problems(&[(path, text)]);
        assert!(
            problems.iter().any(|problem| problem.contains(expected)),
            "{expected}\n{problems:#?}"
        );
    }
}

#[test]
fn only_the_listed_domains_call_the_devices() {
    let problems = device_problems(&[(
        "domains/billing/actions/list_devices.jadpo",
        "use app { home }\n\n/// Lists devices.\naction list_devices() -> Page<Matter.Device> {\n    return home.devices.list()\n}\n",
    )]);
    assert!(
        problems.iter().any(|problem| problem.contains(
            "connection.domain_not_listed: `billing` calls `home`, whose `domains:` doesn't list it"
        )),
        "{problems:#?}"
    );
}

#[test]
fn a_setup_code_is_a_secret_value() {
    // It never goes into an event, a response or a log.
    let problems = device_problems(&[(
        "domains/lighting/events/code_typed.jadpo",
        "/// A pairing code was typed.\ntype CodeTyped = Event {\n    code: Matter.SetupCode\n}\n",
    )]);
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains(" type.secret_exposed:")),
        "{problems:#?}"
    );
}

#[test]
fn code_never_makes_an_endpoint() {
    let problems = device_problems(&[(
        "domains/lighting/functions/endpoint.jadpo",
        "/// Makes an endpoint.\nfunction endpoint(device_id: Matter.DeviceId) -> Matter.Endpoint {\n    return Matter.Endpoint {\n        device_id: device_id\n        number: 1\n    }\n}\n",
    )]);
    assert!(
        problems.iter().any(|problem| problem
            .contains("type.matter_endpoint_made: Only Jadpo makes a `Matter.Endpoint`")),
        "{problems:#?}"
    );
}

#[test]
fn a_request_never_carries_an_endpoint() {
    let problems = device_problems(&[(
        "domains/lighting/types/aim.jadpo",
        "/// Where to aim a light.\ntype Aim = Input {\n    /// The light's part.\n    endpoint: Matter.Endpoint\n}\n",
    )]);
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains(" type.matter_endpoint_made:")),
        "{problems:#?}"
    );
}

/// A request's `Input` that picks an entity's endpoint holds it as one
/// that declares it.
#[test]
fn a_request_never_picks_an_endpoint() {
    let problems = device_problems(&[
        (
            "domains/lighting/entities/socket.jadpo",
            "/// A plug's socket.\nentity Socket {\n    id: Uuid\n    endpoint: Matter.Endpoint\n\n    policy: {\n        read: [Access.authenticated]\n    }\n}\n",
        ),
        (
            "domains/lighting/types/aim.jadpo",
            "use lighting/entities { Socket }\n\n/// Where to aim.\ntype Aim = Input {\n    pick: [Socket.endpoint]\n}\n",
        ),
    ]);
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains(" type.matter_endpoint_made:")),
        "{problems:#?}"
    );
}

/// The one problem of rule `type.matter_endpoint_made`, past its path.
fn endpoint_refused(problems: &[String]) -> Vec<&str> {
    problems
        .iter()
        .filter_map(|problem| problem.split_once(" type.matter_endpoint_made: "))
        .map(|(_, message)| message)
        .collect()
}

const AIM: &str = "/// Where to aim a light.\ntype Aim = Object {\n    /// The light's part.\n    endpoint: Matter.Endpoint\n}\n";

/// A document read as a type that holds an endpoint would make one, so
/// `json.read` and the claims of a token never are (area 11, "Devices and
/// endpoints").
#[test]
fn a_document_never_carries_an_endpoint() {
    let holding = [
        ("the type itself", "Matter.Endpoint"),
        ("an object's field", "Aim"),
        ("a list", "List<Aim>"),
        ("a device", "Matter.Device"),
    ];
    let unread = "/// The document didn't read.\ntype Unread = Failure {\n    kind: FailureKind.invalid_value\n    message: \"That didn't read.\"\n}\n";
    for (what, ty) in holding {
        let uses = if ty.contains("Aim") {
            "use lighting/types { Aim }\n"
        } else {
            ""
        };
        let read = format!(
            "{uses}use lighting/failures {{ Unread }}\n\n/// Reads it.\nfunction read_aim(document: Text) fails Unread -> {ty} {{\n    return attempt json.read(document, as: {ty}) {{\n        invalid: Unread\n    }}\n}}\n"
        );
        let problems = device_problems(&[
            ("domains/lighting/types/aim.jadpo", AIM),
            ("domains/lighting/failures/unread.jadpo", unread),
            ("domains/lighting/functions/read_aim.jadpo", &read),
        ]);
        assert_eq!(
            endpoint_refused(&problems),
            [format!(
                "`json.read` reads `{ty}`, which holds a `Matter.Endpoint`, and a document never carries one"
            )],
            "{what}: {problems:#?}"
        );
    }
    let claims = "use lighting/types { Aim }\nuse lighting/failures { Unread }\n\n/// Reads it.\naction read_claims(token: Jwt, keys: List<Jwk>) fails Unread -> Aim {\n    return attempt crypto.verify_jwt(token, keys: keys, issuer: \"https://id.example.com\", audience: \"lights\", as: Aim) {\n        invalid: Unread\n    }\n}\n";
    let problems = device_problems(&[
        ("domains/lighting/types/aim.jadpo", AIM),
        ("domains/lighting/failures/unread.jadpo", unread),
        ("domains/lighting/actions/read_claims.jadpo", claims),
    ]);
    assert_eq!(
        endpoint_refused(&problems),
        [
            "`crypto.verify_jwt` reads `Aim`, which holds a `Matter.Endpoint`, and a document never carries one"
        ],
        "{problems:#?}"
    );
}

/// A model's answer comes from outside too.
#[test]
fn a_model_never_answers_an_endpoint() {
    let app = format!(
        "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}        }}\n        model: {{\n            driver: Driver.openai_compatible\n            url: config.home_url\n        }}\n    }}\n    events: {{\n        store: main\n    }}\n    ai: {{\n        connection: model\n        models: {{\n            default: config.home_model\n        }}\n        limits: {{\n            per_day: {{\n                tokens: 1000\n            }}\n        }}\n    }}\n}}\n"
    );
    let config = CONFIG.replace(
        "    home_url: Url\n",
        "    home_url: Url\n    home_model: ModelId\n",
    );
    let ask = "use lighting/failures { Unread }\nuse lighting/prompts { WhichLight }\nuse lighting/types { Aim, Wanted }\n\n/// Asks which light.\naction ask(wanted: Wanted) fails Unread -> Aim {\n    return attempt ai.generate(WhichLight { wanted: wanted }, as: Aim) {\n        refused: Unread\n        malformed: Unread\n        timed_out: Unread\n        over_budget: Unread\n        too_long: Unread\n    }\n}\n";
    let db = jadpo_db::Database::default();
    let project = support::project(
        &db,
        Layout::Project,
        &[
            ("app.jadpo", app.as_str()),
            ("config.jadpo", config.as_str()),
            ("domains/lighting/entities/lamp.jadpo", LAMP),
            ("domains/lighting/types/aim.jadpo", AIM),
            (
                "domains/lighting/types/wanted.jadpo",
                "/// What someone asked for.\ntype Wanted = Text {\n    max_length: 80\n}\n",
            ),
            (
                "domains/lighting/failures/unread.jadpo",
                "/// The model can't answer.\ntype Unread = Failure {\n    kind: FailureKind.unavailable\n}\n",
            ),
            (
                "domains/lighting/prompts/which_light.jadpo",
                "use lighting/types { Wanted }\n\n/// Which light someone means.\ntype WhichLight = Prompt {\n    wanted: Wanted\n}\n",
            ),
            ("domains/lighting/actions/ask.jadpo", ask),
        ],
    );
    let problems: Vec<String> = jadpo_check::check(&db, project)
        .iter()
        .map(|d| format!("{}: {}", d.rule.id, d.message))
        .collect();
    assert!(
        problems.contains(
            &"type.matter_endpoint_made: `ai.generate` reads `Aim`, which holds a `Matter.Endpoint`, and an answer never carries one"
                .to_string()
        ),
        "{problems:#?}"
    );
}

/// A package names nothing under `Matter`, so neither its operations'
/// answers nor its webhooks can hold an endpoint, and its functions are
/// never given one.
#[test]
fn a_package_never_names_an_endpoint() {
    let app = crate::files::ACME_APP.replace(
        "        acme: {\n",
        &format!(
            "        home: {{\n{}        }}\n        acme: {{\n",
            HOME.replace("lighting", "pantry")
        ),
    );
    let config = crate::files::ACME_CONFIG.replace(
        "    acme_host: Url\n",
        "    acme_host: Url\n    home_fabric: Matter.Fabric\n",
    );
    let refused =
        "package.reads_app: `Matter` is another package the app installs, not package `Acme`'s";
    let through = |event: &str, place: &str, more: &[(&str, &str)]| {
        let mut files = vec![
            ("app.jadpo", app.as_str()),
            ("config.jadpo", config.as_str()),
        ];
        files.extend_from_slice(more);
        crate::files::through_acme(
            "        input: Plain\n        output: Place\n",
            event,
            &[("Plain", "    name: Text\n"), ("Place", place)],
            &files,
        )
    };
    let place = "    name: Text\n";
    assert_eq!(through("", place, &[]), Vec::<String>::new());
    assert_eq!(through("", "    part: Matter.Endpoint\n", &[]), [refused]);
    assert_eq!(
        through("    parts: List<Matter.Endpoint>\n", place, &[]),
        [refused]
    );
    let function = "/// What an answer says.\npublic library wire {\n    /// The endpoint an answer names.\n    function part(place: Place) -> Matter.Endpoint? {\n        return none\n    }\n}\n";
    let found = through(
        "",
        place,
        &[("shared/providers/acme/v1/libraries/wire.jadpo", function)],
    );
    assert!(found.contains(&refused.to_string()), "{found:#?}");
}

/// A setting is read from one piece of text, which no endpoint is, and a
/// constant would have to build one, which only Jadpo does.
#[test]
fn a_setting_or_a_constant_never_carries_an_endpoint() {
    let app = format!(
        "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}        }}\n    }}\n    events: {{\n        store: main\n    }}\n}}\n"
    );
    let config = CONFIG.replace(
        "    home_url: Url\n",
        "    home_url: Url\n    porch_light: Matter.Endpoint\n",
    );
    let problems = support::problems(
        Layout::Project,
        &[
            ("app.jadpo", app.as_str()),
            ("config.jadpo", config.as_str()),
            ("domains/lighting/entities/lamp.jadpo", LAMP),
        ],
    );
    assert!(
        problems.contains(
            &"config.jadpo configuration.type_unsupported: `porch_light` can't be a `Matter.Endpoint`"
                .to_string()
        ),
        "{problems:#?}"
    );
    let constant = "/// The lights every house has.\nlibrary lights {\n    /// The porch's.\n    constant porch: Matter.Endpoint = Matter.Endpoint {\n        device_id: \"00000000-0000-0000-0000-000000000000\"\n        number: 1\n    }\n}\n";
    let problems = device_problems(&[("domains/lighting/libraries/lights.jadpo", constant)]);
    assert_eq!(
        endpoint_refused(&problems),
        ["Only Jadpo makes a `Matter.Endpoint`"],
        "{problems:#?}"
    );
}

/// What the app keeps of its own holds endpoints: a record, one of its
/// structured fields, an event its own subscribers hear and what a later
/// run is given.
#[test]
fn the_apps_own_records_and_events_keep_an_endpoint() {
    let problems = device_problems(&[
        ("domains/lighting/types/aim.jadpo", AIM),
        (
            "domains/lighting/entities/scene.jadpo",
            "use lighting/types { Aim }\n\n/// Lights set together.\nentity Scene {\n    id: Uuid\n    aims: List<Aim>\n    first: Matter.Endpoint?\n\n    policy: {\n        create: [Access.authenticated, Access.system]\n        read: [Access.authenticated, Access.system]\n    }\n}\n",
        ),
        (
            "domains/lighting/events/aimed.jadpo",
            "use lighting/types { Aim }\n\n/// A light was aimed.\ntype Aimed = Event {\n    aim: Aim\n}\n",
        ),
        (
            "domains/lighting/actions/keep_scene.jadpo",
            "use lighting/entities { Scene }\nuse lighting/events { Aimed }\nuse lighting/types { Aim }\n\n/// Keeps a scene.\naction keep_scene(aim: Aim) -> Unit {\n    Scene.create {\n        set: {\n            aims: [aim]\n            first: aim.endpoint\n        }\n    }\n    emit Aimed {\n        aim: aim\n    }\n}\n",
        ),
        (
            "domains/lighting/actions/keep_later.jadpo",
            "use lighting/actions { keep_scene }\nuse lighting/types { Aim }\n\n/// Keeps a scene later.\naction keep_later(aim: Aim, scene_id: Uuid) -> Unit {\n    later.run(after: 1m, key: scene_id, run: keep_scene(aim))\n}\n",
        ),
        (
            "domains/lighting/subscribers/keep_aimed.jadpo",
            "use lighting/actions { keep_scene }\nuse lighting/events { Aimed }\n\n/// Keeps it.\nsubscriber keep_aimed {\n    on: Aimed\n    run: keep_scene(event.aim)\n}\n",
        ),
    ]);
    assert_eq!(problems, Vec::<String>::new());
}

// ---------------------------------------------------------------------
// Who may reach the fabric's devices (area 9, "Commands to a Matter
// device").

const HOUSEHOLD: &str = "/// A household.\nentity Household {\n    id: Uuid\n\n    policy: {\n        read: [HomeRole.member]\n    }\n}\n";

const COUNT_FABRIC: &str = "use app { home }\n\n/// How many devices the fabric has.\naction count_fabric() -> Int {\n    var devices: Page<Matter.Device> = home.devices.list()\n    return list.count(devices.items)\n}\n";

const FIRST_LAMP: &str = "use lighting/entities { Lamp, LampNotFound }\nuse lighting/actions { count_fabric }\nuse lighting/types { LampCount }\n\n/// A lamp, and how many devices there are.\naction first_lamp(lamp_id: Lamp.id) fails LampNotFound -> LampCount {\n    var lamp: Lamp = attempt Lamp.get(lamp_id)\n    return LampCount {\n        on: lamp.on\n        devices: count_fabric()\n    }\n}\n";

const LAMP_COUNT: &str = "/// A lamp, and how many devices there are.\ntype LampCount = Output {\n    on: Bool\n    devices: Int\n}\n";

/// The policy problems of an app whose route runs `first_lamp`, which
/// calls `count_fabric`, with `lines` under `actions:` and `extra` files.
fn fabric_problems(lines: &[&str], extra: &[(&str, &str)]) -> Vec<String> {
    let app = format!(
        "use lighting/entities {{ Person }}\n\napplication {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}        }}\n    }}\n    events: {{\n        store: main\n    }}\n}}\n\nprincipal {{\n    user: {{\n        subject: Person.handle\n    }}\n}}\n"
    );
    let policy = if lines.is_empty() {
        String::new()
    } else {
        format!(
            "use lighting\n{}\npolicy {{\n    actions: {{\n        {}\n    }}\n}}\n",
            if lines.iter().any(|line| line.contains("Lamp.")) {
                "use lighting/entities { Lamp }\n"
            } else {
                ""
            },
            lines.join("\n        ")
        )
    };
    let lamp = "use lighting/entities { Person }\n\n/// A lamp.\nentity Lamp {\n    id: Uuid\n    owner_id: Person.id {\n        on_delete: OnDelete.cascade\n    }\n    endpoint: Matter.Endpoint\n    on: Bool\n\n    policy: {\n        read: [Access.authenticated]\n        update: [owner_id]\n    }\n}\n";
    let route = "use lighting/actions { first_lamp }\nuse lighting/entities { Lamp }\nuse lighting/types { LampCount }\n\n/// The lamps.\nroutes Lamps {\n    prefix: /lamps\n\n    /// One of them.\n    GET /{lamp_id: Lamp.id} {\n        output: LampCount\n        run: first_lamp(lamp_id)\n    }\n}\n";
    let mut files = vec![
        ("app.jadpo", app.as_str()),
        ("config.jadpo", CONFIG),
        (
            "authentication.jadpo",
            "authentication {\n    browser_session: {\n        cookie: \"home_session\"\n    }\n}\n",
        ),
        (
            "domains/lighting/entities/person.jadpo",
            "/// Someone.\nentity Person {\n    id: Uuid\n    handle: Text {\n        max_length: 40\n        unique: true\n    }\n\n    policy: {\n        read: [id]\n    }\n}\n",
        ),
        ("domains/lighting/entities/lamp.jadpo", lamp),
        ("domains/lighting/types/lamp_count.jadpo", LAMP_COUNT),
        ("domains/lighting/actions/count_fabric.jadpo", COUNT_FABRIC),
        ("domains/lighting/actions/first_lamp.jadpo", FIRST_LAMP),
        ("domains/lighting/routes/lamps.jadpo", route),
    ];
    if !lines.is_empty() {
        files.push(("policy.jadpo", policy.as_str()));
    }
    for (path, text) in extra {
        match files.iter_mut().find(|(known, _)| known == path) {
            Some(file) => file.1 = text,
            None => files.push((path, text)),
        }
    }
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| {
            ![
                "layout.unused_declaration",
                "config.unused",
                "event.never_emitted",
                "type.primitive_signature",
            ]
            .iter()
            .any(|rule| problem.contains(&format!(" {rule}")))
                && !problem.contains(" migration.")
                && !problem.contains(" record.")
        })
        .collect()
}

/// The fabric's devices are none of the app's records, so reaching them
/// always needs a line, whatever else the action reaches: its own, or that
/// of an action that calls it.
#[test]
fn reaching_the_fabrics_devices_always_needs_a_line() {
    assert_eq!(
        fabric_problems(&[], &[]),
        [
            "domains/lighting/routes/lamps.jadpo policy.effect_ungranted: `GET /lamps/{lamp_id}` runs `home.devices.list`, and no line under `actions:` lets it"
        ]
    );
    for line in [
        "lighting.first_lamp: [Access.authenticated]",
        "lighting.count_fabric: [Access.authenticated]",
    ] {
        assert_eq!(
            fabric_problems(&[line], &[]),
            Vec::<String>::new(),
            "{line}"
        );
    }
    // Taking off the device a record names is no update of the record.
    let remove = "use app { home }\nuse lighting/entities { Lamp, LampNotFound }\nuse lighting/failures { DeviceGone }\nuse lighting/types { LampCount }\n\n/// Takes a lamp's device off the fabric.\naction first_lamp(lamp_id: Lamp.id) fails LampNotFound, DeviceGone -> LampCount {\n    var lamp: Lamp = attempt Lamp.get(lamp_id)\n    var reason: Matter.RemovalReason = attempt home.devices.remove(lamp.endpoint.device_id, forget: true) {\n        device_gone: DeviceGone\n    }\n    return LampCount {\n        on: reason == Matter.RemovalReason.removed\n        devices: 0\n    }\n}\n";
    let gone = "/// The device isn't on the fabric.\ntype DeviceGone = Failure {\n    kind: FailureKind.not_found\n    message: \"That device isn't paired.\"\n}\n";
    let removing = [
        ("domains/lighting/actions/first_lamp.jadpo", remove),
        ("domains/lighting/failures/device_gone.jadpo", gone),
    ];
    let found = fabric_problems(&[], &removing);
    assert!(
        found.contains(
            &"domains/lighting/routes/lamps.jadpo policy.effect_ungranted: `GET /lamps/{lamp_id}` runs `home.devices.remove`, and no line under `actions:` lets it"
                .to_string()
        ),
        "{found:#?}"
    );
}

/// An entry that depends on a record lets nobody reach them, even in an
/// action that changes such a record: the devices would be reached before
/// the change was refused.
#[test]
fn an_entry_that_depends_on_a_record_lets_nobody_reach_the_fabric() {
    let first_lamp = "use lighting/entities { Lamp, LampNotFound }\nuse lighting/actions { count_fabric }\nuse lighting/types { LampCount }\n\n/// Switches a lamp on, and counts the devices there are.\naction first_lamp(lamp_id: Lamp.id) fails LampNotFound -> LampCount {\n    var devices: Int = count_fabric()\n    var lamp: Lamp = attempt Lamp.update(lamp_id) {\n        set: {\n            on: true\n        }\n    }\n    return LampCount {\n        on: lamp.on\n        devices: devices\n    }\n}\n";
    let route = "use lighting/actions { first_lamp }\nuse lighting/entities { Lamp }\nuse lighting/types { LampCount }\n\n/// The lamps.\nroutes Lamps {\n    prefix: /lamps\n\n    /// One of them.\n    POST /{lamp_id: Lamp.id} {\n        output: LampCount\n        run: first_lamp(lamp_id)\n    }\n}\n";
    let extra = [
        ("domains/lighting/actions/first_lamp.jadpo", first_lamp),
        ("domains/lighting/routes/lamps.jadpo", route),
    ];
    assert_eq!(
        fabric_problems(&["lighting.first_lamp: [Lamp.owner_id]"], &extra),
        [
            "domains/lighting/routes/lamps.jadpo policy.effect_ungranted: `POST /lamps/{lamp_id}` runs `first_lamp`, which nobody may call"
        ]
    );
    // With a line of its own, `count_fabric` is let in by that.
    assert_eq!(
        fabric_problems(
            &[
                "lighting.count_fabric: [Access.authenticated]",
                "lighting.first_lamp: [Lamp.owner_id]"
            ],
            &extra
        ),
        Vec::<String>::new()
    );
}

/// The system needs a line that names it too.
#[test]
fn the_system_reaches_the_fabrics_devices_through_a_line() {
    let sweep = "use lighting/actions { sweep_devices }\n\n/// Counts them each hour.\nschedule sweep_hourly {\n    every: 1h\n    run: sweep_devices()\n}\n";
    let action = "use app { home }\n\n/// Looks at each device.\naction sweep_devices() -> Int {\n    var devices: Page<Matter.Device> = home.devices.list()\n    return list.count(devices.items)\n}\n";
    let listed = "lighting.count_fabric: [Access.authenticated]";
    let extra = [
        ("domains/lighting/schedules/sweep_hourly.jadpo", sweep),
        ("domains/lighting/actions/sweep_devices.jadpo", action),
    ];
    assert_eq!(
        fabric_problems(&[listed], &extra),
        [
            "domains/lighting/schedules/sweep_hourly.jadpo policy.system_grant_missing: `sweep_hourly` runs as the system, which nothing lets run `home.devices.list`"
        ]
    );
    assert_eq!(
        fabric_problems(&[listed, "lighting.sweep_devices: [Access.system]"], &extra),
        Vec::<String>::new()
    );
}

/// In an app with a `tenant:`, the entries that depend on a record are
/// refused on every line that reaches the devices, itself or through the
/// actions it calls.
#[test]
fn a_tenants_line_never_reaches_the_fabric_through_another_action() {
    let home_devices = "use lighting/actions { inner }\n\n/// How many devices there are.\naction home_devices() -> Unit {\n    var devices: Int = inner()\n}\n";
    let inner = "use lighting/actions { count_fabric }\n\n/// How many devices there are.\naction inner() -> Int {\n    return count_fabric()\n}\n";
    let files = |lines: &str| -> Vec<(String, String)> {
        let mut files: Vec<(String, String)> = [
            ("app.jadpo", format!("use lighting/entities {{ Person }}\n\napplication {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}        }}\n    }}\n    events: {{\n        store: main\n    }}\n}}\n\nprincipal {{\n    user: {{\n        subject: Person.handle\n    }}\n}}\n")),
            ("config.jadpo", CONFIG.to_string()),
            ("authentication.jadpo", "authentication {\n    browser_session: {\n        cookie: \"home_session\"\n    }\n}\n".to_string()),
            ("policy.jadpo", format!("use lighting\nuse lighting/entities {{ Household }}\nuse lighting/types {{ {} }}\n\npolicy {{\n    tenant: Household\n    actions: {{\n{lines}    }}\n}}\n", ["HomeRole", "StaffRole"].into_iter().filter(|role| lines.contains(role)).collect::<Vec<_>>().join(", "))),
            ("domains/lighting/types/home_role.jadpo", "/// What someone may do in a household.\ntype HomeRole = Enum {\n    member\n}\n".to_string()),
            ("domains/lighting/types/staff_role.jadpo", "/// What someone may do everywhere.\ntype StaffRole = Enum {\n    installer\n}\n".to_string()),
            ("domains/lighting/entities/household.jadpo", format!("use lighting/types {{ HomeRole }}\n\n{HOUSEHOLD}")),
            ("domains/lighting/entities/person.jadpo", "/// Someone.\nentity Person {\n    id: Uuid\n    handle: Text {\n        max_length: 40\n        unique: true\n    }\n\n    policy: {\n        read: [id]\n        tenant: Tenancy.shared\n    }\n}\n".to_string()),
            ("domains/lighting/entities/home_member.jadpo", "use lighting/entities { Household, Person }\nuse lighting/types { HomeRole }\n\n/// Someone in a household.\nentity HomeMember {\n    id: Uuid\n    household_id: Household.id {\n        on_delete: OnDelete.cascade\n    }\n    person_id: Person.id {\n        on_delete: OnDelete.cascade\n    }\n    role: HomeRole\n\n    membership: {\n        member: person_id\n        role: role\n        scope: household_id\n    }\n\n    policy: {\n        read: [HomeRole.member]\n    }\n}\n".to_string()),
            ("domains/lighting/entities/staff.jadpo", "use lighting/entities { Person }\nuse lighting/types { StaffRole }\n\n/// Someone on the staff.\nentity Staff {\n    id: Uuid\n    person_id: Person.id {\n        on_delete: OnDelete.cascade\n    }\n    role: StaffRole\n\n    membership: {\n        scope: MembershipScope.application\n        member: person_id\n        role: role\n    }\n\n    policy: {\n        read: [StaffRole.installer]\n        tenant: Tenancy.shared\n    }\n}\n".to_string()),
            ("domains/lighting/actions/home_devices.jadpo", home_devices.to_string()),
            ("domains/lighting/actions/inner.jadpo", inner.to_string()),
            ("domains/lighting/routes/devices.jadpo", "use lighting/actions { home_devices }\n\n/// The devices.\nroutes Devices {\n    prefix: /devices\n\n    /// Counts them.\n    POST / {\n        status: SuccessStatus.no_content\n        run: home_devices()\n    }\n}\n".to_string()),
            ("domains/lighting/actions/count_fabric.jadpo", COUNT_FABRIC.to_string()),
        ]
        .into_iter()
        .map(|(path, text)| (path.to_string(), text))
        .collect();
        files.sort();
        files
    };
    let found = |lines: &str| -> Vec<String> {
        let files = files(lines);
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        support::problems(Layout::Project, &files)
            .into_iter()
            .filter(|problem| {
                ![
                    "layout.unused_declaration",
                    "semantic.unused_variable",
                    "config.unused",
                    "type.primitive_signature",
                ]
                .iter()
                .any(|rule| problem.contains(&format!(" {rule}")))
                    && !problem.contains(" migration.")
                    && !problem.contains(" record.")
            })
            .collect()
    };
    // Said once, where the line is, not at the route as well.
    assert_eq!(
        found("        lighting.home_devices: [HomeRole.member]\n"),
        [
            "policy.jadpo policy.matter_devices_tenant: `lighting.home_devices` reaches the fabric's devices for `HomeRole.member`, which a `Household`'s record decides"
        ]
    );
    assert_eq!(
        found("        lighting.home_devices: [StaffRole.installer]\n"),
        Vec::<String>::new()
    );
    // A called action with a line of its own is held to that.
    let mut lines = found(
        "        lighting.count_fabric: [HomeRole.member]\n        lighting.home_devices: [StaffRole.installer]\n",
    );
    lines.retain(|problem| problem.contains(" policy.matter_devices_tenant: "));
    assert_eq!(
        lines,
        [
            "policy.jadpo policy.matter_devices_tenant: `lighting.count_fabric` reaches the fabric's devices for `HomeRole.member`, which a `Household`'s record decides"
        ]
    );
}
