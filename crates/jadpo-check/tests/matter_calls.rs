//! A Matter cluster's calls (area 11, "Commands, reads and writes"; area
//! 9, "Commands to a Matter device"; chunk MT5): each of a cluster's
//! commands, a `write_` for each attribute a client may write and `read`,
//! on the connection, the endpoint first; their fields and values checked
//! against Jadpo's definitions; mapped at the call as a provider's
//! failures are; a toggle a changing call with no key; and the
//! connection's `timeout:`, `rate_limit:` and `audit:`.

use crate::support;

use jadpo_db::Layout;

const CONFIG: &str = "config {\n    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.\n    home_fabric: Matter.Fabric\n    /// How long the command log keeps its entries.\n    matter_log_retention: Duration\n}\n";

const LAMP: &str = "/// A lamp, and the part of a Matter device that switches it.\nentity Lamp {\n    id: Uuid\n    endpoint: Matter.Endpoint {\n        unique: true\n    }\n    on: Bool\n\n    policy: {\n        read: [Access.authenticated]\n        update: [Access.authenticated]\n    }\n}\n";

const OFFLINE: &str = "/// The lamp didn't answer.\ntype LampOffline = Failure {\n    kind: FailureKind.unavailable\n    message: \"That lamp didn't answer.\"\n}\n";

const GONE: &str = "/// The lamp's device left.\ntype LampGone = Failure {\n    kind: FailureKind.not_found\n    message: \"That lamp's device has gone.\"\n}\n";

const REFUSED: &str = "/// The device refused.\ntype SettingRefused = Failure {\n    kind: FailureKind.rejected\n    message: \"The device refused that.\"\n}\n";

const HOME: &str = "            driver: Driver.matter\n            fabric: config.home_fabric\n            domains: [lighting]\n";

