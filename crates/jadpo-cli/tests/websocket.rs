//! A device's socket received as events and events published to it,
//! against live PostgreSQL and the in-process WebSocket server on a port
//! of this machine (area 11, "The WebSocket driver"; chunk WS4): the
//! server holding the socket, by its advisory lock in the events store,
//! keeps each text frame once as its event, drops a repeat by its id and
//! parks a frame that can't be read, a binary one too; the event, which
//! the app publishes back to the hub, is written to the socket as one
//! frame; the socket is opened again after the hub drops it; and an event
//! not sent within `expires_after:` fails as `expired`, never sent. The
//! database is the one `JADPO_TEST_DATABASE_URL` names or one started from
//! the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them.

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use jadpo_cli::Output;
use jadpo_drivers::Transport;
use jadpo_drivers::websocket::testing::{Server, State};
use jadpo_drivers::websocket::{Security, Settings, SocketStates, WebSocket};
use jadpo_host_native::{NativeTransport, Runtime};
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::capability::{Capability, Faked};
use jadpo_runtime::receiving::{Taken, take};
use jadpo_runtime::sockets::{Socket, hold};
use jadpo_runtime::{Executor, SqlValue};
use jadpo_test::host::{Harness, Timer};

use crate::support::cli::Jadpo;

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"use devices/events { ButtonPressed }

application {
    connections: {
        hall_hub: {
            driver: Driver.websocket
            address: "HUB_ADDRESS"
        }
    }
    receiving: {
        hall_hub: {
            type_at: "type"
            id_at: "id"
            events: [ButtonPressed]
        }
    }
    publishing: {
        hall_hub: {
            events: [ButtonPressed]
            expires_after: 30s
        }
    }
}
"#,
    ),
    (
        "domains/devices/events/button_pressed.jadpo",
        r#"/// A button on the hub was pressed.
public type ButtonPressed = Event {
    wire_name: "button.pressed"
    room: Text {
        max_length: 20
    }
}
"#,
    ),
    (
        "domains/devices/entities/press.jadpo",
        r#"entity Press {
    id: Uuid
    room: Text {
        max_length: 20
    }

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
"#,
    ),
];

/// When the test starts: 2026-10-20T09:00:00Z.
const T0: i64 = 1_792_486_800_000;

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(path, text).expect("write");
}

fn jadpo(cwd: &Path, args: &[&str]) -> Output {
    Jadpo::default()
        .dated_at(T0 / 1000)
        .var("NO_COLOR", "1")
        .var("USER", "sam")
        .test_database()
        .run(cwd, args)
}

struct Loaded {
    _root: PathBuf,
    program: Program,
    _databases: jadpo_test::database::TestDatabases,
    url: String,
}

/// The project, checked, with its migration, its hub at `address`, written
/// out, since the server's port is chosen as it starts, and a test
/// database of its own; `None` when live tests are skipped.
fn load(name: &str, address: &str) -> Option<Loaded> {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("websocket-ws4-{name}"));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in FILES {
        write(&root, path, &text.replace("HUB_ADDRESS", address));
    }
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"],
        &["check"],
    ] {
        let out = jadpo(&root, args);
        assert_eq!(out.code, 0, "{args:?}: {}{}", out.stdout, out.stderr);
    }
    if !jadpo_test::live() {
        return None;
    }
    let loaded = jadpo_db::load(&root);
    let steps = jadpo_check::data::migrations::store_steps(
        jadpo_check::data::migrations::migrations(&loaded.db, loaded.project),
    );
    let prepared = Prepared::load(&loaded.db, loaded.project).unwrap_or_else(|problems| {
        panic!(
            "the project checks: {:?}",
            problems.iter().map(|p| &p.message).collect::<Vec<_>>()
        )
    });
    let variables = |_: &str| -> Option<String> { None };
    let values = prepared
        .config(
            &variables,
            jadpo_runtime::config::Mode::Environment,
            &|_: &mut [u8]| false,
        )
        .unwrap_or_else(|problems| panic!("the settings read: {problems:?}"));
    let program = Program::new(prepared).with_config(&values);
    let databases = jadpo_test::database::TestDatabases::new(steps, false);
    let copy = databases.acquire().expect("a test database");
    let (_, url) = copy.stores.get("main").expect("main").clone();
    Some(Loaded {
        _root: root,
        program,
        _databases: databases,
        url,
    })
}

