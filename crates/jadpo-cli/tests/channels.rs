//! Channels over real sockets (area 12, "Channels"; area 9, "Who may
//! subscribe to a channel"; area 7, "WebSockets"; chunk WS2). One project,
//! hubs that hold a socket open for each of their lamps, each socket
//! subscribed to its own lamp's commands, is served by `jadpo dev` here,
//! interpreted, and in `deployable.rs` as two servers of its compiled
//! native deployable on one database, a lamp's socket held by one and its
//! command switched on the other. On each: switching a lamp sends the
//! command to that lamp's socket only; a switch that rolls back sends
//! nothing; a command too long for `NOTIFY` comes all the same, read from
//! the row its notification names; a caller who may not read a lamp is
//! refused its socket, 403; and a hub that gives its lamp away, so it may
//! no longer read it, has the lamp's socket closed with 1008 within a
//! minute, sending nothing. A panel's socket that only listens hears its
//! lamp's commands, and a message sent to it is answered with a
//! `failure`, `invalid_request`, the socket staying open (chunk WS2b). When
//! the connection a server listens on drops, each socket hearing a channel
//! closes with 1013 `messages_missed`, and one opened next hears all that
//! is sent once it is open.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips the
//! live tests.

use std::path::Path;
use std::time::{Duration, Instant};

use jadpo_runtime::Database;
use serde_json::{Value, json};

use super::http::{Dev, jadpo, tempdir};
use crate::support::socket::{self, Frame};

/// The project's files, the application's own as `application` gives it.
pub(crate) fn files(application: &str) -> Vec<(&'static str, String)> {
    let mut files = vec![("app.jadpo", application.to_string())];
    files.extend(FILES.iter().map(|(path, text)| (*path, text.to_string())));
    files
}

/// `application { }` as `jadpo dev` serves it.
const DEV_APPLICATION: &str = "use devices/entities { Hub }

application {}

principal {
    service: {
        subject: Hub.name
    }
}
";

/// `application { }` as a native deployable runs it, on the database its
/// `DATABASE_URL` names.
pub(crate) const NATIVE_APPLICATION: &str = "use devices/entities { Hub }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
    }
}

principal {
    service: {
        subject: Hub.name
    }
}
";

