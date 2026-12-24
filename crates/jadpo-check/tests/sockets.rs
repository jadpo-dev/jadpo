//! Area 7's WebSocket routes (chunk WS1), in the checker: `WEBSOCKET
//! /path { }` takes `input:`, an `Input`, and `output:`, its reply's type,
//! as a `POST` does, and runs an action on each message, whose result is
//! the `output:`, signed in, limited and held to policy as any route;
//! anything else a route holds is `route.websocket_invalid`, as is a
//! socket that takes nothing, takes something other than an `Input` or a
//! message with no `output:`, or runs something other than an action;
//! `subscribe:` is WS2's, and a Workers deployable's sockets WS3's. A route test opens one with `socket { path: }` and sends it a
//! message with `.send`, which gives the reply as a `Response`.

use jadpo_db::{Database, Layout};

use crate::support;

const APP: (&str, &str) = (
    "app.jadpo",
    "use devices/entities { Hub }\n\napplication {}\n\nprincipal {\n    service: {\n        subject: Hub.name\n    }\n}\n",
);

const AUTHENTICATION: (&str, &str) = (
    "authentication.jadpo",
    "authentication {\n    service_key: {}\n}\n",
);

const FILES: [(&str, &str); 7] = [
    (
        "domains/devices/types/hub_name.jadpo",
        "type HubName = Text {\n    min_length: 1\n    max_length: 60\n}\n",
    ),
    (
        "domains/devices/entities/hub.jadpo",
        "use devices/types { HubName }\n\n/// A home's hub.\nentity Hub {\n    id: Uuid\n    name: HubName {\n        unique: true\n    }\n\n    policy: {\n        create: [Access.public]\n        read: [id]\n    }\n}\n",
    ),
    (
        "domains/devices/entities/lamp.jadpo",
        "use devices/entities { Hub }\n\n/// A lamp.\nentity Lamp {\n    id: Uuid\n    hub_id: Hub.id {\n        on_delete: OnDelete.cascade\n    }\n    on: Bool\n\n    policy: {\n        create: [hub_id]\n        read: [hub_id]\n        update: [hub_id]\n    }\n}\n",
    ),
    (
        "domains/devices/types/lamp_report.jadpo",
        "/// What a lamp reports.\ntype LampReport = Input {\n    on: Bool\n}\n",
    ),
    (
        "domains/devices/types/lamp_state.jadpo",
        "/// A lamp's state.\ntype LampState = Output {\n    on: Bool\n}\n",
    ),
    (
        "domains/devices/actions/record_report.jadpo",
        "use devices/entities { Lamp, LampNotFound }\nuse devices/types { LampReport, LampState }\n\n/// Keeps what a lamp reports.\naction record_report(lamp_id: Lamp.id, input: LampReport) fails LampNotFound -> LampState {\n    var lamp: Lamp = attempt Lamp.update(lamp_id) {\n        set: {\n            on: input.on\n        }\n    }\n    return LampState {\n        on: lamp.on\n    }\n}\n",
    ),
    (
        "domains/devices/queries/lamp_view.jadpo",
        "use devices/entities { Lamp, LampNotFound }\nuse devices/types { LampState }\n\n/// A lamp's state.\nquery lamp_view(lamp_id: Lamp.id) fails LampNotFound -> LampState {\n    from: Lamp\n    where: Lamp.id == lamp_id\n    missing: LampNotFound\n}\n",
    ),
];

const ROUTE_PATH: &str = "domains/devices/routes/lamps.jadpo";
const TEST_PATH: &str = "domains/devices/routes/lamps.test.jadpo";

/// The lamps' routes, the socket holding `items`.
fn route(items: &str) -> String {
    format!(
        "use devices/entities {{ Lamp }}\nuse devices/types {{ LampReport, LampState }}\nuse devices/actions {{ record_report }}\nuse devices/queries {{ lamp_view }}\n\n/// Lamps.\nroutes Lamps {{\n    prefix: /lamps\n\n    /// A lamp's live connection.\n    WEBSOCKET /{{lamp: Lamp.id}}/live {{\n{items}    }}\n}}\n"
    )
}

