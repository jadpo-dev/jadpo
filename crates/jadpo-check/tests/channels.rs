//! Area 12's channels (chunk WS2), in the checker: `type X = Channel { }`
//! in a domain's `channels/` folder takes `message:`, an `Output`, `key:`,
//! an entity's `id`, and `wire_name:`, and anything else is
//! `channel.settings_invalid`; only an action sends, with
//! `<Channel>.send(key, message)`, and a `GET` that runs one is
//! `route.run_kind`; a `WEBSOCKET` route hears one with `subscribe:`; who
//! may subscribe is the key's record's readers or the channel's line under
//! `channels:`, and a channel that lets nobody in is
//! `policy.channel_ungranted`; a test asserts what was sent with `assert
//! sent`, and a test socket's `.received` lists what it heard.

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

const FILES: [(&str, &str); 6] = [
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
        "domains/devices/types/lamp_command.jadpo",
        "/// What a lamp is told.\ntype LampCommand = Output {\n    on: Bool\n}\n",
    ),
    (
        "domains/devices/actions/record_report.jadpo",
        "use devices/entities { Lamp, LampNotFound }\nuse devices/types { LampReport }\n\n/// Keeps what a lamp reports.\naction record_report(lamp_id: Lamp.id, input: LampReport) fails LampNotFound -> Unit {\n    attempt Lamp.update(lamp_id) {\n        set: {\n            on: input.on\n        }\n    }\n}\n",
    ),
];

const CHANNEL_PATH: &str = "domains/devices/channels/lamp_commands.jadpo";
const CHANNEL: &str = "use devices/entities { Lamp }\nuse devices/types { LampCommand }\n\n/// The commands sent to one lamp.\ntype LampCommands = Channel {\n    key: Lamp.id\n    message: LampCommand\n}\n";

const SWITCH_PATH: &str = "domains/devices/actions/switch_lamp.jadpo";
const SWITCH: &str = "use devices/entities { Lamp, LampNotFound }\nuse devices/types { LampCommand }\nuse devices/channels { LampCommands }\n\n/// Turns a lamp on or off, and tells the lamp.\naction switch_lamp(lamp_id: Lamp.id, command: LampCommand) fails LampNotFound -> Unit {\n    var lamp: Lamp = attempt Lamp.update(lamp_id) {\n        set: {\n            on: command.on\n        }\n    }\n    LampCommands.send(lamp.id, command)\n}\n";

const ROUTE_PATH: &str = "domains/devices/routes/lamps.jadpo";

/// The lamps' socket, holding `items`.
fn route(items: &str) -> String {
    format!(
        "use devices/entities {{ Lamp }}\nuse devices/types {{ LampReport }}\nuse devices/actions {{ record_report }}\nuse devices/channels {{ LampCommands }}\n\n/// Lamps.\nroutes Lamps {{\n    prefix: /lamps\n\n    /// A lamp's live connection.\n    WEBSOCKET /{{lamp: Lamp.id}}/live {{\n{items}    }}\n}}\n"
    )
}

const SOCKET: &str = "        input: LampReport\n        output: Unit\n        subscribe: LampCommands(lamp)\n        run: record_report(lamp, input)\n";

const TEST_PATH: &str = "domains/devices/routes/lamps.test.jadpo";
const TEST: &str = "use devices/entities { Hub, Lamp }\nuse devices/types { LampCommand }\nuse devices/actions { switch_lamp }\nuse devices/channels { LampCommands }\n\ntest \"switching a lamp tells that lamp\" {\n    var hub: Hub = make.Hub {\n        name: \"Hallway\"\n    }\n    var lamp: Lamp = make.Lamp {\n        hub_id: hub.id\n        on: false\n    }\n    var live: TestSocket = socket {\n        path: \"/lamps/{lamp}/live\"\n        params: {\n            lamp: lamp.id\n        }\n        as: Principal.service(hub)\n    }\n    attempt switch_lamp(lamp.id, LampCommand {\n        on: true\n    })\n    assert sent LampCommands(lamp.id)\n    assert sent LampCommands(lamp.id) == LampCommand { on: true }\n    assert live.received == [LampCommand { on: true }]\n}\n";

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

