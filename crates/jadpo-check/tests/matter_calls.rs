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

/// `Lamp` with a second endpoint it may have and a list of more, which
/// anyone reads and `update` may change.
fn lamp_of_parts(update: &str) -> String {
    LAMP.replace(
        "    on: Bool\n",
        "    spare: Matter.Endpoint?\n    parts: List<Matter.Endpoint>\n    on: Bool\n",
    )
    .replace(
        "read: [Access.authenticated]",
        "read: [Access.public, Access.system]",
    )
    .replace(
        "update: [Access.authenticated]",
        &format!("update: [{update}]"),
    )
}

/// The app's problems when a route anyone may call runs `go(lamp_id)`,
/// written as `go`, with `update` on `Lamp`, `lines` under `actions:` and
/// `extra` files.
fn reached_problems(update: &str, lines: &[&str], go: &str, extra: &[(&str, &str)]) -> Vec<String> {
    let lamp = lamp_of_parts(update);
    let policy = if lines.is_empty() {
        "policy {\n    actions: {}\n}\n".to_string()
    } else {
        format!(
            "use lighting\n\npolicy {{\n    actions: {{\n        {}\n    }}\n}}\n",
            lines.join("\n        ")
        )
    };
    let route = "use lighting/actions { go }\nuse lighting/entities { Lamp }\n\n/// The lamps.\nroutes Lamps {\n    prefix: /lamps\n\n    /// Does it.\n    POST /{lamp_id: Lamp.id}/go {\n        authentication: RouteAuthentication.none\n        status: SuccessStatus.no_content\n        run: go(lamp_id)\n    }\n}\n";
    let mut files = vec![
        ("domains/lighting/actions/go.jadpo", go),
        ("domains/lighting/routes/lamps.jadpo", route),
    ];
    if !lines.is_empty() {
        files.push(("policy.jadpo", policy.as_str()));
    }
    files.extend_from_slice(extra);
    let app = format!(
        "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}        }}\n    }}\n    events: {{\n        store: main\n    }}\n}}\n"
    );
    let mut all = vec![
        ("app.jadpo", app.as_str()),
        ("config.jadpo", CONFIG),
        ("domains/lighting/entities/lamp.jadpo", lamp.as_str()),
        ("domains/lighting/failures/lamp_offline.jadpo", OFFLINE),
        ("domains/lighting/failures/lamp_gone.jadpo", GONE),
        ("domains/lighting/failures/setting_refused.jadpo", REFUSED),
    ];
    all.extend(files);
    support::problems(Layout::Project, &all)
        .into_iter()
        .filter(|problem| {
            ![
                "layout.unused_declaration",
                "config.unused",
                "import.unused",
                "event.never_emitted",
            ]
            .iter()
            .any(|rule| problem.contains(&format!(" {rule}")))
                && !problem.contains(" migration.")
                && !problem.contains(" record.")
        })
        .collect()
}

/// Sends `on` to `endpoint`, as an action's statement.
fn on(endpoint: &str) -> String {
    format!("    attempt home.on_off.on({endpoint}) {{\n        unreachable: LampOffline\n    }}\n")
}

/// `on(endpoint)` in a `some(part)` arm of a match on `subject`.
fn on_some(subject: &str) -> String {
    format!(
        "    match {subject} {{\n        some(part) -> {{\n            attempt home.on_off.on(part) {{\n                unreachable: LampOffline\n            }}\n        }}\n        none -> {{}}\n    }}\n"
    )
}