const SOCKET: &str = "        input: LampReport\n        output: LampState\n        run: record_report(lamp, input)\n";

fn problems(files: &[(&str, &str)]) -> Vec<String> {
    problems_in(APP, files)
}

fn problems_in(app: (&str, &str), files: &[(&str, &str)]) -> Vec<String> {
    let db = Database::default();
    let mut all: Vec<(&str, &str)> = vec![app, AUTHENTICATION];
    all.extend_from_slice(&FILES);
    all.extend_from_slice(files);
    let project = support::project_with_migrated_records(&db, Layout::Project, &all, &[]);
    jadpo_check::check(&db, project)
        .iter()
        // The API's record is `jadpo api update`'s, and each case imports
        // what all of them use.
        .filter(|d| d.rule.id != "record.out_of_date" && d.rule.id != "import.unused")
        .map(|d| {
            let path = d
                .primary
                .as_ref()
                .map_or("", |label| label.span.path.as_str());
            format!("{path} {}: {}", d.rule.id, d.message)
        })
        .collect()
}

const NONE: &[&str] = &[];

const TEST: &str = "use devices/entities { Hub, Lamp }\nuse devices/types { LampReport, LampState }\n\ntest \"a lamp's report is kept and answered\" {\n    var hub: Hub = make.Hub {\n        name: \"Hallway\"\n    }\n    var lamp: Lamp = make.Lamp {\n        hub_id: hub.id\n        on: false\n    }\n    var live: TestSocket = socket {\n        path: \"/lamps/{lamp}/live\"\n        params: {\n            lamp: lamp.id\n        }\n        as: Principal.service(hub)\n    }\n    var response: Response = live.send(LampReport {\n        on: true\n    })\n    assert response.status == 200\n    assert response.output == LampState {\n        on: true\n    }\n}\n";

/// A socket route and a route test that opens it and sends it a message
/// check clean.
#[test]
fn a_socket_route_and_its_test_check_clean() {
    assert_eq!(
        problems(&[(ROUTE_PATH, &route(SOCKET)), (TEST_PATH, TEST)]),
        NONE
    );
    // Limited as any route.
    assert_eq!(
        problems(&[(
            ROUTE_PATH,
            &route(&format!(
                "        rate_limit: {{\n            requests: 600\n            within: 1m\n        }}\n{SOCKET}"
            ))
        )]),
        NONE
    );
    // And held to policy as any route: one anyone may open writes only
    // what anyone may.
    assert_eq!(
        problems(&[(
            ROUTE_PATH,
            &route(&format!(
                "        authentication: RouteAuthentication.none\n{SOCKET}"
            ))
        )]),
        [format!(
            "{ROUTE_PATH} policy.public_grant_missing: `WEBSOCKET /lamps/{{lamp}}/live` lets anyone call it, but not everyone may update `Lamp`"
        )]
    );
}

/// What only a request holds is `route.websocket_invalid`.
#[test]
fn a_socket_holds_only_what_a_socket_takes() {
    for item in [
        "status: SuccessStatus.created",
        "settle: none",
        "confirm: Confirmation.passkey",
        "cache: immutable",
        "deadline: 5s",
    ] {
        let found = problems(&[(ROUTE_PATH, &route(&format!("        {item}\n{SOCKET}")))]);
        let written = item.split(':').next().expect("an item");
        assert_eq!(
            found,
            [format!(
                "{ROUTE_PATH} route.websocket_invalid: `WEBSOCKET /lamps/{{lamp}}/live` can't hold `{written}:`"
            )],
            "{item}"
        );
    }
}