/// The lamp example checks clean: a channel keyed by a lamp, an action
/// that sends to it, a socket that hears it and a test that asserts what
/// was sent and what the socket heard.
#[test]
fn a_channel_its_send_its_socket_and_its_test_check_clean() {
    assert_eq!(
        problems(&[
            (CHANNEL_PATH, CHANNEL),
            (SWITCH_PATH, SWITCH),
            (ROUTE_PATH, &route(SOCKET)),
            (TEST_PATH, TEST),
        ]),
        NONE
    );
}

/// A channel's block holds `key:`, `message:` and `wire_name:` only, its
/// message an `Output` and its key an entity's `id`.
#[test]
fn a_channels_settings_are_checked() {
    let problems = |files: &[(&str, &str)]| -> Vec<String> {
        problems(files)
            .into_iter()
            .filter(|p| !p.contains("layout.unused_declaration"))
            .collect()
    };
    let channel = |body: &str| {
        format!(
            "use devices/entities {{ Lamp }}\nuse devices/types {{ LampCommand, LampReport }}\n\n/// The commands sent to one lamp.\ntype LampCommands = Channel {{\n{body}}}\n"
        )
    };
    assert_eq!(
        problems(&[(CHANNEL_PATH, &channel("    key: Lamp.id\n"))]),
        [format!(
            "{CHANNEL_PATH} channel.settings_invalid: `LampCommands` doesn't say what its messages are"
        )]
    );
    assert_eq!(
        problems(&[(
            CHANNEL_PATH,
            &channel("    key: Lamp.id\n    message: LampReport\n")
        )]),
        [format!(
            "{CHANNEL_PATH} channel.settings_invalid: `LampCommands`'s messages are `LampReport`, which isn't an `Output`"
        )]
    );
    assert_eq!(
        problems(&[(
            CHANNEL_PATH,
            &channel("    key: Lamp.on\n    message: LampCommand\n")
        )]),
        [format!(
            "{CHANNEL_PATH} channel.settings_invalid: `LampCommands` is keyed by `Lamp.on`, which isn't an entity's `id`"
        )]
    );
    assert_eq!(
        problems(&[(
            CHANNEL_PATH,
            &channel("    key: Lamp.id\n    message: LampCommand\n    on: Bool\n")
        )]),
        [format!(
            "{CHANNEL_PATH} channel.settings_invalid: `LampCommands` can't hold `on:`"
        )]
    );
    assert_eq!(
        problems(&[(
            CHANNEL_PATH,
            &channel("    key: Lamp.id\n    message: LampCommand\n    wire_name: \"reply\"\n")
        )]),
        [format!(
            "{CHANNEL_PATH} channel.settings_invalid: `LampCommands`'s `wire_name:` is one of the frames Jadpo sends itself"
        )]
    );
    assert_eq!(
        problems(&[(
            CHANNEL_PATH,
            &channel(
                "    key: Lamp.id\n    message: LampCommand\n    wire_name: \"lamp.command\"\n"
            )
        )]),
        NONE
    );
}