/// An endpoint that came from a record's field through names that never
/// change is that record's, however the call is written: the command
/// updates it, so its `update:` decides and no line is needed.
#[test]
fn an_endpoint_is_followed_back_to_the_record_it_was_read_from() {
    let bodies = [
        ("written in place", on("lamp.endpoint")),
        ("in parentheses", on("((lamp).endpoint)")),
        (
            "a variable",
            format!(
                "    var part: Matter.Endpoint = lamp.endpoint\n{}",
                on("part")
            ),
        ),
        (
            "a variable of a variable",
            format!(
                "    var part: Matter.Endpoint = (lamp.endpoint)\n    var again: Matter.Endpoint = part\n{}",
                on("(again)")
            ),
        ),
        ("a nullable field's binding", on_some("lamp.spare")),
        (
            "a nullable variable's binding",
            format!(
                "    var spare: Matter.Endpoint? = lamp.spare\n{}",
                on_some("spare")
            ),
        ),
        (
            "a match's value",
            format!(
                "    var part: Matter.Endpoint = match lamp.spare {{\n        some(spare) -> spare\n        none -> reject LampOffline\n    }}\n{}",
                on("part")
            ),
        ),
        (
            "a match falling back to the same record",
            format!(
                "    var part: Matter.Endpoint = match lamp.spare {{\n        some(spare) -> spare\n        none -> lamp.endpoint\n    }}\n{}",
                on("part")
            ),
        ),
    ];
    for (how, body) in &bodies {
        let go = action("go", body);
        assert_eq!(
            reached_problems("Access.public", &[], &go, &[]),
            Vec::<String>::new(),
            "{how}\n{go}"
        );
        let refused = reached_problems("Access.system", &[], &go, &[]);
        assert!(
            has(
                &refused,
                "policy.effect_ungranted: `POST /lamps/{lamp_id}/go` changes `Lamp` records"
            ),
            "{how}\n{refused:#?}"
        );
    }
}

/// Any other endpoint is read from no record, so the command needs its
/// action's
/// own line under `actions:`, whatever else the action reaches.
#[test]
fn a_command_to_an_endpoint_of_no_record_always_needs_its_actions_line() {
    let one = "use lighting/entities { Lamp }\n\n/// Which lamp to use.\nlibrary picking {\n    /// The lamp itself.\n    function one(lamp: Lamp) -> Lamp {\n        return lamp\n    }\n}\n";
    let other = "    var other: Lamp = attempt Lamp.get(lamp_id)\n";
    let bodies = [
        ("the first of a list", on_some("list.first(lamp.parts)")),
        ("a function's record", on("picking.one(lamp).endpoint")),
        (
            "a variable that may change",
            format!(
                "    var mut part: Matter.Endpoint = lamp.endpoint\n{other}    part = other.endpoint\n{}",
                on("part")
            ),
        ),
        (
            "a record that may change after the endpoint was read",
            format!(
                "    var mut held: Lamp = lamp\n    var part: Matter.Endpoint = held.endpoint\n{other}    held = other\n{}",
                on("part")
            ),
        ),
        (
            "one of two records",
            format!(
                "{other}    var part: Matter.Endpoint = match lamp.spare {{\n        some(spare) -> spare\n        none -> other.endpoint\n    }}\n{}",
                on("part")
            ),
        ),
    ];
    for (how, body) in &bodies {
        let mut go = action("go", body);
        if body.contains("picking.one(") {
            go = format!("use lighting/libraries {{ picking }}\n{go}");
        }
        let extra = [("domains/lighting/libraries/picking.jadpo", one)];
        let extra: &[(&str, &str)] = if body.contains("picking.one(") {
            &extra
        } else {
            &[]
        };
        assert_eq!(
            reached_problems("Access.public", &[], &go, extra),
            [
                "domains/lighting/routes/lamps.jadpo policy.effect_ungranted: `POST /lamps/{lamp_id}/go` sends `home.on_off.on` to an endpoint read from no record"
            ],
            "{how}\n{go}"
        );
        assert_eq!(
            reached_problems(
                "Access.public",
                &["lighting.go: [Access.public]"],
                &go,
                extra
            ),
            Vec::<String>::new(),
            "{how}\n{go}"
        );
    }
}

const SWITCH_PART: &str = "use app { home }\nuse lighting/failures { LampOffline }\n\n/// Switches an endpoint on.\naction switch_part(part: Matter.Endpoint) fails LampOffline -> Unit {\n    attempt home.on_off.on(part) {\n        unreachable: LampOffline\n    }\n}\n";

/// The line is the action's own that sends the command: one its caller
/// has doesn't cover it.
#[test]
fn an_action_given_an_endpoint_needs_its_own_line_wherever_it_is_called_from() {
    let go = format!(
        "use lighting/actions {{ switch_part }}\n{}",
        action("go", "    attempt switch_part(lamp.endpoint)\n").replace("use app { home }\n", "")
    );
    let extra = [("domains/lighting/actions/switch_part.jadpo", SWITCH_PART)];
    let expected = [
        "domains/lighting/routes/lamps.jadpo policy.effect_ungranted: `POST /lamps/{lamp_id}/go` sends `home.on_off.on` to an endpoint read from no record",
    ];
    assert_eq!(
        reached_problems("Access.public", &[], &go, &extra),
        expected
    );
    assert_eq!(
        reached_problems(
            "Access.public",
            &["lighting.go: [Access.public]"],
            &go,
            &extra
        ),
        expected
    );
    assert_eq!(
        reached_problems(
            "Access.public",
            &["lighting.switch_part: [Access.public]"],
            &go,
            &extra
        ),
        Vec::<String>::new()
    );
}

