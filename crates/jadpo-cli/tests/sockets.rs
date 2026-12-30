//! WebSocket routes over real HTTP (area 7, "WebSockets"; area 8, "A
//! WebSocket stays signed in"; chunk WS1). One project, hubs that sign in
//! with service keys and hold a socket open for each of their lamps, is
//! served by `jadpo dev` here, interpreted, and as its compiled native
//! deployable in `deployable.rs`, and a device does the same on each: it
//! signs in with its key, sends a report that runs its action and hears
//! its reply, hears the same reply for a repeated `id` without the action
//! running again, is answered a failure frame for a report that doesn't
//! read and for an `id` reused with other data, and is closed with 1008
//! within a minute of its key being revoked, sending nothing. Its route's
//! `opened:` marks the lamp online and its `closed:` offline, as the hub
//! whose key was revoked too, and the late `closed:` of an older socket,
//! one dropped after the device reconnected, leaves it online.
//!
//! Then the refusals, interpreted: a plain `GET` answers 426, a version
//! other than 13 426 with the one it takes, an upgrade without its key
//! 400; a credential put in the URL or in `Sec-WebSocket-Protocol` signs no
//! one in, and a query string or a body on the upgrade is refused; a
//! frame past 64 KiB closes with 1009 from its head alone, a binary frame
//! with 1003 and one that isn't a message with 1007. A page signed in with
//! its browser session's cookie opens a socket only from the session's
//! origin, and needs no CSRF token to.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips the
//! live tests.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::http::{Dev, jadpo, tempdir, write};
use crate::support::socket::{self, ACCEPT, Frame};

/// The project's files, the application's own as `application` gives it.
pub(crate) fn files(application: &str) -> Vec<(&'static str, String)> {
    let mut files = vec![("app.jadpo", application.to_string())];
    files.extend(FILES.iter().map(|(path, text)| (*path, text.to_string())));
    files
}

/// `application { }` as `jadpo dev` serves it, on the database it is given.
pub(crate) const DEV_APPLICATION: &str = "use devices/entities { Hub }
use devices/types { HubStatus }

application {}

principal {
    service: {
        subject: Hub.name
        active: Hub.status == HubStatus.active
    }
}
";

/// `application { }` as a native deployable runs it, on the database its
/// `DATABASE_URL` names.
pub(crate) const NATIVE_APPLICATION: &str = "use devices/entities { Hub }
use devices/types { HubStatus }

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
        active: Hub.status == HubStatus.active
    }
}
";

/// The setting the deployable's database is read from.
pub(crate) const NATIVE_CONFIG: &str = "config {\n    database_url: PostgresUrl\n}\n";