/// Only an action sends, with the key then the message.
#[test]
fn only_an_action_sends_to_a_channel() {
    let helper = SWITCH.replace(
        "    LampCommands.send(lamp.id, command)\n}\n",
        "    LampCommands.send(lamp.id, tell(lamp.id, command))\n}\n\nfunction tell(lamp_id: Lamp.id, command: LampCommand) -> LampCommand {\n    LampCommands.send(lamp_id, command)\n    return command\n}\n",
    );
    assert_eq!(
        problems(&[(CHANNEL_PATH, CHANNEL), (SWITCH_PATH, &helper)]),
        [format!(
            "{SWITCH_PATH} channel.send_invalid: A function can't send to `LampCommands`"
        )]
    );
    let missing_key = SWITCH.replace(
        "LampCommands.send(lamp.id, command)",
        "LampCommands.send(command)\n    LampCommands.send(lamp.id, command)",
    );
    assert_eq!(
        problems(&[(CHANNEL_PATH, CHANNEL), (SWITCH_PATH, &missing_key)]),
        [format!(
            "{SWITCH_PATH} type.argument_count: `LampCommands.send` takes a key and a message"
        )]
    );
    // A send makes a device act, so a `GET` never runs one.
    let ping = "use devices/entities { Lamp }\nuse devices/types { LampCommand }\nuse devices/channels { LampCommands }\n\n/// Tells a lamp to turn on, and writes nothing.\naction ping_lamp(lamp_id: Lamp.id) -> LampCommand {\n    var command: LampCommand = LampCommand {\n        on: true\n    }\n    LampCommands.send(lamp_id, command)\n    return command\n}\n";
    let get = "use devices/entities { Lamp }\nuse devices/types { LampCommand }\nuse devices/actions { ping_lamp }\n\n/// Lamps.\nroutes Lamps {\n    prefix: /lamps\n\n    /// Turns a lamp on.\n    GET /{lamp: Lamp.id}/on {\n        output: LampCommand\n        run: ping_lamp(lamp)\n    }\n}\n";
    let found = problems(&[
        (CHANNEL_PATH, CHANNEL),
        ("domains/devices/actions/ping_lamp.jadpo", ping),
        (ROUTE_PATH, get),
    ]);
    assert!(
        found
            .iter()
            .any(|p| p.contains("route.run_kind") && p.contains("sends to a channel")),
        "{found:?}"
    );
}

/// `subscribe:` names a channel and its key, from a placeholder.
#[test]
fn a_socket_subscribes_to_a_channel_at_its_key() {
    let not_a_channel = SOCKET.replace(
        "subscribe: LampCommands(lamp)",
        "subscribe: LampReport(lamp)",
    );
    let found = problems(&[
        (CHANNEL_PATH, CHANNEL),
        (ROUTE_PATH, &route(&not_a_channel)),
    ]);
    assert_eq!(
        found,
        [format!(
            "{ROUTE_PATH} route.websocket_invalid: `WEBSOCKET /lamps/{{lamp}}/live` subscribes to `LampReport`, which isn't a channel"
        )]
    );
    let no_key = SOCKET.replace("subscribe: LampCommands(lamp)", "subscribe: LampCommands");
    assert_eq!(
        problems(&[(CHANNEL_PATH, CHANNEL), (ROUTE_PATH, &route(&no_key))]),
        [format!(
            "{ROUTE_PATH} route.websocket_invalid: `WEBSOCKET /lamps/{{lamp}}/live` doesn't say which `LampCommands` key its client hears"
        )]
    );
}

/// A socket the client only listens on holds `subscribe:` and no
/// `input:`, `output:` or `run:` (chunk WS2b); a test's `.send` on one is
/// `semantic.request_invalid`, since it takes no message, and its
/// `.received` lists what it heard.
#[test]
fn a_socket_the_client_only_listens_on_checks() {
    let listening = "        subscribe: LampCommands(lamp)\n";
    let hooked =
        "        subscribe: LampCommands(lamp)\n        opened: note_open(lamp, socket_id)\n";
    let note_open = (
        "domains/devices/actions/note_open.jadpo",
        "use devices/entities { Lamp, LampNotFound }\n\n/// Notes that a lamp's socket opened.\naction note_open(lamp_id: Lamp.id, socket_id: SocketId) fails LampNotFound -> Unit {\n    attempt Lamp.update(lamp_id) {\n        set: {\n            on: false\n        }\n    }\n}\n",
    );
    let unused = |found: Vec<String>| -> Vec<String> {
        found
            .into_iter()
            .filter(|p| !p.contains("layout.unused_declaration"))
            .collect()
    };
    assert_eq!(
        unused(problems(&[
            (CHANNEL_PATH, CHANNEL),
            (SWITCH_PATH, SWITCH),
            (ROUTE_PATH, &route(listening)),
            (TEST_PATH, TEST),
        ])),
        NONE
    );
    let hooked_route = route(hooked).replace(
        "use devices/actions { record_report }",
        "use devices/actions { note_open, record_report }",
    );
    assert_eq!(
        unused(problems(&[
            (CHANNEL_PATH, CHANNEL),
            note_open,
            (ROUTE_PATH, &hooked_route),
        ])),
        NONE
    );
    // `output:` or `run:` without `input:` takes no message, as before.
    let replies = "        subscribe: LampCommands(lamp)\n        output: Unit\n";
    assert_eq!(
        problems(&[(CHANNEL_PATH, CHANNEL), (ROUTE_PATH, &route(replies))]),
        [format!(
            "{ROUTE_PATH} route.websocket_invalid: `WEBSOCKET /lamps/{{lamp}}/live` names a reply but takes no message"
        )]
    );
    // A test sends nothing on a socket that takes no message.
    let sends = TEST.replace(
        "    assert sent LampCommands(lamp.id)\n",
        "    var refused: Response = live.send(LampCommand {\n        on: true\n    })\n    assert refused.status == 400\n    assert sent LampCommands(lamp.id)\n",
    );
    assert_eq!(
        unused(problems(&[
            (CHANNEL_PATH, CHANNEL),
            (SWITCH_PATH, SWITCH),
            (ROUTE_PATH, &route(listening)),
            (TEST_PATH, &sends),
        ])),
        [format!(
            "{TEST_PATH} semantic.request_invalid: `live.send` sends a message, and this socket's route takes none: its client only listens"
        )]
    );
}