const FILES: &[(&str, &str)] = &[
    (
        "authentication.jadpo",
        "authentication {\n    service_key: {}\n}\n",
    ),
    (
        "policy.jadpo",
        "use devices\nuse devices/entities { Lamp }\n\npolicy {\n    actions: {\n        devices.give_lamp: [Lamp.hub_id]\n    }\n}\n",
    ),
    (
        "domains/devices/types/hub_name.jadpo",
        "type HubName = Text {\n    min_length: 1\n    max_length: 60\n}\n",
    ),
    (
        "domains/devices/entities/hub.jadpo",
        "use devices/types { HubName }

/// A home's hub, which signs in with its key.
entity Hub {
    id: Uuid
    name: HubName {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [id]
        update: [Access.public]
    }
}
",
    ),
    (
        "domains/devices/entities/lamp.jadpo",
        "use devices/entities { Hub }

/// A lamp, held by one hub, which alone may read it.
entity Lamp {
    id: Uuid
    hub_id: Hub.id {
        on_delete: OnDelete.cascade
    }
    on: Bool

    policy: {
        create: [hub_id]
        read: [hub_id]
        update: [hub_id]
    }
}
",
    ),
    (
        "domains/devices/types/lamp_switch.jadpo",
        "/// What switching a lamp takes.\ntype LampSwitch = Input {\n    on: Bool\n    label: Text {\n        max_length: 20000\n    }\n}\n",
    ),
    (
        "domains/devices/types/lamp_command.jadpo",
        "/// What a lamp is told to do.\ntype LampCommand = Output {\n    on: Bool\n    label: Text\n}\n",
    ),
    (
        "domains/devices/types/lamp_report.jadpo",
        "/// What a lamp reports.\ntype LampReport = Input {\n    on: Bool\n}\n",
    ),
    (
        "domains/devices/types/lamp_added.jadpo",
        "use devices/entities { Lamp }\n\n/// A lamp added to a hub.\ntype LampAdded = Output {\n    id: Lamp.id\n}\n",
    ),
    (
        "domains/devices/types/lamp_given.jadpo",
        "use devices/entities { Hub }\n\n/// The hub a lamp is given to.\ntype LampGiven = Input {\n    hub_id: Hub.id\n}\n",
    ),
    (
        "domains/devices/channels/lamp_commands.jadpo",
        "use devices/entities { Lamp }
use devices/types { LampCommand }

/// The commands sent to one lamp.
type LampCommands = Channel {
    key: Lamp.id
    message: LampCommand
}
",
    ),
    (
        "domains/devices/failures/switch_refused.jadpo",
        "/// The switch was refused after its command was sent.\ntype SwitchRefused = Failure {\n    kind: FailureKind.conflict\n    message: \"The switch was refused.\"\n}\n",
    ),
    (
        "domains/devices/actions/switch_lamp.jadpo",
        "use devices/entities { Lamp, LampNotFound }
use devices/types { LampCommand, LampSwitch }
use devices/channels { LampCommands }

/// Turns a lamp on or off, and tells the lamp.
action switch_lamp(lamp_id: Lamp.id, input: LampSwitch) fails LampNotFound -> Unit {
    var lamp: Lamp = attempt Lamp.update(lamp_id) {
        set: {
            on: input.on
        }
    }
    LampCommands.send(lamp.id, LampCommand {
        on: input.on
        label: input.label
    })
}
",
    ),
    (
        "domains/devices/actions/switch_and_refuse.jadpo",
        "use devices/entities { Lamp, LampNotFound }
use devices/failures { SwitchRefused }
use devices/types { LampCommand, LampSwitch }
use devices/channels { LampCommands }

/// Sends a lamp its command, then fails, so neither is kept.
action switch_and_refuse(lamp_id: Lamp.id, input: LampSwitch) fails LampNotFound, SwitchRefused -> Unit {
    var lamp: Lamp = attempt Lamp.update(lamp_id) {
        set: {
            on: input.on
        }
    }
    LampCommands.send(lamp.id, LampCommand {
        on: input.on
        label: input.label
    })
    reject SwitchRefused
}
",
    ),
    (
        "domains/devices/actions/give_lamp.jadpo",
        "use devices/entities { HubNotFound, Lamp, LampNotFound }
use devices/types { LampGiven }

/// Gives a lamp to another hub, which alone may read it from now on.
action give_lamp(lamp_id: Lamp.id, input: LampGiven) fails HubNotFound, LampNotFound -> Unit {
    attempt Lamp.update(lamp_id) {
        set: {
            hub_id: input.hub_id
        }
    }
}
",
    ),
    (
        "domains/devices/actions/record_report.jadpo",
        "use devices/entities { Lamp, LampNotFound }
use devices/types { LampReport }

/// Keeps what a lamp reports.
action record_report(lamp_id: Lamp.id, input: LampReport) fails LampNotFound -> Unit {
    attempt Lamp.update(lamp_id) {
        set: {
            on: input.on
        }
    }
}
",
    ),
    (
        "domains/devices/actions/add_hub.jadpo",
        "use devices/entities { Hub }
use devices/failures { HubNameTaken }
use devices/types { HubName }

/// Adds a hub and gives its key, shown once.
action add_hub(input: AddHub) fails HubNameTaken -> HubAdded {
    var hub: Hub = attempt Hub.create {
        set: {
            name: input.name
        }
        conflict: {
            Hub.name: HubNameTaken
        }
    }
    return HubAdded {
        id: hub.id
        key: Hub.issue_key(hub.id, input.key_expires_at)
    }
}

/// What adding a hub takes.
type AddHub = Input {
    name: HubName
    key_expires_at: Instant
}

/// The hub and its key, which it sends as `Authorization: Bearer`.
type HubAdded = Output {
    id: Hub.id
    key: ServiceKey
}
",
    ),
    (
        "domains/devices/failures/hub_name_taken.jadpo",
        "/// Another hub has the name.\ntype HubNameTaken = Failure {\n    kind: FailureKind.conflict\n    message: \"Another hub has that name.\"\n}\n",
    ),
    (
        "domains/devices/actions/add_lamp.jadpo",
        "use devices/entities { Lamp }
use devices/types { LampAdded }

/// Adds a lamp to the signed-in hub.
action add_lamp(hub: Principal.service) -> LampAdded {
    var lamp: Lamp = Lamp.create {
        set: {
            hub_id: hub.id
            on: false
        }
    }
    return LampAdded {
        id: lamp.id
    }
}
",
    ),
    (
        "domains/devices/routes/hubs.jadpo",
        "use devices/actions { AddHub, HubAdded, add_hub }

/// Hubs and their keys.
routes Hubs {
    prefix: /hubs

    /// Adds a hub; the response holds its key.
    POST / {
        authentication: RouteAuthentication.none
        input: AddHub
        output: HubAdded
        status: SuccessStatus.created
        run: add_hub(input)
    }
}
",
    ),
    (
        "domains/devices/routes/lamps.jadpo",
        "use devices/entities { Lamp }
use devices/types { LampAdded, LampGiven, LampReport, LampSwitch }
use devices/actions { add_lamp, give_lamp, record_report, switch_and_refuse, switch_lamp }
use devices/channels { LampCommands }

/// Lamps, and each one's live connection.
routes Lamps {
    prefix: /lamps

    /// The signed-in hub adds a lamp.
    POST / {
        output: LampAdded
        status: SuccessStatus.created
        run: add_lamp(current_principal.service)
    }

    /// Turns a lamp on or off.
    POST /{lamp: Lamp.id}/switch {
        input: LampSwitch
        status: SuccessStatus.no_content
        run: switch_lamp(lamp, input)
    }

    /// Sends a lamp its command, then fails.
    POST /{lamp: Lamp.id}/switch-and-refuse {
        input: LampSwitch
        status: SuccessStatus.no_content
        run: switch_and_refuse(lamp, input)
    }

    /// Gives a lamp to another hub.
    POST /{lamp: Lamp.id}/give {
        input: LampGiven
        status: SuccessStatus.no_content
        run: give_lamp(lamp, input)
    }

    /// A lamp reports its state, and hears the commands sent to it.
    WEBSOCKET /{lamp: Lamp.id}/live {
        input: LampReport
        output: Unit
        subscribe: LampCommands(lamp)
        run: record_report(lamp, input)
    }

    /// A panel watching a lamp only listens (chunk WS2b).
    WEBSOCKET /{lamp: Lamp.id}/watch {
        subscribe: LampCommands(lamp)
    }
}
",
    ),
];