const FILES: &[(&str, &str)] = &[
    (
        "authentication.jadpo",
        "authentication {\n    service_key: {}\n}\n",
    ),
    (
        "domains/devices/types/hub_name.jadpo",
        "type HubName = Text {\n    min_length: 1\n    max_length: 60\n}\n",
    ),
    (
        "domains/devices/types/hub_status.jadpo",
        "type HubStatus = Enum {\n    active\n    retired\n}\n",
    ),
    (
        "domains/devices/entities/hub.jadpo",
        "use devices/types { HubName, HubStatus }

/// A home's hub, which signs in with its key.
entity Hub {
    id: Uuid
    name: HubName {
        unique: true
    }
    status: HubStatus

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

/// A lamp, the state it last reported, and how many reports it kept;
/// whether it is connected, through which socket, how many of its
/// sockets have closed and with what code the last did.
entity Lamp {
    id: Uuid
    hub_id: Hub.id {
        on_delete: OnDelete.cascade
    }
    on: Bool
    reports: Int
    online: Bool
    socket_id: SocketId?
    closes: Int
    last_close: Int

    policy: {
        create: [hub_id]
        read: [Access.public]
        update: [hub_id]
    }
}
",
    ),
    (
        "domains/devices/types/lamp_report.jadpo",
        "/// What a lamp reports.\ntype LampReport = Input {\n    on: Bool\n}\n",
    ),
    (
        "domains/devices/types/lamp_state.jadpo",
        "/// A lamp's state as kept.\ntype LampState = Output {\n    on: Bool\n    reports: Int\n}\n",
    ),
    (
        "domains/devices/types/lamp_presence.jadpo",
        "/// Whether a lamp is connected, and how its sockets closed.\ntype LampPresence = Output {\n    online: Bool\n    closes: Int\n    last_close: Int\n}\n",
    ),
    (
        "domains/devices/queries/presence_of.jadpo",
        "use devices/entities { Lamp, LampNotFound }
use devices/types { LampPresence }

/// Whether a lamp is connected, and how its sockets closed.
query presence_of(lamp_id: Lamp.id) fails LampNotFound -> LampPresence {
    from: Lamp
    where: Lamp.id == lamp_id
    missing: LampNotFound
}
",
    ),
    (
        "domains/devices/actions/mark_online.jadpo",
        "use devices/entities { Lamp, LampNotFound }

/// Marks a lamp connected, through the socket it just opened.
action mark_online(lamp_id: Lamp.id, socket_id: SocketId) fails LampNotFound -> Unit {
    attempt Lamp.update(lamp_id) {
        set: {
            online: true
            socket_id: socket_id
        }
    }
}
",
    ),
    (
        "domains/devices/actions/mark_offline.jadpo",
        "use devices/entities { Lamp, LampNotFound }

/// Counts a closed socket, and marks the lamp gone unless it has opened
/// a newer one since.
action mark_offline(lamp_id: Lamp.id, socket_id: SocketId, close: SocketClose) fails LampNotFound -> Unit {
    var lamp: Lamp = attempt Lamp.update(lamp_id) {
        set: {
            closes: Lamp.closes + 1
            last_close: close.code
        }
    }
    if (lamp.socket_id == socket_id) {
        attempt Lamp.update(lamp.id) {
            set: {
                online: false
            }
        }
    }
}
",
    ),
    (
        "domains/devices/types/lamp_added.jadpo",
        "use devices/entities { Lamp }\n\n/// A lamp added to a hub.\ntype LampAdded = Output {\n    id: Lamp.id\n}\n",
    ),
    (
        "domains/devices/actions/add_hub.jadpo",
        "use devices/entities { Hub }
use devices/failures { HubNameTaken }
use devices/types { HubName, HubStatus }

/// Adds a hub and gives its key, shown once.
action add_hub(input: AddHub) fails HubNameTaken -> HubAdded {
    var hub: Hub = attempt Hub.create {
        set: {
            name: input.name
            status: HubStatus.active
        }
        conflict: {
            Hub.name: HubNameTaken
        }
    }
    return HubAdded {
        key: Hub.issue_key(hub.id, input.key_expires_at)
    }
}

/// What adding a hub takes.
type AddHub = Input {
    name: HubName
    key_expires_at: Instant
}

/// The hub's key, which it sends as `Authorization: Bearer`.
type HubAdded = Output {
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
            reports: 0
            online: false
            socket_id: none
            closes: 0
            last_close: 0
        }
    }
    return LampAdded {
        id: lamp.id
    }
}
",
    ),
    (
        "domains/devices/actions/record_report.jadpo",
        "use devices/entities { Lamp, LampNotFound }
use devices/types { LampReport, LampState }

/// Keeps what a lamp reports, and counts it.
action record_report(lamp_id: Lamp.id, input: LampReport) fails LampNotFound -> LampState {
    var lamp: Lamp = attempt Lamp.update(lamp_id) {
        set: {
            on: input.on
            reports: Lamp.reports + 1
        }
    }
    return LampState {
        on: lamp.on
        reports: lamp.reports
    }
}
",
    ),
    (
        "domains/devices/actions/revoke_keys.jadpo",
        "use devices/entities { Hub }

/// Revokes every key the hub holds, this one's too.
action revoke_keys(hub: Principal.service) -> Unit {
    for key in Hub.keys(hub.id) {
        Hub.revoke_key(key.id)
    }
}
",
    ),
    (
        "domains/devices/routes/hubs.jadpo",
        "use devices/actions { AddHub, HubAdded, add_hub, revoke_keys }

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

    /// The signed-in hub revokes its keys.
    POST /revoke-keys {
        status: SuccessStatus.no_content
        run: revoke_keys(current_principal.service)
    }
}
",
    ),
    (
        "domains/devices/routes/lamps.jadpo",
        "use devices/entities { Lamp }
use devices/types { LampAdded, LampPresence, LampReport, LampState }
use devices/actions { add_lamp, mark_offline, mark_online, record_report }
use devices/queries { presence_of }

/// Lamps, and each one's live connection.
routes Lamps {
    prefix: /lamps

    /// The signed-in hub adds a lamp.
    POST / {
        output: LampAdded
        status: SuccessStatus.created
        run: add_lamp(current_principal.service)
    }

    /// Whether a lamp is connected, which anyone may ask.
    GET /{lamp: Lamp.id}/presence {
        authentication: RouteAuthentication.none
        output: LampPresence
        run: presence_of(lamp)
    }

    /// A lamp reports its state as it changes, and hears each report's
    /// reply; it is online while its socket is open.
    WEBSOCKET /{lamp: Lamp.id}/live {
        input: LampReport
        output: LampState
        run: record_report(lamp, input)
        opened: mark_online(lamp, socket_id)
        closed: mark_offline(lamp, socket_id, close)
    }
}
",
    ),
];