/// A channel lets in its key's record's readers, or its line under
/// `channels:`; one that lets nobody in is `policy.channel_ungranted`.
#[test]
fn a_channel_that_lets_nobody_in_is_ungranted() {
    let unread = FILES[2].1.replace("        read: [hub_id]\n", "");
    let found = problems(&[
        ("domains/devices/entities/lamp.jadpo", &unread),
        (CHANNEL_PATH, CHANNEL),
    ]);
    assert!(
        found.iter().any(|p| p
            == &format!(
                "{CHANNEL_PATH} policy.channel_ungranted: Nobody may subscribe to `devices.LampCommands`"
            )),
        "{found:?}"
    );
    // A line under `channels:` lets in who it names instead.
    let policy = "use devices\n\npolicy {\n    channels: {\n        devices.LampCommands: [Access.authenticated]\n    }\n}\n";
    let found = problems(&[
        ("domains/devices/entities/lamp.jadpo", &unread),
        (CHANNEL_PATH, CHANNEL),
        ("policy.jadpo", policy),
    ]);
    assert!(
        !found.iter().any(|p| p.contains("policy.channel_ungranted")),
        "{found:?}"
    );
    // A channel without a key needs a line.
    let keyless = CHANNEL.replace("    key: Lamp.id\n", "");
    assert_eq!(
        problems(&[(CHANNEL_PATH, &keyless)]),
        [format!(
            "{CHANNEL_PATH} policy.channel_ungranted: Nobody may subscribe to `devices.LampCommands`"
        )]
    );
    assert_eq!(
        problems(&[(CHANNEL_PATH, &keyless), ("policy.jadpo", policy)]),
        NONE
    );
}

/// A test socket hears only what its route subscribes to, and `assert
/// sent` names a channel and its key.
#[test]
fn assert_sent_and_received_are_checked() {
    let unsubscribed = SOCKET.replace("        subscribe: LampCommands(lamp)\n", "");
    let found = problems(&[
        (CHANNEL_PATH, CHANNEL),
        (SWITCH_PATH, SWITCH),
        (ROUTE_PATH, &route(&unsubscribed)),
        (TEST_PATH, TEST),
    ]);
    assert_eq!(
        found,
        [format!(
            "{TEST_PATH} channel.send_invalid: This socket's route subscribes to no channel"
        )]
    );
    let not_channel = TEST.replace(
        "    assert sent LampCommands(lamp.id)\n",
        "    assert sent LampCommand(lamp.id)\n",
    );
    let found = problems(&[
        (CHANNEL_PATH, CHANNEL),
        (SWITCH_PATH, SWITCH),
        (ROUTE_PATH, &route(SOCKET)),
        (TEST_PATH, &not_channel),
    ]);
    assert_eq!(
        found,
        [format!(
            "{TEST_PATH} channel.send_invalid: `assert sent` is given something other than a channel and its key"
        )]
    );
}

/// A household app (chunk WS2b): `tenant: Household`, its members and
/// lamps, and a channel each household's panels hear.
const HOME_APP: (&str, &str) = (
    "app.jadpo",
    "use home/entities { Member }\n\napplication {}\n\nprincipal {\n    user: {\n        subject: Member.handle\n    }\n}\n",
);

