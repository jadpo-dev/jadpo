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

const CONFIG: &str = "config {\n    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.\n    home_fabric: Matter.Fabric\n    other_fabric: Matter.Fabric\n    home_interface: Text\n    home_url: Url\n}\n";

const LAMP: &str = "/// A lamp.\nentity Lamp {\n    id: Uuid\n    on: Bool\n\n    policy: {\n        read: [Access.authenticated]\n    }\n}\n";

const HOME: &str = "            driver: Driver.matter\n            fabric: config.home_fabric\n            domains: [lighting]\n";

/// Each problem of an app whose connection `home` holds `home`, with
/// `more` connections after it and `events` as its events section.
fn problems_with(home: &str, more: &str, events: &str) -> Vec<String> {
    let app = format!(
        "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{home}        }}\n{more}    }}\n{events}}}\n"
    );
    let files = [
        ("app.jadpo", app.as_str()),
        ("config.jadpo", CONFIG),
        ("domains/lighting/entities/lamp.jadpo", LAMP),
    ];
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

#[test]
fn the_keys_later_chunks_build_are_not_built_yet() {
    for key in [
        "timeout: 5s",
        "wifi: config.home_interface",
        "thread: config.home_interface",
    ] {
        let word = key.split(':').next().unwrap_or_default();
        let home = format!("{HOME}            {key}\n");
        assert_eq!(
            problems(&home),
            [format!(
                "app.jadpo toolchain.not_built_yet: A Matter connection's `{word}:` isn't built yet"
            )],
            "{key}"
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

#[test]
fn code_never_reads_the_fabric() {
    let app = format!(
        "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}        }}\n    }}\n    events: {{\n        store: main\n    }}\n}}\n"
    );
    let leak = "/// Shows the fabric.\nfunction fabric_text() -> Text {\n    return text.from(config.home_fabric)\n}\n";
    let files = [
        ("app.jadpo", app.as_str()),
        ("config.jadpo", CONFIG),
        ("domains/lighting/entities/lamp.jadpo", LAMP),
        ("domains/lighting/functions/fabric_text.jadpo", leak),
    ];
    let problems = support::problems(Layout::Project, &files);
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains(" configuration.secret_flow:")),
        "{problems:#?}"
    );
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