/// A socket that takes nothing, takes what isn't an `Input`, takes a
/// message but names no reply, runs a query, or runs nothing at all.
#[test]
fn a_socket_takes_an_input_and_runs_an_action() {
    let taking_nothing = format!(
        "{ROUTE_PATH} route.websocket_invalid: `WEBSOCKET /lamps/{{lamp}}/live` takes no message and hears no channel"
    );
    assert_eq!(problems(&[(ROUTE_PATH, &route(""))]), [taking_nothing]);
    assert_eq!(
        problems(&[(
            ROUTE_PATH,
            &route("        output: LampState\n        run: record_report(lamp, input)\n")
        )]),
        [format!(
            "{ROUTE_PATH} route.websocket_invalid: `WEBSOCKET /lamps/{{lamp}}/live` runs an action but takes no message"
        )]
    );
    assert_eq!(
        problems(&[(ROUTE_PATH, &route("        output: LampState\n"))]),
        [format!(
            "{ROUTE_PATH} route.websocket_invalid: `WEBSOCKET /lamps/{{lamp}}/live` names a reply but takes no message"
        )]
    );
    assert_eq!(
        problems(&[(
            ROUTE_PATH,
            &route(
                "        input: LampState\n        output: LampState\n        run: record_report(lamp, input)\n"
            )
        )]),
        [format!(
            "{ROUTE_PATH} route.websocket_invalid: `WEBSOCKET /lamps/{{lamp}}/live` takes `LampState`, which isn't an `Input`"
        )]
    );
    assert_eq!(
        problems(&[(
            ROUTE_PATH,
            &route("        input: LampReport\n        run: record_report(lamp, input)\n")
        )]),
        [format!(
            "{ROUTE_PATH} route.websocket_invalid: `WEBSOCKET /lamps/{{lamp}}/live` takes a message but names no reply"
        )]
    );
    assert_eq!(
        problems(&[(
            ROUTE_PATH,
            &route(
                "        input: LampReport\n        output: LampState\n        run: lamp_view(lamp)\n"
            )
        )]),
        [format!(
            "{ROUTE_PATH} route.websocket_invalid: `WEBSOCKET /lamps/{{lamp}}/live` runs `lamp_view`, which is a query"
        )]
    );
    assert_eq!(
        problems(&[(
            ROUTE_PATH,
            &route("        input: LampReport\n        output: LampState\n")
        )]),
        [format!(
            "{ROUTE_PATH} route.run_required: `WEBSOCKET /lamps/{{lamp}}/live` doesn't say what it runs"
        )]
    );
}

/// The reply is exactly what the action returns, an `Output` or `Unit`, as
/// a `POST`'s output is.
#[test]
fn a_sockets_output_is_what_its_action_returns() {
    assert_eq!(
        problems(&[(
            ROUTE_PATH,
            &route(
                "        input: LampReport\n        output: Unit\n        run: record_report(lamp, input)\n"
            )
        )]),
        [format!(
            "{ROUTE_PATH} route.output_mismatch: `WEBSOCKET /lamps/{{lamp}}/live` sends `Unit`, but `record_report` returns `LampState`"
        )]
    );
    assert_eq!(
        problems(&[(
            ROUTE_PATH,
            &route(
                "        input: LampReport\n        output: LampReport\n        run: record_report(lamp, input)\n"
            )
        )]),
        [format!(
            "{ROUTE_PATH} route.output_not_output: `LampReport` isn't an `Output`"
        )]
    );
}

/// The actions a socket runs as it opens and as it ends, which read the
/// socket's id, and for `closed:` how it ended.
const HOOKS: [(&str, &str); 2] = [
    (
        "domains/devices/actions/mark_online.jadpo",
        "use devices/entities { Lamp, LampNotFound }\n\n/// Marks a lamp connected.\naction mark_online(lamp_id: Lamp.id, socket_id: SocketId) fails LampNotFound -> Unit {\n    attempt Lamp.update(lamp_id) {\n        set: {\n            on: true\n        }\n    }\n}\n",
    ),
    (
        "domains/devices/actions/mark_offline.jadpo",
        "use devices/entities { Lamp, LampNotFound }\n\n/// Marks a lamp gone, unless it closed cleanly.\naction mark_offline(lamp_id: Lamp.id, socket_id: SocketId, close: SocketClose) fails LampNotFound -> Unit {\n    attempt Lamp.update(lamp_id) {\n        set: {\n            on: close.code == 1000 and close.reason == \"\"\n        }\n    }\n}\n",
    ),
];