/// An entry that depends on a record lets nobody send such a command,
/// even in an action that writes a record of that kind: there is no
/// record to check it on, and the command would go out before the write
/// was refused.
#[test]
fn an_entry_that_depends_on_a_record_lets_nobody_command_an_endpoint_of_no_record() {
    let line = |entries: &str| {
        format!(
            "use lighting/entities {{ Lamp }}\n\nuse lighting\n\npolicy {{\n    actions: {{\n        lighting.go: [{entries}]\n    }}\n}}\n"
        )
    };
    let person = "/// Someone.\nentity Person {\n    id: Uuid\n    handle: Text {\n        max_length: 40\n        unique: true\n    }\n\n    policy: {\n        read: [Access.authenticated]\n    }\n}\n";
    let app = format!(
        "use lighting/entities {{ Person }}\n\napplication {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}        }}\n    }}\n    events: {{\n        store: main\n    }}\n}}\n\nprincipal {{\n    user: {{\n        subject: Person.handle\n    }}\n}}\n"
    );
    let lamp = lamp_of_parts("owner_id").replace(
        "    on: Bool\n",
        "    owner_id: Person.id {\n        on_delete: OnDelete.cascade\n    }\n    on: Bool\n",
    );
    let lamp = format!("use lighting/entities {{ Person }}\n\n{lamp}");
    let changes =
        "    Lamp.update(lamp) {\n        set: {\n            on: true\n        }\n    }\n";
    let route = "use lighting/actions { go }\nuse lighting/entities { Lamp }\n\n/// The lamps.\nroutes Lamps {\n    prefix: /lamps\n\n    /// Does it.\n    POST /{lamp_id: Lamp.id}/go {\n        status: SuccessStatus.no_content\n        run: go(lamp_id)\n    }\n}\n";
    let found = |entries: &str, body: &str| {
        let go = action("go", body);
        let policy = line(entries);
        support::problems(
            Layout::Project,
            &[
                ("app.jadpo", app.as_str()),
                (
                    "authentication.jadpo",
                    "authentication {\n    browser_session: {\n        cookie: \"home_session\"\n    }\n}\n",
                ),
                ("config.jadpo", CONFIG),
                ("policy.jadpo", policy.as_str()),
                ("domains/lighting/entities/person.jadpo", person),
                ("domains/lighting/entities/lamp.jadpo", lamp.as_str()),
                ("domains/lighting/failures/lamp_offline.jadpo", OFFLINE),
                ("domains/lighting/actions/go.jadpo", go.as_str()),
                ("domains/lighting/routes/lamps.jadpo", route),
            ],
        )
        .into_iter()
        .filter(|problem| problem.contains(" policy.") || problem.contains(" type."))
        .collect::<Vec<_>>()
    };
    let traced = format!("{}{changes}", on("lamp.endpoint"));
    let untraced = format!("{}{changes}", on_some("list.first(lamp.parts)"));
    assert_eq!(found("Lamp.owner_id", &traced), Vec::<String>::new());
    assert_eq!(
        found("Lamp.owner_id", &untraced),
        [
            "domains/lighting/routes/lamps.jadpo policy.effect_ungranted: `POST /lamps/{lamp_id}/go` runs `go`, which nobody may call"
        ]
    );
    // An entry beside it that needs no record still lets in whom it names.
    assert_eq!(
        found("Lamp.owner_id, Access.authenticated", &untraced),
        Vec::<String>::new()
    );
}