fn pressed(id: &str, room: &str) -> String {
    format!(r#"{{"type":"button.pressed","id":"{id}","room":"{room}"}}"#)
}

/// Runs `script` while `holding` holds the socket, until the script ends.
async fn while_holding(holding: impl Future<Output = ()>, script: impl Future<Output = ()>) {
    let mut holding = std::pin::pin!(holding);
    let mut script = std::pin::pin!(script);
    std::future::poll_fn(|cx| {
        if script.as_mut().poll(cx).is_ready() {
            return Poll::Ready(());
        }
        if holding.as_mut().poll(cx).is_ready() {
            panic!("the socket stopped being held");
        }
        Poll::Pending
    })
    .await;
}

/// Waits until the hub says `done`, for at most fifteen seconds.
async fn until(server: &Server, done: impl Fn(&State) -> bool) {
    for _ in 0..750 {
        if server.with(|state| done(state)) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!(
        "the hub never got there: {}",
        server.with(|state| format!("{state:?}"))
    );
}

/// The deliveries' states, by their event's id, oldest first.
async fn deliveries<D: jadpo_runtime::Database>(host: &Faked<Harness<D>>) -> Vec<Vec<SqlValue>> {
    host.host()
        .rows("SELECT \"d\".\"status\", \"d\".\"last_failure\"->>'code' FROM \"jadpo_deliveries\" AS \"d\" JOIN \"jadpo_outbox\" AS \"o\" ON \"o\".\"id\" = \"d\".\"outbox_id\" ORDER BY \"o\".\"emitted_at\", \"d\".\"id\"")
        .await
}

/// The hub's messages are kept once as events and parked when they can't
/// be read; each event is written back to the hub as one frame; the
/// socket is opened again after the hub drops it; and an event left past
/// `expires_after:` fails as `expired`.
#[test]
fn a_devices_socket_is_received_once_published_to_and_held_again() {
    let server = Server::start();
    let Some(loaded) = load("held", &server.address()) else {
        return;
    };
    let settings = Settings::new(&server.address(), false, Security::Roots, None, None)
        .expect("the settings read");
    let socket = Rc::new(WebSocket::new(
        "hall_hub",
        settings,
        Rc::new(NativeTransport) as Rc<dyn Transport>,
        Arc::new(SocketStates::default()),
    ));
    let harness = Harness::postgres(&loaded.url).at(T0).random_from(0);
    harness.set_timer(jadpo_std::websocket::SEND_EVERY_MS, Timer::Real);
    harness.set_timer(jadpo_std::websocket::LOCK_CHECK_MS, Timer::Real);
    let host = Faked::new(harness)
        .with_socket("hall_hub", Rc::clone(&socket) as Rc<dyn Socket>)
        .with("hall_hub", Rc::clone(&socket) as Rc<dyn Capability>);
    let program = &loaded.program;
    let runtime = Runtime::new().expect("runtime");
    runtime.block_on(async {
        while_holding(hold(program, &host), async {
            until(&server, |state| state.connections == 1).await;
            server.send_text(&pressed("b-1", "hall"));
            server.send_text(&pressed("b-1", "hall"));
            server.send_text("not json");
            server.send_binary(&[0xde, 0xad]);
            until(&server, |state| state.received.len() == 1).await;
            // Kept once, by its id; what can't be read is parked.
            for _ in 0..250 {
                let parked = host
                    .host()
                    .rows("SELECT 1 FROM \"jadpo_parked_messages\"")
                    .await;
                if parked.len() == 2 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            // The hub drops the socket, and it is opened again.
            server.drop_socket();
            until(&server, |state| state.connections == 2).await;
            server.send_text(&pressed("b-2", "porch"));
            until(&server, |state| state.received.len() == 2).await;
            // The hub hears a frame before its delivery is marked sent.
            for _ in 0..250 {
                let sent = deliveries(&host).await;
                if sent.len() == 2
                    && sent
                        .iter()
                        .all(|row| row[0] == SqlValue::Text("succeeded".into()))
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        socket.release();
        let ids = host
            .host()
            .rows("SELECT \"source\", \"event_id\" FROM \"jadpo_received_events\" ORDER BY 2")
            .await;
        assert_eq!(
            ids,
            vec![
                vec![
                    SqlValue::Text("queue hall_hub".into()),
                    SqlValue::Text("b-1".into())
                ],
                vec![
                    SqlValue::Text("queue hall_hub".into()),
                    SqlValue::Text("b-2".into())
                ],
            ]
        );
        let parked = host
            .host()
            .rows("SELECT \"reason\", \"queue\" FROM \"jadpo_parked_messages\" ORDER BY \"body\"")
            .await;
        assert_eq!(
            parked,
            vec![
                vec![
                    SqlValue::Text("unreadable".into()),
                    SqlValue::Text("hall_hub".into())
                ];
                2
            ]
        );
        let frames = server.with(|state| state.received.clone());
        for (frame, room) in frames.iter().zip(["hall", "porch"]) {
            assert!(
                frame.contains(r#""type":"button.pressed""#)
                    && frame.contains(&format!(r#""data":{{"room":"{room}"}}"#)),
                "{frame}"
            );
        }
        assert_eq!(
            deliveries(&host).await,
            vec![
                vec![
                    SqlValue::Text("succeeded".into()),
                    SqlValue::Null(jadpo_runtime::SqlType::Text)
                ];
                2
            ]
        );

        // An event kept while no server held the socket, and still not sent
        // 30 seconds on, fails as `expired` once the socket is held again.
        host.host().set_now(T0 + 1_000);
        let queue = Executor::plan(program)
            .receiving()
            .and_then(|receiving| receiving.queues.first().cloned())
            .expect("the hub's queue");
        let mut ctx = host.host().ctx_on(program, &host);
        let taken = take(program, &queue, &mut ctx, &pressed("b-3", "attic")).await;
        drop(ctx);
        assert!(matches!(taken, Taken::Kept(_)), "{taken:?}");
        host.host().set_now(T0 + 40_000);
        while_holding(hold(program, &host), async {
            until(&server, |state| state.connections == 3).await;
            for _ in 0..250 {
                if deliveries(&host).await.len() == 3
                    && deliveries(&host).await[2][0] == SqlValue::Text("failed".into())
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        socket.release();
        assert_eq!(
            deliveries(&host).await[2],
            vec![
                SqlValue::Text("failed".into()),
                SqlValue::Text("expired".into())
            ]
        );
        assert_eq!(server.with(|state| state.received.len()), 2);
    });
}