/// The lamps' routes with the socket's `opened:` and `closed:` as
/// `hooks`, which import the actions they run.
fn hooked(hooks: &str) -> String {
    route(&format!("{SOCKET}{hooks}")).replace(
        "use devices/actions { record_report }",
        "use devices/actions { mark_offline, mark_online, record_report }",
    )
}

fn hook_problems(hooks: &str) -> Vec<String> {
    let routes = hooked(hooks);
    let mut files: Vec<(&str, &str)> = HOOKS.to_vec();
    files.push((ROUTE_PATH, &routes));
    problems(&files)
}

/// `opened:` and `closed:` each run an action with the path's
/// placeholders and the socket's id, and `closed:` with how it ended.
#[test]
fn opened_and_closed_run_actions_with_the_socket_s_id_and_its_close() {
    let both = "        opened: mark_online(lamp, socket_id)\n        closed: mark_offline(lamp, socket_id, close)\n";
    assert_eq!(hook_problems(both), NONE);
    // The same action for both.
    assert_eq!(
        hook_problems(
            "        opened: mark_online(lamp, socket_id)\n        closed: mark_online(lamp, socket_id)\n"
        ),
        NONE
    );
    // `socket_id` is a `SocketId`, which only a `SocketId` takes.
    let found = hook_problems("        opened: record_report(lamp, socket_id)\n");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("type.mismatch: `input` takes `LampReport`, not `SocketId`"),
        "{found:?}"
    );
    // `socket_id` is a socket's own: a `POST` has none.
    let post = "use devices/entities { Lamp }\nuse devices/actions { mark_online }\n\n/// Lamps.\nroutes Online {\n    prefix: /online\n\n    /// Marks a lamp online.\n    POST /{lamp: Lamp.id} {\n        run: mark_online(lamp, socket_id)\n    }\n}\n";
    let socket = hooked("        closed: mark_offline(lamp, socket_id, close)\n");
    let mut files: Vec<(&str, &str)> = HOOKS.to_vec();
    files.push(("domains/devices/routes/online.jadpo", post));
    files.push((ROUTE_PATH, &socket));
    let found = problems(&files);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("semantic.unknown_name: `socket_id` isn't something this route reads"),
        "{found:?}"
    );
}

/// An `opened:` or `closed:` that isn't an action, one that passes
/// `input`, and an `opened:` that passes `close`.
#[test]
fn opened_and_closed_are_actions_that_take_no_message() {
    let label = "`WEBSOCKET /lamps/{lamp}/live`";
    for (hooks, problem) in [
        (
            "        opened: lamp_view(lamp)\n",
            format!("{label}'s `opened:` runs `lamp_view`, which is a query"),
        ),
        (
            "        closed: lamp_view(lamp)\n",
            format!("{label}'s `closed:` runs `lamp_view`, which is a query"),
        ),
        (
            "        opened: record_report(lamp, input)\n",
            format!("{label}'s `opened:` passes `input`, but no message comes with it"),
        ),
        (
            "        closed: record_report(lamp, input)\n",
            format!("{label}'s `closed:` passes `input`, but no message comes with it"),
        ),
        (
            "        opened: mark_offline(lamp, socket_id, close)\n",
            format!("{label}'s `opened:` passes `close`, but the socket hasn't ended"),
        ),
    ] {
        assert_eq!(
            hook_problems(hooks),
            [format!("{ROUTE_PATH} route.websocket_invalid: {problem}")],
            "{hooks}"
        );
    }
}

/// `subscribe:` is WS2's.
#[test]
fn a_channel_isnt_built_yet() {
    let found = problems(&[(
        ROUTE_PATH,
        &route(&format!("        subscribe: lamp_changes\n{SOCKET}")),
    )]);
    assert_eq!(
        found,
        [format!(
            "{ROUTE_PATH} toolchain.not_built_yet: `WEBSOCKET /lamps/{{lamp}}/live`'s `subscribe:` isn't built yet"
        )]
    );
}