/// The system is let in the same way: a subscriber, a later run or any
/// other work of its own needs the line to name `Access.system`.
#[test]
fn the_system_needs_the_line_too() {
    let asked = "use lighting/entities { Lamp }\n\n/// Someone asked for a lamp to be switched on.\ntype LampOnAsked = Event {\n    lamp_id: Lamp.id\n}\n";
    let answer = format!(
        "use lighting/actions {{ switch_part }}\n{}",
        action("answer", "    attempt switch_part(lamp.endpoint)\n")
            .replace("use app { home }\n", "")
    );
    let subscriber = "use lighting/actions { answer }\nuse lighting/events { LampOnAsked }\n\n/// Switches it on.\nsubscriber switch_when_asked {\n    on: LampOnAsked\n    run: answer(event.lamp_id)\n}\n";
    let go = "use lighting/entities { Lamp }\nuse lighting/events { LampOnAsked }\n\n/// Asks for it.\naction go(lamp_id: Lamp.id) -> Unit {\n    emit LampOnAsked {\n        lamp_id: lamp_id\n    }\n}\n";
    let extra = [
        ("domains/lighting/events/lamp_on_asked.jadpo", asked),
        ("domains/lighting/actions/answer.jadpo", answer.as_str()),
        ("domains/lighting/actions/switch_part.jadpo", SWITCH_PART),
        (
            "domains/lighting/subscribers/switch_when_asked.jadpo",
            subscriber,
        ),
    ];
    let public = "lighting.go: [Access.public]";
    assert_eq!(
        reached_problems("Access.system", &[public], go, &extra),
        [
            "domains/lighting/subscribers/switch_when_asked.jadpo policy.system_grant_missing: `switch_when_asked` runs as the system, which nothing lets send `home.on_off.on` to an endpoint read from no record"
        ]
    );
    assert_eq!(
        reached_problems(
            "Access.system",
            &[public, "lighting.switch_part: [Access.system]"],
            go,
            &extra
        ),
        Vec::<String>::new()
    );
    // A later run is the system's, so asking for one is no way round it.
    let later = format!(
        "use lighting/actions {{ switch_part }}\n{}",
        action(
            "go",
            "    later.run(after: 1m, key: lamp_id, run: switch_part(lamp.endpoint))\n"
        )
        .replace("use app { home }\n", "")
        .replace("use lighting/failures { LampOffline }\n", "")
        .replace(", LampOffline", "")
    );
    let extra = [("domains/lighting/actions/switch_part.jadpo", SWITCH_PART)];
    let found = reached_problems("Access.system", &[], &later, &extra);
    assert!(
        has(
            &found,
            "domains/lighting/actions/go.jadpo policy.system_grant_missing: `switch_part` runs as the system, which nothing lets send `home.on_off.on` to an endpoint read from no record"
        ),
        "{found:#?}"
    );
}

/// So do a schedule's action and a batch's, each run as the system.
#[test]
fn a_schedule_and_a_batch_need_the_line_too() {
    let go = "use lighting/entities { Lamp }\n\n/// Does nothing.\naction go(lamp_id: Lamp.id) -> Unit {\n    assert lamp_id == lamp_id\n}\n";
    let public = "lighting.go: [Access.public]";

    let first = "use app { home }\nuse lighting/failures { LampOffline }\n\n/// Switches on the newest device's first part.\naction switch_newest() fails LampOffline -> Unit {\n    var page: Page<Matter.Device> = home.devices.list()\n    match list.first(page.items) {\n        some(device) -> {\n            match list.first(device.endpoints) {\n                some(part) -> {\n                    attempt home.on_off.on(part.endpoint) {\n                        unreachable: LampOffline\n                    }\n                }\n                none -> {}\n            }\n        }\n        none -> {}\n    }\n}\n";
    let nightly = "use lighting/actions { switch_newest }\n\n/// Switches it on each night.\nschedule switch_nightly {\n    every: 1d\n    run: switch_newest()\n}\n";
    let extra = [
        ("domains/lighting/actions/switch_newest.jadpo", first),
        ("domains/lighting/schedules/switch_nightly.jadpo", nightly),
    ];
    assert_eq!(
        reached_problems("Access.system", &[public], go, &extra),
        [
            "domains/lighting/schedules/switch_nightly.jadpo policy.system_grant_missing: `switch_nightly` runs as the system, which nothing lets send `home.on_off.on` to an endpoint read from no record"
        ]
    );
    // A line that names only people doesn't let the system in.
    let people = "lighting.switch_newest: [Access.public]";
    assert!(has(
        &reached_problems("Access.system", &[public, people], go, &extra),
        "domains/lighting/schedules/switch_nightly.jadpo policy.system_grant_missing:"
    ));
    let system = "lighting.switch_newest: [Access.system]";
    assert_eq!(
        reached_problems("Access.system", &[public, system], go, &extra),
        Vec::<String>::new()
    );

    let page = "/// A page of lamps.\ntype LampPage = Input {\n    page_size: PageSize {\n        default: 25\n    }\n    after: PageCursor {\n        optional: true\n    }\n}\n";
    let query = "use lighting/entities { Lamp }\nuse lighting/types { LampPage }\n\n/// Every lamp.\nquery lamps(page: LampPage) -> Page<Lamp> {\n    from: Lamp\n    order: [Lamp.id asc]\n    page: {\n        size: page.page_size\n        after: page.after\n    }\n}\n";
    let start = "use lighting/actions { switch_part }\nuse lighting/queries { lamps }\nuse lighting/types { LampPage }\n\n/// Switches every lamp on.\naction switch_all(page: LampPage) -> BatchRun {\n    return batches.each(\n        from: lamps(page),\n        each: lamp -> switch_part(lamp.endpoint)\n    )\n}\n";
    let extra = [
        ("domains/lighting/types/lamp_page.jadpo", page),
        ("domains/lighting/queries/lamps.jadpo", query),
        ("domains/lighting/actions/switch_part.jadpo", SWITCH_PART),
        ("domains/lighting/actions/switch_all.jadpo", start),
    ];
    let refused = |lines: &[&str]| {
        has(
            &reached_problems("Access.system", lines, go, &extra),
            "domains/lighting/actions/switch_all.jadpo policy.system_grant_missing: `switch_part` runs as the system, which nothing lets send `home.on_off.on` to an endpoint read from no record",
        )
    };
    assert!(refused(&[public]));
    assert!(!refused(&[public, "lighting.switch_part: [Access.system]"]));
}