const HOME_FILES: [(&str, &str); 9] = [
    (
        "authentication.jadpo",
        "authentication {\n    browser_session: {\n        cookie: \"home_session\"\n    }\n}\n",
    ),
    (
        "domains/home/types/handle.jadpo",
        "type Handle = Text {\n    min_length: 3\n    max_length: 40\n}\n",
    ),
    (
        "domains/home/types/label.jadpo",
        "type Label = Text {\n    min_length: 1\n    max_length: 80\n}\n",
    ),
    (
        "domains/home/types/household_role.jadpo",
        "/// What someone may do in a household.\ntype HouseholdRole = Enum {\n    owner\n    member\n}\n",
    ),
    (
        "domains/home/types/alert.jadpo",
        "use home/types { Label }\n\n/// What a household's panels show.\ntype Alert = Output {\n    text: Label\n}\n",
    ),
    (
        "domains/home/entities/member.jadpo",
        "use home/types { Handle }\n\n/// Someone who signs in.\nentity Member {\n    id: Uuid\n    handle: Handle {\n        unique: true\n    }\n\n    policy: {\n        create: [Access.public]\n        read: [id]\n        tenant: Tenancy.shared\n    }\n}\n",
    ),
    (
        "domains/home/entities/household.jadpo",
        "use home/types { HouseholdRole, Label }\n\n/// A home: the tenant.\nentity Household {\n    id: Uuid\n    name: Label\n\n    policy: {\n        read: [HouseholdRole.owner, HouseholdRole.member]\n    }\n}\n",
    ),
    (
        "domains/home/entities/household_member.jadpo",
        "use home/entities { Household, Member }\nuse home/types { HouseholdRole }\n\n/// Someone who lives in a household.\nentity HouseholdMember {\n    id: Uuid\n    household_id: Household.id {\n        on_delete: OnDelete.cascade\n    }\n    member_id: Member.id {\n        on_delete: OnDelete.cascade\n    }\n    role: HouseholdRole\n\n    membership: {\n        scope: household_id\n        member: member_id\n        role: role\n    }\n\n    policy: {\n        create: [HouseholdRole.owner]\n        read: [HouseholdRole.owner, member_id]\n    }\n}\n",
    ),
    (
        "domains/home/entities/lamp.jadpo",
        "use home/entities { Household }\nuse home/types { HouseholdRole, Label }\n\n/// A household's lamp, and the code only its owners may read.\nentity Lamp {\n    id: Uuid\n    household_id: Household.id {\n        on_delete: OnDelete.cascade\n    }\n    name: Label\n    on: Bool\n    code: Label {\n        policy: {\n            read: [HouseholdRole.owner]\n        }\n    }\n\n    policy: {\n        create: [HouseholdRole.owner]\n        read: [HouseholdRole.owner, HouseholdRole.member]\n        update: [HouseholdRole.owner]\n    }\n}\n",
    ),
];

const HOME_POLICY: (&str, &str) = (
    "policy.jadpo",
    "use home/entities { Household }\n\npolicy {\n    tenant: Household\n}\n",
);

const ALERTS_PATH: &str = "domains/home/channels/household_alerts.jadpo";
const ALERTS: &str = "use home/entities { Household }\nuse home/types { Alert }\n\n/// What every panel of one household shows.\ntype HouseholdAlerts = Channel {\n    key: Household.id\n    message: Alert\n}\n";

const PANELS_PATH: &str = "domains/home/routes/panels.jadpo";
const PANELS: &str = "use home/entities { Household }\nuse home/channels { HouseholdAlerts }\n\n/// Each household's panels.\nroutes Panels {\n    prefix: /panels\n\n    /// A panel hears its household's alerts, and sends nothing.\n    WEBSOCKET /{household: Household.id} {\n        subscribe: HouseholdAlerts(household)\n    }\n}\n";

const RAISE_PATH: &str = "domains/home/actions/raise_alert.jadpo";