/// A socket's upgrade is a `GET`, so a `GET` of the same path overlaps it.
#[test]
fn a_get_of_a_sockets_path_overlaps_it() {
    let routes = route(&format!(
        "{SOCKET}    }}\n\n    /// The lamp's state.\n    GET /{{lamp: Lamp.id}}/live {{\n        output: LampState\n        run: lamp_view(lamp)\n"
    ));
    let found = problems(&[(ROUTE_PATH, &routes)]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("route.path_overlap"), "{found:?}");
}

/// A route test's socket holds a path and who it is signed in as, and is
/// sent one message, of the type the route receives.
#[test]
fn a_test_socket_is_opened_on_a_socket_and_sent_what_it_receives() {
    let socket_test = |opened: &str, sent: &str| {
        format!(
            "use devices/entities {{ Hub, Lamp }}\nuse devices/types {{ LampReport, LampState }}\n\ntest \"a socket\" {{\n    var hub: Hub = make.Hub {{\n        name: \"Hallway\"\n    }}\n    var lamp: Lamp = make.Lamp {{\n        hub_id: hub.id\n        on: false\n    }}\n    var live: TestSocket = socket {{\n{opened}    }}\n    var response: Response = live.send({sent})\n    assert response.status == 200\n}}\n"
        )
    };
    let report = "LampReport {\n        on: true\n    }";
    let path = "        path: \"/lamps/{lamp}/live\"\n        params: {\n            lamp: lamp.id\n        }\n";
    let only = |found: Vec<String>, rule: &str| -> Vec<String> {
        found
            .into_iter()
            .filter(|problem| problem.contains(&format!(" {rule}: ")))
            .collect()
    };
    assert_eq!(
        only(
            problems(&[
                (ROUTE_PATH, &route(SOCKET)),
                (
                    TEST_PATH,
                    &socket_test(&format!("{path}        method: HttpMethod.get\n"), report)
                ),
            ]),
            "semantic.request_invalid"
        ),
        [format!(
            "{TEST_PATH} semantic.request_invalid: `method` isn't something a socket holds"
        )]
    );
    assert_eq!(
        only(
            problems(&[
                (ROUTE_PATH, &route(SOCKET)),
                (
                    TEST_PATH,
                    &socket_test("        path: \"/lamps\"\n", report)
                ),
            ]),
            "semantic.request_route_unknown"
        ),
        [format!(
            "{TEST_PATH} semantic.request_route_unknown: No route answers `WEBSOCKET /lamps`"
        )]
    );
    assert_eq!(
        only(
            problems(&[
                (ROUTE_PATH, &route(SOCKET)),
                (
                    TEST_PATH,
                    &socket_test(path, &format!("{report}, {report}"))
                ),
            ]),
            "type.argument_count"
        ),
        [format!(
            "{TEST_PATH} type.argument_count: `live.send` takes one message"
        )]
    );
    let mistyped = problems(&[
        (ROUTE_PATH, &route(SOCKET)),
        (
            TEST_PATH,
            &socket_test(path, "LampState {\n        on: true\n    }"),
        ),
    ]);
    assert!(
        mistyped
            .iter()
            .any(|problem| problem.contains("LampState") && problem.contains("LampReport")),
        "{mistyped:?}"
    );
}

/// A Worker holds a socket in a Durable Object, which is WS3's.
#[test]
fn a_socket_on_workers_isnt_built_yet() {
    let app = APP.1.replace(
        "application {}",
        "application {\n    deployables: {\n        edge: {\n            serves: [main]\n            target: Target.wasm\n        }\n    }\n}",
    );
    let found: Vec<String> = problems_in((APP.0, &app), &[(ROUTE_PATH, &route(SOCKET))])
        .into_iter()
        .filter(|problem| problem.contains("toolchain.not_built_yet"))
        .collect();
    assert_eq!(
        found,
        [format!(
            "{ROUTE_PATH} toolchain.not_built_yet: `WEBSOCKET /lamps/{{lamp}}/live` isn't built yet on Workers"
        )]
    );
}