/// A tool an agent calls over MCP needs the line as a route does: for a
/// command to an endpoint read from no record, and to reach the fabric.
#[test]
fn a_tool_needs_the_line_as_a_route_does() {
    let app = format!(
        "use lighting/entities {{ Person }}\n\napplication {{\n    field_encryption_key: config.field_encryption_key\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}        }}\n    }}\n    events: {{\n        store: main\n    }}\n}}\n\nprincipal {{\n    user: {{\n        subject: Person.handle\n    }}\n}}\n"
    );
    let config = CONFIG.replace(
        "config {\n",
        "config {\n    field_encryption_key: EncryptionKey\n    site: Url\n",
    );
    let authentication = "authentication {\n    browser_session: {\n        cookie: \"home_session\"\n        origin: config.site\n    }\n    oauth_provider: {\n        issuer: config.site\n        consent: \"/oauth/consent\"\n        scopes: {\n            lamps: {\n                token: \"lamps\"\n                description: \"Switch your lamps\"\n            }\n        }\n    }\n}\n";
    let person = "/// Someone.\nentity Person {\n    id: Uuid\n    handle: Text {\n        max_length: 40\n        unique: true\n    }\n\n    policy: {\n        read: [id]\n    }\n}\n";
    let first = action("switch_first", &on_some("list.first(lamp.parts)"));
    let direct = action("switch_lamp", &on("lamp.endpoint"));
    let count = "use app { home }\nuse lighting/types { DeviceCount }\n\n/// How many devices there are.\naction count_devices() -> DeviceCount {\n    var devices: Page<Matter.Device> = home.devices.list()\n    return DeviceCount {\n        devices: list.count(devices.items)\n    }\n}\n";
    let lamp = lamp_of_parts("Access.authenticated");
    let tools = "use lighting/actions { count_devices, switch_first, switch_lamp }\n\n/// The lamps an agent may switch.\ntools LampTools {\n    actions: [count_devices, switch_first, switch_lamp]\n}\n";
    let found = |policy: Option<&str>| {
        let mut files = vec![
            ("app.jadpo", app.as_str()),
            ("config.jadpo", config.as_str()),
            ("authentication.jadpo", authentication),
            ("domains/lighting/entities/person.jadpo", person),
            ("domains/lighting/entities/lamp.jadpo", lamp.as_str()),
            ("domains/lighting/failures/lamp_offline.jadpo", OFFLINE),
            (
                "domains/lighting/types/device_count.jadpo",
                "/// How many devices there are.\ntype DeviceCount = Output {\n    devices: Int\n}\n",
            ),
            (
                "domains/lighting/actions/switch_first.jadpo",
                first.as_str(),
            ),
            (
                "domains/lighting/actions/switch_lamp.jadpo",
                direct.as_str(),
            ),
            ("domains/lighting/actions/count_devices.jadpo", count),
            ("domains/lighting/tools/lamp_tools.jadpo", tools),
        ];
        files.extend(policy.map(|policy| ("policy.jadpo", policy)));
        let mut found: Vec<String> = support::problems(Layout::Project, &files)
            .into_iter()
            .filter(|problem| problem.contains(" policy.") || problem.contains(" tools."))
            .collect();
        found.sort();
        found
    };
    assert_eq!(
        found(None),
        [
            "domains/lighting/tools/lamp_tools.jadpo policy.effect_ungranted: `tool count_devices` runs `home.devices.list`, and no line under `actions:` lets it",
            "domains/lighting/tools/lamp_tools.jadpo policy.effect_ungranted: `tool switch_first` sends `home.on_off.on` to an endpoint read from no record"
        ]
    );
    assert_eq!(
        found(Some(
            "use lighting\n\npolicy {\n    actions: {\n        lighting.count_devices: [Access.authenticated]\n        lighting.switch_first: [Access.authenticated]\n    }\n}\n"
        )),
        Vec::<String>::new()
    );
}