/// Writes `files` at `root`, leaving alone what already says the same, so
/// a compiled build kept between runs is built again only for a change.
pub(crate) fn write_at(root: &Path, files: &[(&str, String)]) {
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        let bytes = match path.extension().is_some_and(|kind| kind == "png") {
            true => jadpo_db::picture_bytes(text),
            false => text.clone().into_bytes(),
        };
        if std::fs::read(&path).ok().as_ref() != Some(&bytes) {
            std::fs::write(&path, bytes).expect("written");
        }
    }
}

/// The project at `root`, with `files`, its migration and its API's record
/// written.
fn project_at(root: &Path, files: &[(&str, String)]) {
    write_at(root, files);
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

/// A hub added on the server at `address`, and a lamp of its: the hub's
/// `Authorization` header and the lamp's id.
pub(crate) fn hub_and_lamp(address: &str, name: &str) -> (String, String) {
    let hub = format!(r#"{{"name":"{name}","key_expires_at":"2100-01-01T00:00:00Z"}}"#);
    let (status, added) = exchange(address, "POST", "/hubs", &[], &hub);
    assert_eq!(status, 201, "{added}");
    let key = added["key"].as_str().expect("a key");
    assert!(key.starts_with("jadpo_key_"), "{key}");
    let bearer = format!("Bearer {key}");
    let headers = [
        ("authorization", bearer.as_str()),
        ("idempotency-key", "lamp-1"),
    ];
    let (status, lamp) = exchange(address, "POST", "/lamps", &headers, "");
    assert_eq!(status, 201, "{lamp}");
    let lamp = lamp["id"].as_str().expect("an id").to_string();
    (bearer, lamp)
}

/// Whether lamp `lamp` is connected, once `closes` of its sockets have
/// closed: what the server at `address` says, asked until it says so.
fn presence(address: &str, lamp: &str, closes: u64) -> Value {
    let path = format!("/lamps/{lamp}/presence");
    let began = Instant::now();
    loop {
        let (status, presence) = exchange(address, "GET", &path, &[], "");
        assert_eq!(status, 200, "{presence}");
        if presence["closes"] == closes || began.elapsed() > Duration::from_secs(10) {
            assert_eq!(presence["closes"], closes, "{presence}");
            return presence;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What every host does (area 7, "WebSockets"; chunk WS1's done-when): a
/// device signs in with its service key, sends a report that runs its
/// action and hears its reply, hears the same reply for a repeated `id`,
/// and is closed with 1008 within a minute of its key being revoked. Its
/// socket's `opened:` marks the lamp online, and its `closed:` offline,
/// but for the late `closed:` of the socket it had before it reconnected.
pub(crate) fn a_device_reports_repeats_and_is_closed_once_revoked(address: &str) {
    let (bearer, lamp) = hub_and_lamp(address, "Hallway");
    let path = format!("/lamps/{lamp}/live");
    assert_eq!(presence(address, &lamp, 0)["online"], false);
    let mut old = match socket::open(address, &path, &[("authorization", &bearer)]) {
        Ok(old) => old,
        Err(answer) => panic!("{answer:?}"),
    };
    // A report runs its action, and its reply comes back, once `opened:`
    // has marked the lamp online.
    let reply = old.ask(r#"{"id": "r-1", "data": {"on": true}}"#);
    assert_eq!(
        reply,
        json!({"type": "reply", "id": "r-1", "data": {"on": true, "reports": 1}})
    );
    assert_eq!(presence(address, &lamp, 0)["online"], true);
    // The same `id` again is answered with the reply kept: nothing ran.
    let again = old.ask(r#"{"id": "r-1", "data": {"on": true}}"#);
    assert_eq!(again, reply);
    // On another socket too, as a device that reconnected resends it.
    let mut live = socket::open(address, &path, &[("authorization", &bearer)])
        .unwrap_or_else(|answer| panic!("{answer:?}"));
    assert_eq!(live.ask(r#"{"id": "r-1", "data": {"on": true}}"#), reply);
    // The old socket drops after the new one opened: its `closed:` runs,
    // and leaves the lamp online.
    drop(old);
    let late = presence(address, &lamp, 1);
    assert_eq!(
        late,
        json!({"online": true, "closes": 1, "last_close": 1006})
    );
    // A new one runs.
    let second = live.ask(r#"{"id": "r-2", "data": {"on": false}}"#);
    assert_eq!(
        second,
        json!({"type": "reply", "id": "r-2", "data": {"on": false, "reports": 2}})
    );
    // The same `id` with other data, and data that doesn't read, are
    // failures, and the socket stays open.
    let reused = live.ask(r#"{"id": "r-2", "data": {"on": true}}"#);
    assert_eq!(reused["type"], "failure", "{reused}");
    assert_eq!(reused["id"], "r-2");
    assert_eq!(
        reused["error"]["code"], "idempotency_key_reused",
        "{reused}"
    );
    let unread = live.ask(r#"{"id": "r-3", "data": {"on": "yes"}}"#);
    assert_eq!(unread["type"], "failure", "{unread}");
    assert_eq!(unread["error"]["code"], "invalid_input", "{unread}");
    assert!(unread["error"]["request_id"].is_string(), "{unread}");
    // Without an `id`, as the API doesn't require one.
    let unnamed = live.ask(r#"{"data": {"on": true}}"#);
    assert_eq!(
        unnamed,
        json!({"type": "reply", "data": {"on": true, "reports": 3}})
    );
    // Pings, the protocol's and the page's.
    assert_eq!(live.ask(r#"{"type": "ping"}"#), json!({"type": "pong"}));
    live.ping(b"still here");
    assert_eq!(live.next(), Frame::Pong(b"still here".to_vec()));
    // The hub's key is revoked, on another connection.
    let (status, _) = exchange(
        address,
        "POST",
        "/hubs/revoke-keys",
        &[("authorization", &bearer), ("idempotency-key", "revoke-1")],
        "",
    );
    assert_eq!(status, 204);
    // Sending nothing, the socket is closed by the minute's check of who it
    // is signed in as: silence alone closes it later, and with 1000. No
    // time is asserted, since the lookup takes as long as a busy database
    // does, and the host's own tests cover when it checks.
    assert_eq!(live.next(), Frame::Close(1008, "not_signed_in".to_string()));
    // Its `closed:` ran as the hub, whose key no longer signs in.
    assert_eq!(
        presence(address, &lamp, 2),
        json!({"online": false, "closes": 2, "last_close": 1008})
    );
    // The key opens no other.
    let refused = socket::open(address, &path, &[("authorization", &bearer)])
        .err()
        .expect("refused");
    assert_eq!(refused.status, 401);
    assert_eq!(refused.json()["error"]["code"], "invalid_credentials");
}

fn served() -> (tempdir::Dir, Dev) {
    let dir = tempdir::Dir::new("sockets");
    let root = dir.path().join("lamps");
    project_at(&root, &files(DEV_APPLICATION));
    let dev = Dev::start(&root);
    (dir, dev)
}

#[test]
fn a_device_signs_in_reports_repeats_and_is_closed_once_revoked_interpreted() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, dev) = served();
    let address = format!("127.0.0.1:{}", dev.port);
    a_device_reports_repeats_and_is_closed_once_revoked(&address);
    // `jadpo dev` shows each message as a request of its own.
    let log = dev.log();
    assert!(
        log.lines()
            .any(|line| line.contains("\"WEBSOCKET\"") && line.contains("/live")),
        "{log}"
    );
}

#[test]
fn an_upgrade_is_refused_as_a_request_is_and_never_signs_in_from_the_url() {
    if !jadpo_test::live() {
        return;
    }
    let (_dir, dev) = served();
    let address = format!("127.0.0.1:{}", dev.port);
    let (bearer, lamp) = hub_and_lamp(&address, "Porch");
    let key = bearer.trim_start_matches("Bearer ");
    let path = format!("/lamps/{lamp}/live");
    let refused = |path: &str, headers: &[(&str, &str)]| {
        socket::open(&address, path, headers)
            .err()
            .unwrap_or_else(|| panic!("{path} {headers:?} opened"))
    };

    // A plain `GET` is told to upgrade, before anyone signs in.
    let plain = dev.send("GET", &path, &[], "");
    assert_eq!(plain.status, 426, "{}", plain.body());
    assert_eq!(plain.json()["error"]["code"], "upgrade_required");
    assert_eq!(plain.header("upgrade"), Some("websocket"));
    // Another version is told the one it takes; no key is unreadable.
    let version = refused(&path, &[("sec-websocket-version", "8")]);
    assert_eq!(version.status, 426);
    assert_eq!(version.header("sec-websocket-version"), Some("13"));
    let keyless = refused(
        &path,
        &[
            ("sec-websocket-key", "c2hvcnQ="),
            ("authorization", &bearer),
        ],
    );
    assert_eq!(keyless.status, 400);
    assert_eq!(keyless.json()["error"]["code"], "invalid_request");

    // No credential, and one in the URL or the subprotocol, sign no one
    // in.
    let anonymous = refused(&path, &[]);
    assert_eq!(anonymous.status, 401);
    assert_eq!(anonymous.json()["error"]["code"], "authentication_required");
    let in_url = refused(&format!("{path}?access_token={key}"), &[]);
    assert_eq!(in_url.status, 401);
    assert_eq!(in_url.json()["error"]["code"], "authentication_required");
    let in_protocol = refused(&path, &[("sec-websocket-protocol", key)]);
    assert_eq!(in_protocol.status, 401);
    assert_eq!(in_protocol.header("sec-websocket-protocol"), None);
    // Signed in, a query string is refused as an unknown field.
    let queried = refused(&format!("{path}?lamp=1"), &[("authorization", &bearer)]);
    assert_eq!(queried.status, 422);
    assert_eq!(
        queried.json()["error"]["details"]["problems"],
        json!([{ "field": "lamp", "rule": "unknown_field" }])
    );
    // A lamp that isn't one.
    let bad = refused("/lamps/not-a-lamp/live", &[("authorization", &bearer)]);
    assert_eq!(bad.status, 422);

    // Open, with the accept RFC 6455 says and no subprotocol chosen.
    let open = |headers: &[(&str, &str)]| {
        socket::open(&address, &path, headers).unwrap_or_else(|answer| panic!("{answer:?}"))
    };
    let mut live = open(&[
        ("authorization", &bearer),
        ("sec-websocket-protocol", "jadpo"),
    ]);
    assert_eq!(live.header("sec-websocket-accept"), Some(ACCEPT));
    assert_eq!(live.header("sec-websocket-protocol"), None);
    assert_eq!(
        live.ask(r#"{"id": "a", "data": {"on": true}}"#)["type"],
        "reply"
    );

    // A frame past 64 KiB is closed from its head, its payload unsent.
    let mut head = vec![0x81, 0x80 | 127];
    head.extend_from_slice(&(64u64 * 1024 + 1).to_be_bytes());
    head.extend_from_slice(&[0, 0, 0, 0]);
    live.raw(&head);
    assert_eq!(
        live.next(),
        Frame::Close(1009, "message_too_large".to_string())
    );
    // A binary frame, and one that isn't a message.
    let mut binary = open(&[("authorization", &bearer)]);
    binary.raw(&socket::masked(0x82, b"\x01\x02"));
    assert_eq!(
        binary.next(),
        Frame::Close(1003, "binary_unsupported".to_string())
    );
    for frame in [
        r#"{"id": "a"}"#,
        r#"{"id": "a", "data": {"on": true}, "token": "x"}"#,
        "not json",
    ] {
        let mut invalid = open(&[("authorization", &bearer)]);
        invalid.text(frame);
        assert_eq!(
            invalid.next(),
            Frame::Close(1007, "invalid_message".to_string()),
            "{frame}"
        );
    }
}

/// A page's socket, signed in with its browser session's cookie (area 8,
/// "A WebSocket stays signed in"): the notes project of `http.rs`, with a
/// socket a page writes notes through.
#[test]
fn a_cookie_opens_a_socket_only_from_the_sessions_origin() {
    if !jadpo_test::live() {
        return;
    }
    let dir = tempdir::Dir::new("socket-cookie");
    let root = dir.path().join("notes");
    for (path, text) in super::http::SIGN_IN {
        write(&root, path, text);
    }
    write(
        &root,
        "domains/notes/routes/live.jadpo",
        "use notes/actions { WriteNote, write_note }
use notes/types { NoteView }

/// Notes written from an open page.
routes Live {
    prefix: /live

    /// Writes each note the page sends.
    WEBSOCKET /notes {
        input: WriteNote
        output: NoteView
        run: write_note(input, current_principal.user)
    }
}
",
    );
    for args in [&["migrate", "new", "initial"][..], &["records", "update"]] {
        let done = jadpo(&root, args);
        assert_eq!(done.code, 0, "{}{}", done.stdout, done.stderr);
    }
    let dev = Dev::start(&root);
    let address = format!("127.0.0.1:{}", dev.port);
    let signed = dev.send(
        "POST",
        "/account/sign-up",
        &[("content-type", "application/json")],
        r#"{"handle":"ann"}"#,
    );
    assert_eq!(signed.status, 204, "{}", signed.body());
    let cookies: Vec<String> = signed
        .headers("set-cookie")
        .into_iter()
        .filter_map(|value| value.split(';').next().map(str::to_string))
        .collect();
    let cookie = cookies.join("; ");
    for origin in ["", "https://elsewhere.test"] {
        let refused = socket::open(
            &address,
            "/live/notes",
            &[("cookie", &cookie), ("origin", origin)],
        )
        .err()
        .expect("refused");
        assert_eq!(refused.status, 403, "{origin}: {refused:?}");
        assert_eq!(refused.json()["error"]["code"], "csrf_rejected");
    }
    let mut page = socket::open(
        &address,
        "/live/notes",
        &[("cookie", &cookie), ("origin", "http://localhost")],
    )
    .unwrap_or_else(|answer| panic!("{answer:?}"));
    assert_eq!(
        page.ask(r#"{"id": "n-1", "data": {"text": "Buy milk"}}"#),
        json!({"type": "reply", "id": "n-1", "data": {"text": "Buy milk"}})
    );
}