/// `raise_alert`, sending `text` to the lamp's household.
fn raise(text: &str) -> String {
    format!(
        "use home/entities {{ Lamp, LampNotFound }}\nuse home/types {{ Alert }}\nuse home/channels {{ HouseholdAlerts }}\n\n/// Turns a lamp on, and tells its household.\naction raise_alert(lamp_id: Lamp.id) fails LampNotFound -> Unit {{\n    var lamp: Lamp = attempt Lamp.update(lamp_id) {{\n        set: {{\n            on: true\n        }}\n    }}\n    HouseholdAlerts.send(lamp.household_id, Alert {{\n        text: {text}\n    }})\n}}\n"
    )
}

fn home_problems(files: &[(&str, &str)]) -> Vec<String> {
    let db = Database::default();
    let mut all: Vec<(&str, &str)> = vec![HOME_APP];
    all.extend_from_slice(&HOME_FILES);
    all.extend_from_slice(files);
    let project = support::project_with_migrated_records(&db, Layout::Project, &all, &[]);
    jadpo_check::check(&db, project)
        .iter()
        .filter(|d| {
            !matches!(
                d.rule.id,
                "record.out_of_date" | "import.unused" | "layout.unused_declaration"
            )
        })
        .map(|d| {
            let path = d
                .primary
                .as_ref()
                .map_or("", |label| label.span.path.as_str());
            format!("{path} {}: {}", d.rule.id, d.message)
        })
        .collect()
}

/// In an app with a `tenant:`, a channel for a whole household is keyed
/// by the household's `id`, and one without a key is
/// `channel.settings_invalid` (chunk WS2b, Richard's decision of
/// 2026-12-24): a request has no tenant of its own.
#[test]
fn a_channel_in_a_tenant_app_is_keyed_by_the_tenant() {
    let raise = raise("lamp.name");
    assert_eq!(
        home_problems(&[
            HOME_POLICY,
            (ALERTS_PATH, ALERTS),
            (RAISE_PATH, &raise),
            (PANELS_PATH, PANELS),
        ]),
        NONE
    );
    let keyless = ALERTS.replace("    key: Household.id\n", "");
    let line = (
        "policy.jadpo",
        "use home\nuse home/entities { Household }\n\npolicy {\n    tenant: Household\n    channels: {\n        home.HouseholdAlerts: [Access.authenticated]\n    }\n}\n",
    );
    assert_eq!(
        home_problems(&[line, (ALERTS_PATH, &keyless)]),
        [format!(
            "{ALERTS_PATH} channel.settings_invalid: `HouseholdAlerts` has no key, in an app with a `tenant:`"
        )]
    );
    // A line naming the household's roles lets in its members.
    let members = (
        "policy.jadpo",
        "use home\nuse home/entities { Household }\nuse home/types { HouseholdRole }\n\npolicy {\n    tenant: Household\n    channels: {\n        home.HouseholdAlerts: [HouseholdRole.member]\n    }\n}\n",
    );
    assert_eq!(
        home_problems(&[
            members,
            (ALERTS_PATH, ALERTS),
            (RAISE_PATH, &raise),
            (PANELS_PATH, PANELS),
        ]),
        NONE
    );
}