/// The app's problems with `home` as its connection and `extra` files.
fn problems_with(home: &str, extra: &[(&str, &str)]) -> Vec<String> {
    let app = format!(
        "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{home}        }}\n    }}\n    events: {{\n        store: main\n    }}\n}}\n"
    );
    let mut files = vec![
        ("app.jadpo", app.as_str()),
        ("config.jadpo", CONFIG),
        ("domains/lighting/entities/lamp.jadpo", LAMP),
        ("domains/lighting/failures/lamp_offline.jadpo", OFFLINE),
        ("domains/lighting/failures/lamp_gone.jadpo", GONE),
        ("domains/lighting/failures/setting_refused.jadpo", REFUSED),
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

fn problems(extra: &[(&str, &str)]) -> Vec<String> {
    problems_with(HOME, extra)
}

/// An action in `lighting` that loads the lamp and runs `body` with it,
/// failing with `LampNotFound` and each of `fails`.
fn action_failing(name: &str, fails: &[&str], body: &str) -> String {
    let used = if fails.is_empty() {
        String::new()
    } else {
        format!("use lighting/failures {{ {} }}\n", fails.join(", "))
    };
    let listed: Vec<&str> = std::iter::once("LampNotFound")
        .chain(fails.iter().copied())
        .collect();
    format!(
        "use app {{ home }}\nuse lighting/entities {{ Lamp, LampNotFound }}\n{used}\n/// Does something to a lamp.\naction {name}(lamp_id: Lamp.id) fails {} -> Unit {{\n    var lamp: Lamp = attempt Lamp.get(lamp_id)\n{body}}}\n",
        listed.join(", ")
    )
}

/// An action that fails only with `LampOffline` beside `LampNotFound`.
fn action(name: &str, body: &str) -> String {
    action_failing(name, &["LampOffline"], body)
}

fn has(problems: &[String], expected: &str) -> bool {
    problems.iter().any(|problem| problem.contains(expected))
}

#[test]
fn an_action_commands_writes_and_reads_an_endpoint() {
    let switch = action_failing(
        "switch_lamp",
        &["LampGone", "LampOffline"],
        "    attempt home.on_off.off(lamp.endpoint) {\n        unreachable: LampOffline\n        device_gone: LampGone\n    }\n",
    );
    let dim = action_failing(
        "dim_lamp",
        &["LampOffline", "SettingRefused"],
        "    attempt home.level_control.move_to_level(lamp.endpoint, level: 128, transition_time: 1s) {\n        unreachable: LampOffline\n        unsupported: SettingRefused\n    }\n",
    );
    let heat = action_failing(
        "heat_room",
        &["SettingRefused"],
        "    attempt home.thermostat.write_occupied_heating_setpoint(lamp.endpoint, 21degC) {\n        refused: SettingRefused\n    }\n",
    );
    let mode = action_failing(
        "heat_mode",
        &["SettingRefused"],
        "    attempt home.thermostat.write_system_mode(lamp.endpoint, Matter.Thermostat.SystemMode.heat) {\n        refused: SettingRefused\n    }\n",
    );
    let toggle = action(
        "toggle_lamp",
        "    attempt home.on_off.toggle(lamp.endpoint) {\n        unreachable: LampOffline\n    }\n",
    );
    let read = "use app { home }\nuse lighting/entities { Lamp, LampNotFound }\nuse lighting/failures { LampOffline }\n\n/// The thermostat's state now.\naction read_room(lamp_id: Lamp.id) fails LampNotFound, LampOffline -> Temperature? {\n    var lamp: Lamp = attempt Lamp.get(lamp_id)\n    var state: Matter.Thermostat.State = attempt home.thermostat.read(lamp.endpoint) {\n        unreachable: LampOffline\n    }\n    return state.occupied_heating_setpoint\n}\n";
    let found = problems(&[
        ("domains/lighting/actions/switch_lamp.jadpo", &switch),
        ("domains/lighting/actions/dim_lamp.jadpo", &dim),
        ("domains/lighting/actions/heat_room.jadpo", &heat),
        ("domains/lighting/actions/heat_mode.jadpo", &mode),
        ("domains/lighting/actions/toggle_lamp.jadpo", &toggle),
        ("domains/lighting/actions/read_room.jadpo", read),
    ]);
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn a_cluster_call_is_checked_against_jadpos_definitions() {
    let cases: Vec<(String, &str)> = vec![
        (
            action(
                "flip",
                "    attempt home.on_off.flip(lamp.endpoint) {\n        unreachable: LampOffline\n    }\n",
            ),
            "semantic.unknown_callee: `home.on_off` has no `flip`",
        ),
        (
            action(
                "cool",
                "    attempt home.thermostat.write_local_temperature(lamp.endpoint, 21degC) {\n        unreachable: LampOffline\n    }\n",
            ),
            "semantic.unknown_callee: `home.thermostat` can't write `local_temperature`",
        ),
        (
            action(
                "heat",
                "    attempt home.thermostat.write_occupied_heating_setpoint(lamp.endpoint, 21) {\n        unreachable: LampOffline\n    }\n",
            ),
            "type.unit_required:",
        ),
        (
            action(
                "dim",
                "    attempt home.level_control.move_to_level(lamp.endpoint, transition_time: 1s) {\n        unreachable: LampOffline\n    }\n",
            ),
            "type.argument_count: `home.level_control.move_to_level` needs `level:`",
        ),
        (
            action(
                "dim",
                "    attempt home.level_control.move_to_level(lamp.endpoint, level: 128, speed: 2) {\n        unreachable: LampOffline\n    }\n",
            ),
            "type.argument_count: `home.level_control.move_to_level` has no `speed:`",
        ),
        (
            action("switch", "    home.on_off.on(lamp.endpoint)\n"),
            "failure.attempt_required: `home.on_off.on(...)` can fail at runtime, and nothing handles it",
        ),
        (
            action_failing(
                "switch",
                &["LampGone"],
                "    attempt home.on_off.on(lamp.endpoint) {\n        unreachable: LampGone\n    }\n",
            ),
            "failure.mapping_kind:",
        ),
        (
            action(
                "switch",
                "    attempt home.on_off.on(lamp.endpoint) {\n        invalid: LampOffline\n    }\n",
            ),
            "home.on_off.on",
        ),
        (
            action(
                "switch",
                "    attempt home.on_off.toggle(lamp.endpoint) {\n        unreachable: LampOffline\n    }\n    attempt home.on_off.on(lamp.endpoint) {\n        unreachable: LampOffline\n    }\n",
            ),
            "step.unkeyed:",
        ),
    ];
    for (text, expected) in cases {
        let found = problems(&[("domains/lighting/actions/act.jadpo", &text)]);
        assert!(has(&found, expected), "{expected}\n{text}\n{found:#?}");
    }
}

#[test]
fn only_an_action_calls_a_cluster() {
    let function = "use app { home }\n\n/// Switches from a function.\nfunction switch(endpoint: Matter.Endpoint) -> Unit {\n    home.on_off.on(endpoint)\n}\n";
    let found = problems(&[("domains/lighting/functions/switch.jadpo", function)]);
    assert!(
        has(
            &found,
            "effect.function_persistence: A function can't call `home.on_off.on`"
        ),
        "{found:#?}"
    );
}

#[test]
fn every_lamp_is_switched_by_a_subscriber_never_a_loop() {
    let looping = "use app { home }\nuse lighting/entities { Lamp }\nuse lighting/failures { LampOffline }\n\n/// Switches lamps off.\naction all_off(lamps: List<Lamp>) fails LampOffline -> Unit {\n    for lamp in lamps {\n        attempt home.on_off.off(lamp.endpoint) {\n            unreachable: LampOffline\n        }\n    }\n}\n";
    let found = problems(&[("domains/lighting/actions/all_off.jadpo", looping)]);
    assert!(has(&found, "effect.call_in_loop:"), "{found:#?}");
}

#[test]
fn the_connection_says_how_long_a_call_waits_how_often_and_how_long_its_log_is_kept() {
    let home = format!(
        "{HOME}            timeout: 10s\n            rate_limit: {{\n                commands: 5\n                within: 1s\n            }}\n            audit: {{\n                retention: {{\n                    after: config.matter_log_retention\n                }}\n            }}\n"
    );
    assert_eq!(problems_with(&home, &[]), Vec::<String>::new());
    let cases = [
        (
            format!("{HOME}            timeout: 45s\n"),
            "connection.value_invalid: `home`'s `timeout:` is longer than 30 seconds",
        ),
        (
            format!(
                "{HOME}            rate_limit: {{\n                commands: 0\n                within: 1s\n            }}\n"
            ),
            "connection.value_invalid: `home`'s `rate_limit:`",
        ),
        (
            format!(
                "{HOME}            audit: {{\n                retention: {{\n                    after: config.home_fabric\n                }}\n            }}\n"
            ),
            "connection.value_invalid: `home`'s `audit:`",
        ),
    ];
    for (home, expected) in cases {
        let found = problems_with(&home, &[]);
        assert!(has(&found, expected), "{expected}\n{found:#?}");
    }
}

#[test]
fn a_command_to_a_records_endpoint_needs_its_update_grant() {
    let unlisted_lamp = LAMP
        .replace("        update: [Access.authenticated]\n", "")
        .replace("read: [Access.authenticated]", "read: [Access.public]");
    let switch = action(
        "switch_lamp",
        "    attempt home.on_off.on(lamp.endpoint) {\n        unreachable: LampOffline\n    }\n",
    );
    let app = format!(
        "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}        }}\n    }}\n    events: {{\n        store: main\n    }}\n}}\n"
    );
    let route = "use lighting/actions { switch_lamp }\nuse lighting/entities { Lamp }\n\n/// The lamps.\nroutes Lamps {\n    prefix: /lamps\n\n    /// Switches one on.\n    POST /{lamp_id: Lamp.id}/on {\n        authentication: RouteAuthentication.none\n        status: SuccessStatus.no_content\n        run: switch_lamp(lamp_id)\n    }\n}\n";
    let files = [
        ("app.jadpo", app.as_str()),
        ("config.jadpo", CONFIG),
        (
            "domains/lighting/entities/lamp.jadpo",
            unlisted_lamp.as_str(),
        ),
        ("domains/lighting/failures/lamp_offline.jadpo", OFFLINE),
        ("domains/lighting/failures/lamp_gone.jadpo", GONE),
        ("domains/lighting/failures/setting_refused.jadpo", REFUSED),
        (
            "domains/lighting/actions/switch_lamp.jadpo",
            switch.as_str(),
        ),
        ("domains/lighting/routes/lamps.jadpo", route),
    ];
    let found = support::problems(Layout::Project, &files);
    assert!(
        found
            .iter()
            .any(|problem| problem.contains(" policy.effect_ungranted:")
                && problem.contains("changes `Lamp` records")),
        "{found:#?}"
    );
}

const SWITCH_ON: &str = "use app { home }\nuse lighting/failures { LampOffline }\n\n/// Switches an endpoint on.\naction switch_on(endpoint: Matter.Endpoint) fails LampOffline -> Unit {\n    attempt home.on_off.on(endpoint) {\n        unreachable: LampOffline\n    }\n}\n";

/// A test of `switch_on` whose body is `body`, with `fakes` scripted.
fn switch_test(fakes: &str, body: &str) -> String {
    format!(
        "use app {{ home }}\nuse lighting/failures {{ LampOffline }}\n\ntest \"a plug switches on\" {{\n{fakes}    var plug: Matter.Device = make.Matter.Device {{\n        device_types: [Matter.DeviceType.on_off_plug_in_unit]\n    }}\n{body}}}\n"
    )
}

/// A test pairs a simulated device with `make.Matter.Device`, scripts its
/// calls' answers in `fakes:` and reads what was sent from `.requests`
/// (area 11, "Matter in development and tests").
#[test]
fn a_test_makes_a_device_scripts_its_answers_and_reads_its_requests() {
    let body = "    match list.first(plug.endpoints) {\n        some(part) -> {\n            attempt switch_on(part.endpoint)\n            assert home.on_off.on.requests == [Matter.OnOff.On {\n                endpoint: part.endpoint\n            }]\n        }\n        none -> {\n            assert list.count(plug.endpoints) == 1\n        }\n    }\n";
    let good = switch_test(
        "    fakes: {\n        home.on_off.on: [unreachable, lost]\n        home.thermostat.read: [refused]\n    }\n",
        body,
    );
    let found = problems(&[
        ("domains/lighting/actions/switch_on.jadpo", SWITCH_ON),
        ("domains/lighting/actions/switch_on.test.jadpo", &good),
    ]);
    assert!(found.is_empty(), "{found:#?}");

    let cases = [
        // A device type Jadpo doesn't know.
        (
            "make.Matter.Device {\n        device_types: [Matter.DeviceType.on_off_plug_in_unit]\n    }",
            "make.Matter.Device {\n        device_types: [Matter.DeviceType.on_off_plug]\n    }",
            "",
        ),
        // A field the builder doesn't take.
        (
            "make.Matter.Device {\n        device_types: [Matter.DeviceType.on_off_plug_in_unit]\n    }",
            "make.Matter.Device {\n        device_types: [Matter.DeviceType.on_off_plug_in_unit]\n        lable: \"Desk\"\n    }",
            "type.unknown_field",
        ),
        // A device needs its device types.
        (
            "make.Matter.Device {\n        device_types: [Matter.DeviceType.on_off_plug_in_unit]\n    }",
            "make.Matter.Device {\n        label: \"Desk\"\n    }",
            "type.missing_field",
        ),
        // A feature is one of its cluster's.
        (
            "make.Matter.Device {\n        device_types: [Matter.DeviceType.on_off_plug_in_unit]\n    }",
            "make.Matter.Device {\n        device_types: [Matter.DeviceType.on_off_plug_in_unit]\n        features: [Matter.DeviceType.thermostat]\n    }",
            "type.mismatch",
        ),
        // A write has no `.requests`, being no command.
        (
            "assert home.on_off.on.requests == [",
            "assert home.thermostat.write_system_mode.requests == [",
            "semantic.unknown_name",
        ),
    ];
    for (from, to, rule) in cases {
        let text = good.replace(from, to);
        let found = problems(&[
            ("domains/lighting/actions/switch_on.jadpo", SWITCH_ON),
            ("domains/lighting/actions/switch_on.test.jadpo", &text),
        ]);
        assert!(!found.is_empty(), "{to}: {found:#?}");
        if !rule.is_empty() {
            assert!(has(&found, &format!("{rule}:")), "{to}: {found:#?}");
        }
    }
    // A command answers nothing to script but its conditions and `lost`.
    let valued = good.replace("[unreachable, lost]", "[Matter.OnOff.State {}]");
    let found = problems(&[
        ("domains/lighting/actions/switch_on.jadpo", SWITCH_ON),
        ("domains/lighting/actions/switch_on.test.jadpo", &valued),
    ]);
    assert!(!found.is_empty(), "{found:#?}");
    // `make.Matter.Device` is a test's alone.
    let made = "use app { home }\n\n/// Makes a device.\naction fake_device() -> Unit {\n    var plug: Matter.Device = make.Matter.Device {\n        device_types: [Matter.DeviceType.on_off_plug_in_unit]\n    }\n}\n";
    let found = problems(&[("domains/lighting/actions/fake_device.jadpo", made)]);
    assert!(!found.is_empty(), "{found:#?}");
}