/// The project at `root`, with `files`, its migration and its API's record
/// written.
fn project_at(root: &Path, files: &[(&str, String)]) {
    super::sockets::write_at(root, files);
    let _ = std::fs::remove_dir_all(root.join("database"));
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(root, args);
        assert_eq!(done.code, 0, "{args:?}: {}{}", done.stdout, done.stderr);
    }
}

/// One HTTP/1.1 exchange with the server at `address`: the status and the
/// body as JSON.
fn exchange(
    address: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (u16, Value) {
    use std::io::{Read, Write};
    let mut stream = std::net::TcpStream::connect(address).expect("it accepts");
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .expect("a timeout");
    let extra: String = headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nhost: localhost\r\ncontent-type: application/json\r\ncontent-length: {}\r\n{extra}connection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("sent");
    let mut answer = String::new();
    stream.read_to_string(&mut answer).expect("an answer");
    let status = answer
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("an HTTP answer: {answer}"));
    let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

/// A hub added on the server at `address`: its id and `Authorization`
/// header.
fn hub(address: &str, name: &str) -> (String, String) {
    let hub = format!(r#"{{"name":"{name}","key_expires_at":"2100-01-01T00:00:00Z"}}"#);
    let (status, added) = exchange(address, "POST", "/hubs", &[], &hub);
    assert_eq!(status, 201, "{added}");
    let key = added["key"].as_str().expect("a key");
    let id = added["id"].as_str().expect("an id").to_string();
    (id, format!("Bearer {key}"))
}

/// A lamp the hub signed in with `bearer` adds on the server at `address`.
fn lamp(address: &str, bearer: &str, idempotency: &str) -> String {
    let headers = [("authorization", bearer), ("idempotency-key", idempotency)];
    let (status, lamp) = exchange(address, "POST", "/lamps", &headers, "");
    assert_eq!(status, 201, "{lamp}");
    lamp["id"].as_str().expect("an id").to_string()
}

/// Lamp `lamp` switched `on`, its command labelled `label`, on the server
/// at `address` through `path`, the route's last segment: the status.
fn switch(address: &str, bearer: &str, lamp: &str, path: &str, on: bool, label: &str) -> u16 {
    let key = format!("{path}-{lamp}-{on}-{}", label.len());
    let headers = [("authorization", bearer), ("idempotency-key", key.as_str())];
    let body = json!({"on": on, "label": label}).to_string();
    let (status, answer) = exchange(
        address,
        "POST",
        &format!("/lamps/{lamp}/{path}"),
        &headers,
        &body,
    );
    assert!(status == 204 || status == 409, "{status}: {answer}");
    status
}

/// The channel message `frame` holds, checked to be one: its data.
#[track_caller]
fn command(frame: Frame) -> Value {
    let Frame::Text(text) = frame else {
        panic!("a channel message, not {frame:?}");
    };
    let message: Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(message["type"], "devices.LampCommands", "{message}");
    let id = message["id"].as_str().expect("an id");
    assert_eq!(id.len(), 36, "{id}");
    assert_eq!(&id[14..15], "7", "a version 7 UUID: {id}");
    message["data"].clone()
}

/// What every host does (chunk WS2's done-when): a lamp's socket, held by
/// the server at `holding`, hears the commands switched on the server at
/// `switching` for that lamp only, and none of a switch that rolled back;
/// a command too long for `NOTIFY` comes too; another hub may not open
/// it; and once its hub gives the lamp away, it is closed with 1008
/// within a minute.
pub(crate) fn lamps_hear_their_commands(holding: &str, switching: &str) {
    let (_, bearer) = hub(holding, "Hallway");
    let (other, other_bearer) = hub(holding, "Garage");
    let first = lamp(holding, &bearer, "lamp-1");
    let second = lamp(holding, &bearer, "lamp-2");
    let auth = [("authorization", bearer.as_str())];
    let mut first_live = socket::open(holding, &format!("/lamps/{first}/live"), &auth)
        .unwrap_or_else(|answer| panic!("{answer:?}"));
    let mut second_live = socket::open(switching, &format!("/lamps/{second}/live"), &auth)
        .unwrap_or_else(|answer| panic!("{answer:?}"));
    // Each socket is open and answering before anything is switched.
    for (live, id) in [(&mut first_live, "r-first"), (&mut second_live, "r-second")] {
        let reply = live.ask(&format!(r#"{{"id": "{id}", "data": {{"on": false}}}}"#));
        assert_eq!(reply, json!({"type": "reply", "id": id}));
    }
    // A panel watching the second lamp only listens: a message holding
    // `data` is a failure, and the socket stays open to answer a ping.
    let mut watch = socket::open(switching, &format!("/lamps/{second}/watch"), &auth)
        .unwrap_or_else(|answer| panic!("{answer:?}"));
    let refused = watch.ask(r#"{"id": "w-1", "data": {"on": true}}"#);
    assert_eq!(refused["type"], "failure", "{refused}");
    assert_eq!(refused["id"], "w-1", "{refused}");
    assert_eq!(refused["error"]["code"], "invalid_request", "{refused}");
    assert_eq!(watch.ask(r#"{"type": "ping"}"#), json!({"type": "pong"}));

    // The first lamp's command reaches its socket.
    assert_eq!(
        switch(switching, &bearer, &first, "switch", true, "first on"),
        204
    );
    assert_eq!(
        command(first_live.next()),
        json!({"on": true, "label": "first on"})
    );
    // A switch that rolls back sends nothing: the first lamp's socket next
    // hears the switch after it.
    assert_eq!(
        switch(
            switching,
            &bearer,
            &first,
            "switch-and-refuse",
            false,
            "refused"
        ),
        409
    );
    assert_eq!(
        switch(switching, &bearer, &first, "switch", false, "first off"),
        204
    );
    assert_eq!(
        command(first_live.next()),
        json!({"on": false, "label": "first off"})
    );
    // The second lamp's socket heard none of the first lamp's: its first
    // message is its own.
    assert_eq!(
        switch(holding, &bearer, &second, "switch", true, "second on"),
        204
    );
    assert_eq!(
        command(second_live.next()),
        json!({"on": true, "label": "second on"})
    );
    // The panel heard it too, and nothing of the first lamp's.
    assert_eq!(
        command(watch.next()),
        json!({"on": true, "label": "second on"})
    );
    // A command past what `NOTIFY` takes comes whole.
    let long = "x".repeat(9_000);
    assert_eq!(
        switch(switching, &bearer, &first, "switch", true, &long),
        204
    );
    assert_eq!(
        command(first_live.next()),
        json!({"on": true, "label": long})
    );

    // Another hub may not read the lamp, so may not hear it.
    let refused = socket::open(
        holding,
        &format!("/lamps/{first}/live"),
        &[("authorization", other_bearer.as_str())],
    )
    .err()
    .expect("refused");
    assert_eq!(refused.status, 403, "{}", refused.body);
    assert_eq!(refused.json()["error"]["code"], "not_permitted");

    // The hub gives the first lamp away: sending nothing, its socket is
    // closed within a minute.
    let given = json!({"hub_id": other}).to_string();
    let (status, answer) = exchange(
        switching,
        "POST",
        &format!("/lamps/{first}/give"),
        &[("authorization", &bearer), ("idempotency-key", "give-1")],
        &given,
    );
    assert_eq!(status, 204, "{answer}");
    let gave = Instant::now();
    assert_eq!(
        first_live.next(),
        Frame::Close(1008, "not_permitted".to_string())
    );
    assert!(
        gave.elapsed() < Duration::from_secs(61),
        "closed after {:?}",
        gave.elapsed()
    );
    // The second lamp's sockets stay open.
    assert_eq!(
        second_live.ask(r#"{"type": "ping"}"#),
        json!({"type": "pong"})
    );
    assert_eq!(watch.ask(r#"{"type": "ping"}"#), json!({"type": "pong"}));
}

#[test]
fn a_lamp_hears_its_own_commands_once_they_commit_interpreted() {
    if !jadpo_test::live() {
        return;
    }
    let dir = tempdir::Dir::new("channels");
    let root = dir.path().join("lamps");
    project_at(&root, &files(DEV_APPLICATION));
    let dev = Dev::start(&root);
    let address = format!("127.0.0.1:{}", dev.port);
    lamps_hear_their_commands(&address, &address);
}

/// Ends every connection listening on the database at `url`, as a failover
/// or a network fault does: how many there were.
pub(crate) fn stop_listening(url: &str) -> usize {
    let store = jadpo_host_native::postgres(url).expect("a store");
    let runtime = jadpo_host_native::Runtime::new().expect("a runtime");
    runtime
        .block_on(store.query_once(
            "SELECT pg_terminate_backend(pid)::text FROM pg_stat_activity \
             WHERE datname = current_database() AND query LIKE 'LISTEN%'",
            &[],
        ))
        .expect("ended")
        .len()
}

#[test]
fn a_socket_closes_when_its_server_stops_hearing_channels_interpreted() {
    if !jadpo_test::live() {
        return;
    }
    let dir = tempdir::Dir::new("channels-dropped");
    let root = dir.path().join("lamps");
    project_at(&root, &files(DEV_APPLICATION));
    let database = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = database.create_database("channels").expect("a database");
    let dev = Dev::start_on(&root, &url);
    let address = format!("127.0.0.1:{}", dev.port);
    let (_, bearer) = hub(&address, "Hallway");
    let lamp = lamp(&address, &bearer, "lamp-1");
    let auth = [("authorization", bearer.as_str())];
    let live = || {
        socket::open(&address, &format!("/lamps/{lamp}/live"), &auth)
            .unwrap_or_else(|answer| panic!("{answer:?}"))
    };
    let switched = |on, label| {
        let status = switch(&address, &bearer, &lamp, "switch", on, label);
        assert_eq!(status, 204, "{label}");
    };
    let mut socket = live();
    switched(true, "before");
    assert_eq!(
        command(socket.next()),
        json!({"on": true, "label": "before"})
    );

    // Its server stops hearing channels, and a command is sent meanwhile.
    assert!(stop_listening(&url) > 0, "nothing was listening");
    switched(false, "while away");
    std::thread::sleep(Duration::from_millis(200));

    // The first was told it missed something, rather than left open.
    assert_eq!(
        socket.next(),
        Frame::Close(1013, "messages_missed".to_string())
    );

    // A socket opened before the server listens again waits until it does,
    // so it hears what is sent as soon as it is open.
    let mut again = live();
    switched(true, "after it");
    assert_eq!(
        command(again.next()),
        json!({"on": true, "label": "after it"})
    );
}