/// A channel's message is held to what everyone who may subscribe may
/// read (area 12, "Channels"; chunk WS2b): a field one subscriber can't
/// read is `policy.output_field_unproved`.
#[test]
fn a_message_field_a_subscriber_cant_read_is_unproved() {
    // A lamp's own commands, heard by whoever may read the lamp: its
    // fields go to them.
    let tell = (
        "domains/devices/actions/tell_lamp.jadpo",
        "use devices/entities { Lamp, LampNotFound }\nuse devices/types { LampCommand }\nuse devices/channels { LampCommands }\n\n/// Turns a lamp over, and tells the lamp what it was.\naction tell_lamp(lamp_id: Lamp.id) fails LampNotFound -> Unit {\n    var lamp: Lamp = attempt Lamp.get(lamp_id)\n    var turned: Lamp = Lamp.update(lamp) {\n        set: {\n            on: not lamp.on\n        }\n    }\n    LampCommands.send(turned.id, LampCommand {\n        on: turned.on\n    })\n}\n",
    );
    let unused = |found: Vec<String>| -> Vec<String> {
        found
            .into_iter()
            .filter(|p| !p.contains("layout.unused_declaration"))
            .collect()
    };
    assert_eq!(unused(problems(&[(CHANNEL_PATH, CHANNEL), tell])), NONE);
    // Anyone signed in may subscribe, and only the lamp's hub may read it.
    let anyone = (
        "policy.jadpo",
        "use devices\n\npolicy {\n    channels: {\n        devices.LampCommands: [Access.authenticated]\n    }\n}\n",
    );
    assert_eq!(
        unused(problems(&[(CHANNEL_PATH, CHANNEL), tell, anyone])),
        [format!(
            "domains/devices/actions/tell_lamp.jadpo policy.output_field_unproved: `tell_lamp` sends `Lamp.on` to `LampCommands`, which not everyone who may subscribe may read"
        )]
    );
    // What decided that a message is sent is held to it too.
    let decided = (
        "domains/devices/actions/tell_lamp.jadpo",
        "use devices/entities { Lamp, LampNotFound }\nuse devices/types { LampCommand }\nuse devices/channels { LampCommands }\n\n/// Turns a lamp off, if it is on, and tells the lamp.\naction tell_lamp(lamp_id: Lamp.id) fails LampNotFound -> Unit {\n    var lamp: Lamp = attempt Lamp.get(lamp_id)\n    if (lamp.on) {\n        Lamp.update(lamp) {\n            set: {\n                on: false\n            }\n        }\n        LampCommands.send(lamp_id, LampCommand {\n            on: false\n        })\n    }\n}\n",
    );
    assert_eq!(
        unused(problems(&[(CHANNEL_PATH, CHANNEL), decided, anyone])),
        [format!(
            "domains/devices/actions/tell_lamp.jadpo policy.output_field_unproved: `tell_lamp` sends a value decided by `Lamp.on` to `LampCommands`, which not everyone who may subscribe may read"
        )]
    );
    // A household's members hear its alerts: a lamp's name, which they
    // read, but not its code, which only owners read, though only an
    // owner turns a lamp on.
    assert_eq!(
        home_problems(&[
            HOME_POLICY,
            (ALERTS_PATH, ALERTS),
            (RAISE_PATH, &raise("lamp.code")),
            (PANELS_PATH, PANELS),
        ]),
        [format!(
            "{RAISE_PATH} policy.output_field_unproved: `raise_alert` sends `Lamp.code` to `HouseholdAlerts`, which not everyone who may subscribe may read"
        )]
    );
    // An action passed what it sends is checked where it is called.
    let relay = (
        "domains/home/actions/relay_alert.jadpo",
        "use home/entities { Household, Lamp, LampNotFound }\nuse home/types { Alert, Label }\nuse home/channels { HouseholdAlerts }\n\n/// Turns a lamp on, and sends its household some words.\naction relay_alert(lamp_id: Lamp.id, household_id: Household.id, words: Label) fails LampNotFound -> Unit {\n    attempt Lamp.update(lamp_id) {\n        set: {\n            on: true\n        }\n    }\n    HouseholdAlerts.send(household_id, Alert {\n        text: words\n    })\n}\n",
    );
    let raising = |field: &str| {
        format!(
            "use home/entities {{ Lamp, LampNotFound }}\nuse home/actions {{ relay_alert }}\n\n/// Turns a lamp off, and tells its household about it.\naction raise_alert(lamp_id: Lamp.id) fails LampNotFound -> Unit {{\n    var lamp: Lamp = attempt Lamp.update(lamp_id) {{\n        set: {{\n            on: false\n        }}\n    }}\n    attempt relay_alert(lamp.id, lamp.household_id, lamp.{field})\n}}\n"
        )
    };
    let relaying = |field: &str| {
        home_problems(&[
            HOME_POLICY,
            (ALERTS_PATH, ALERTS),
            relay,
            (RAISE_PATH, &raising(field)),
            (PANELS_PATH, PANELS),
        ])
    };
    assert_eq!(relaying("name"), NONE);
    assert_eq!(
        relaying("code"),
        [format!(
            "{RAISE_PATH} policy.output_field_unproved: `raise_alert` passes `Lamp.code` to `relay_alert`, which sends it to `HouseholdAlerts`, though not everyone who may subscribe may read it"
        )]
    );
}
