//! What a Matter connection's devices report (area 11, "What devices
//! report"; chunk MT6): the connection's entry in `receiving:`, the
//! events it may list, `min_interval:` and `max_interval:`, and each
//! `receiving.invalid`.

use crate::support;

use jadpo_db::Layout;

const CONFIG: &str = "config {\n    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.\n    home_fabric: Matter.Fabric\n}\n";

const LAMP: &str = "/// A lamp, and the part of a Matter device that switches it.\nentity Lamp {\n    id: Uuid\n    endpoint: Matter.Endpoint {\n        unique: true\n    }\n    on: Bool\n\n    policy: {\n        read: [Access.system]\n        update: [Access.system]\n    }\n}\n";

const MOVED: &str = "/// A lamp was moved to another room.\ntype LampMoved = Event {\n    room: Text {\n        max_length: 40\n    }\n}\n";

const NOTE: &str = "use lighting/entities { Lamp }\nuse lighting/queries { lamp_by_endpoint }\n\n/// Records what a lamp reported.\naction note_lamp_state(report: Matter.OnOff.Changed) -> Unit {\n    match lamp_by_endpoint(report.endpoint) {\n        some(lamp) -> {\n            Lamp.update(lamp) {\n                set: {\n                    on: report.state.on_off\n                }\n            }\n        }\n        none -> {}\n    }\n}\n";

const BY_ENDPOINT: &str = "use lighting/entities { Lamp }\n\n/// The lamp a device's endpoint switches, if there is one.\nquery lamp_by_endpoint(endpoint: Matter.Endpoint) -> Lamp? {\n    from: Lamp\n    where: Lamp.endpoint == endpoint\n}\n";

const KEEP: &str = "use lighting/actions { note_lamp_state }\n\n/// Keeps each lamp's record as its device last reported it.\nsubscriber keep_lamp_state {\n    on: Matter.OnOff.Changed\n    run: note_lamp_state(event)\n}\n";

/// The app's problems with `entry` as its Matter connection's entry in
/// `receiving:`.
fn problems(entry: &str) -> Vec<String> {
    let app = format!(
        "use lighting/events {{ LampMoved }}\n\napplication {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n            driver: Driver.matter\n            fabric: config.home_fabric\n        }}\n    }}\n    events: {{\n        store: main\n    }}\n    receiving: {{\n        home: {entry}\n    }}\n}}\n"
    );
    support::problems(
        Layout::Project,
        &[
            ("app.jadpo", app.as_str()),
            ("config.jadpo", CONFIG),
            ("domains/lighting/entities/lamp.jadpo", LAMP),
            ("domains/lighting/events/lamp_moved.jadpo", MOVED),
            ("domains/lighting/actions/note_lamp_state.jadpo", NOTE),
            (
                "domains/lighting/queries/lamp_by_endpoint.jadpo",
                BY_ENDPOINT,
            ),
            ("domains/lighting/subscribers/keep_lamp_state.jadpo", KEEP),
        ],
    )
    .into_iter()
    .filter(|problem| {
        ![
            "layout.unused_declaration",
            "import.unused",
            "config.unused",
            "event.never_emitted",
        ]
        .iter()
        .any(|rule| problem.contains(&format!(" {rule}")))
            && !problem.contains(" migration.")
            && !problem.contains(" record.")
    })
    .collect()
}

#[test]
fn an_entry_lists_each_clusters_report_and_the_device_events() {
    for entry in [
        "{\n            events: [Matter.OnOff.Changed]\n        }",
        "{\n            events: [Matter.DeviceAdded, Matter.PairingFailed, Matter.DeviceChanged, Matter.DeviceRemoved, Matter.ReachabilityChanged, Matter.PositionsChanged, Matter.OnOff.Changed, Matter.Thermostat.Changed]\n            min_interval: 10s\n            max_interval: 5m\n        }",
        // At once, and an hour, the longest either may be.
        "{\n            events: [Matter.OnOff.Changed]\n            min_interval: 0s\n            max_interval: 1h\n        }",
        // A least past the longest's default takes it along.
        "{\n            events: [Matter.OnOff.Changed]\n            min_interval: 2m\n        }",
    ] {
        assert_eq!(problems(entry), Vec::<String>::new(), "{entry}");
    }
}

#[test]
fn an_event_that_isnt_the_connections_own_is_refused() {
    assert_eq!(
        problems("{\n            events: [Matter.OnOff.Changed, LampMoved]\n        }"),
        ["app.jadpo receiving.invalid: `LampMoved` isn't an event a Matter connection receives"]
    );
    // The command log's entries are heard without `receiving:`.
    assert_eq!(
        problems(
            "{\n            events: [Matter.OnOff.Changed, Matter.CommandRecorded]\n        }"
        ),
        [
            "app.jadpo receiving.invalid: `Matter.CommandRecorded` isn't an event a Matter connection receives"
        ]
    );
    assert_eq!(
        problems("{\n            events: [Matter.OnOff.State]\n        }"),
        ["app.jadpo receiving.invalid: `Matter.OnOff.State` isn't an event"]
    );
}

#[test]
fn an_entry_says_what_it_takes_and_how_often() {
    let events = "events: [Matter.OnOff.Changed]\n            ";
    for (entry, expected) in [
        (
            "[Matter.OnOff.Changed]",
            "`home` in `receiving:` isn't a block",
        ),
        (
            "{\n            max_interval: 5m\n        }",
            "`home` doesn't list the events the app takes from it",
        ),
        (
            "{\n            events: []\n        }",
            "`events:` lists no event",
        ),
        (
            "{\n            events: [Matter.OnOff.Changed, Matter.OnOff.Changed]\n        }",
            "`events:` lists `Matter.OnOff.Changed` twice",
        ),
    ] {
        assert_eq!(
            problems(entry),
            [format!("app.jadpo receiving.invalid: {expected}")]
        );
    }
    for (interval, expected) in [
        (
            "type_at: \"type\"",
            "A Matter connection in `receiving:` has no key `type_at:`",
        ),
        (
            "max_intervals: 5m",
            "A Matter connection in `receiving:` has no key `max_intervals:`",
        ),
        (
            "min_interval: 10",
            "`min_interval:` isn't a duration written out",
        ),
        (
            "max_interval: 0s",
            "`max_interval:` isn't a duration written out",
        ),
        ("max_interval: 2h", "`max_interval:` is longer than an hour"),
        (
            "min_interval: 10m\n            max_interval: 5m",
            "`max_interval:` is shorter than `min_interval:`",
        ),
    ] {
        assert_eq!(
            problems(&format!("{{\n            {events}{interval}\n        }}")),
            [format!("app.jadpo receiving.invalid: {expected}")]
        );
    }
}