/// The permissions report lists each command to an endpoint read from no
/// record with the action that sends it and who its line lets send it.
#[test]
fn the_permissions_report_lists_commands_to_an_endpoint_of_no_record() {
    let app = format!(
        "application {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        home: {{\n{HOME}        }}\n    }}\n    events: {{\n        store: main\n    }}\n}}\n"
    );
    let lamp = LAMP.replace(
        "    endpoint: Matter.Endpoint {\n        unique: true\n    }\n",
        "    spare: Matter.Endpoint?\n    place: LampPlace\n",
    );
    let lamp = format!("use lighting/types {{ LampPlace }}\n\n{lamp}");
    let placed = action("switch_placed", &on("lamp.place.endpoint"));
    let unlisted = SWITCH_PART
        .replace("switch_part", "dim_part")
        .replace("on_off.on", "on_off.off");
    let spare = action("switch_spare", &on_some("lamp.spare"));
    let files = [
        ("app.jadpo", app.as_str()),
        ("config.jadpo", CONFIG),
        (
            "policy.jadpo",
            "use lighting\n\npolicy {\n    actions: {\n        lighting.switch_part: [Access.authenticated, Access.system]\n    }\n}\n",
        ),
        ("domains/lighting/entities/lamp.jadpo", lamp.as_str()),
        (
            "domains/lighting/types/lamp_place.jadpo",
            "/// Where a lamp is.\ntype LampPlace = Object {\n    endpoint: Matter.Endpoint\n}\n",
        ),
        ("domains/lighting/failures/lamp_offline.jadpo", OFFLINE),
        (
            "domains/lighting/actions/switch_placed.jadpo",
            placed.as_str(),
        ),
        ("domains/lighting/actions/switch_part.jadpo", SWITCH_PART),
        ("domains/lighting/actions/dim_part.jadpo", unlisted.as_str()),
        (
            "domains/lighting/actions/switch_spare.jadpo",
            spare.as_str(),
        ),
    ];
    let db = jadpo_db::Database::default();
    let project = support::project(&db, Layout::Project, &files);
    let report = jadpo_check::policy::report::report(&db, project);
    for line in [
        "Commands to its `spare` and `place.endpoint`, `on_off.on`, update the record: whoever may update it may send them, or an action's line under `actions:`.",
        "## Commands to an endpoint read from no record",
        "| `on_off.off` | `lighting.dim_part` | nobody |",
        "| `on_off.on` | `lighting.switch_part` | `Access.authenticated`, `Access.system` |",
    ] {
        assert!(
            report.markdown.lines().any(|found| found == line),
            "{line}\n{}",
            report.markdown
        );
    }
    let json: String = report
        .json
        .to_document()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    assert!(
        json.contains(
            "\"commands\":[{\"action\":\"lighting.dim_part\",\"command\":\"on_off.off\",\"who\":[]},{\"action\":\"lighting.switch_part\",\"command\":\"on_off.on\",\"who\":[\"Access.authenticated\",\"Access.system\"]}]"
        ),
        "{json}"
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
