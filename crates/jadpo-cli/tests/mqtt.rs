//! An MQTT broker's messages received as events and events published to
//! it, against live PostgreSQL and the in-process broker on a port of this
//! machine, on MQTT 5 and on 3.1.1 (area 11, "The MQTT driver"; chunk
//! WS5): the server holding the session, by its advisory lock in the
//! events store, keeps a sensor's JSON as a package's event with the
//! device's name from the topic, a `Temperature` and a `Percentage`; reads
//! a bare `ON` into an enum through `payload_field:`; gets a topic's
//! retained message on its first subscription and not after a reconnect
//! that finds its session; drops a QoS 1 message the broker sends again
//! after the server kept it but never acknowledged it; parks a payload
//! that can't be read; publishes a command to a topic built from the
//! event's fields; fails one not sent within `expires_after:`; falls back
//! to 3.1.1 for a broker that speaks only that; and connects again after
//! the broker drops the connection. The database is the one
//! `JADPO_TEST_DATABASE_URL` names or one started from the machine's
//! PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips them.

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use jadpo_cli::Output;
use jadpo_drivers::Transport;
use jadpo_drivers::mqtt::testing::{Server, State};
use jadpo_drivers::mqtt::{BrokerStates, Mqtt, Security, Settings};
use jadpo_host_native::{NativeTransport, Runtime};
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::brokers::{Broker, hold};
use jadpo_runtime::capability::{Capability, Faked};
use jadpo_runtime::receiving::{Taken, take};
use jadpo_runtime::{Executor, SqlValue};
use jadpo_test::host::{Harness, Timer};

use crate::support::cli::Jadpo;

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"use devices/events { PlugCommanded }

application {
    connections: {
        house: {
            driver: Driver.mqtt
            address: "BROKER_ADDRESS"
            client_id: "house-server"
        }
    }
    receiving: {
        house: {
            topics: {
                "zigbee2mqtt/{device}": {
                    events: [AcmeSensors.ClimateReported]
                }
                "tele/{device}/STATE": {
                    events: [AcmeSensors.PlugChanged]
                    payload_field: "state"
                }
                "house/{device}/command": {
                    events: [PlugCommanded]
                    payload_field: "state"
                }
            }
        }
    }
    publishing: {
        house: {
            topics: {
                "cmnd/{device}/POWER": {
                    events: [PlugCommanded]
                    payload_field: "state"
                }
            }
            expires_after: 30s
        }
    }
}
"#,
    ),
    (
        "domains/devices/events/plug_commanded.jadpo",
        r#"/// A plug was told to switch.
public type PlugCommanded = Event {
    device: Text {
        max_length: 64
    }
    state: Text {
        max_length: 8
    }
}
"#,
    ),
    (
        "domains/devices/entities/plug.jadpo",
        r#"entity Plug {
    id: Uuid
    device: Text {
        max_length: 64
    }

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
"#,
    ),
    (
        "shared/providers/acme_sensors/v1/package.jadpo",
        "/// Acme's sensors and plugs, through their bridge.\npackage AcmeSensors.v1 {\n    licence: Licence.proprietary\n    jadpo: \"1.0\"\n}\n",
    ),
    (
        "shared/providers/acme_sensors/v1/provider.jadpo",
        "/// Acme's bridge.\nprovider {\n    protocol: Protocol.json_http\n    hosts: {\n        live: \"https://api.acme-sensors.example\"\n        sandbox: \"https://sandbox.acme-sensors.example\"\n    }\n    credential: CredentialScheme.bearer\n}\n",
    ),
    (
        "shared/providers/acme_sensors/v1/events/climate_reported.jadpo",
        r#"/// What a room sensor reports through its bridge.
public type ClimateReported = Event {
    device: Text {
        max_length: 64
    }
    temperature: Temperature {
        wire: Wire.number
        unit: TemperatureUnit.celsius
    }
    battery: Percentage {
        wire: Wire.percent
    }
}
"#,
    ),
    (
        "shared/providers/acme_sensors/v1/types/plug_state.jadpo",
        r#"/// Whether a plug is on.
public type PlugState = Enum {
    on: {
        wire_name: "ON"
    }
    off: {
        wire_name: "OFF"
    }
}
"#,
    ),
    (
        "shared/providers/acme_sensors/v1/events/plug_changed.jadpo",
        r#"/// A plug's state changed.
public type PlugChanged = Event {
    device: Text {
        max_length: 64
    }
    state: PlugState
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

/// The project, checked, with its migration, its broker at `address`,
/// written out, since the broker's port is chosen as it starts, and a test
/// database of its own; `None` when live tests are skipped.
fn load(name: &str, address: &str) -> Option<Loaded> {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mqtt-ws5-{name}"));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in FILES {
        write(&root, path, &text.replace("BROKER_ADDRESS", address));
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

/// Runs `script` while `holding` holds the session, until the script ends.
async fn while_holding(holding: impl Future<Output = ()>, script: impl Future<Output = ()>) {
    let mut holding = std::pin::pin!(holding);
    let mut script = std::pin::pin!(script);
    std::future::poll_fn(|cx| {
        if script.as_mut().poll(cx).is_ready() {
            return Poll::Ready(());
        }
        if holding.as_mut().poll(cx).is_ready() {
            panic!("the session stopped being held");
        }
        Poll::Pending
    })
    .await;
}

/// Waits until the broker says `done`, for at most fifteen seconds.
async fn until(server: &Server, done: impl Fn(&State) -> bool) {
    for _ in 0..750 {
        if server.with(|state| done(state)) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!(
        "the broker never got there: {}",
        server.with(|state| format!(
            "{:?}",
            (
                &state.connections,
                &state.subscribes,
                &state.acks,
                &state.received
            )
        ))
    );
}

/// Each event kept, its type's key and payload, oldest first.
async fn events<D: jadpo_runtime::Database>(host: &Faked<Harness<D>>) -> Vec<(String, String)> {
    host.host()
        .rows("SELECT \"event\", \"payload\"::text FROM \"jadpo_outbox\" ORDER BY \"emitted_at\", \"id\"")
        .await
        .into_iter()
        .map(|row| match row.as_slice() {
            [SqlValue::Text(event), SqlValue::Text(payload)] => (event.clone(), payload.clone()),
            other => panic!("{other:?}"),
        })
        .collect()
}

/// Waits until `count` events are kept.
async fn kept<D: jadpo_runtime::Database>(
    host: &Faked<Harness<D>>,
    count: usize,
) -> Vec<(String, String)> {
    for _ in 0..500 {
        let found = events(host).await;
        if found.len() >= count {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("never kept {count} events: {:?}", events(host).await);
}

/// The deliveries' states, oldest first.
async fn deliveries<D: jadpo_runtime::Database>(host: &Faked<Harness<D>>) -> Vec<Vec<SqlValue>> {
    host.host()
        .rows("SELECT \"d\".\"status\", \"d\".\"last_failure\"->>'code' FROM \"jadpo_deliveries\" AS \"d\" JOIN \"jadpo_outbox\" AS \"o\" ON \"o\".\"id\" = \"d\".\"outbox_id\" ORDER BY \"o\".\"emitted_at\", \"d\".\"id\"")
        .await
}

fn run(only_311: bool) {
    let server = Server::start();
    server.with(|state| state.only_311 = only_311);
    let name = if only_311 { "v311" } else { "v5" };
    let Some(loaded) = load(name, &server.address()) else {
        return;
    };
    let program = &loaded.program;
    let publishing = Executor::plan(program)
        .connections
        .iter()
        .find_map(|connection| match &connection.driver {
            jadpo_std::connections::ConnectionDriver::Mqtt(plan) => Some(plan.publishing.clone()),
            _ => None,
        })
        .expect("the broker's plan");
    let settings = Settings::new(
        &server.address(),
        false,
        Security::Roots,
        "house-server",
        None,
        None,
        publishing,
    )
    .expect("the settings read");
    let broker = Rc::new(Mqtt::new(
        "house",
        settings,
        Rc::new(NativeTransport) as Rc<dyn Transport>,
        Arc::new(BrokerStates::default()),
    ));
    let harness = Harness::postgres(&loaded.url).at(T0).random_from(0);
    harness.set_timer(jadpo_std::mqtt::SEND_EVERY_MS, Timer::Real);
    harness.set_timer(jadpo_std::mqtt::LOCK_CHECK_MS, Timer::Real);
    let host = Faked::new(harness)
        .with_broker("house", Rc::clone(&broker) as Rc<dyn Broker>)
        .with("house", Rc::clone(&broker) as Rc<dyn Capability>);
    // A retained message waiting on a topic before the first subscription.
    server.publish(
        "zigbee2mqtt/attic",
        br#"{"temperature": 19.0, "battery": 90}"#,
        1,
        true,
    );
    let runtime = Runtime::new().expect("runtime");
    runtime.block_on(async {
        while_holding(hold(program, &host), async {
            until(&server, |state| state.subscribes.len() == 1).await;
            // Retained, sent once on the first subscription.
            let found = kept(&host, 1).await;
            assert!(found[0].1.contains("attic"), "{found:?}");
            assert!(
                found[0].1.contains("292.15") && found[0].1.contains("90%"),
                "{found:?}"
            );
            // A sensor's JSON, its device from the topic.
            server.publish(
                "zigbee2mqtt/hall",
                br#"{"temperature": 21.5, "battery": 85, "linkquality": 120}"#,
                1,
                false,
            );
            let found = kept(&host, 2).await;
            // 21.5 °C, kept as a `Temperature`, and 85 as a `Percentage`;
            // `linkquality`, which the event doesn't declare, left out.
            assert!(
                found.iter().any(|(_, payload)| payload.contains("\"hall\"")
                    && payload.contains("294.65")
                    && payload.contains("85%")
                    && !payload.contains("linkquality")),
                "{found:?}"
            );
            // A bare `ON` into an enum.
            server.publish("tele/plug-1/STATE", b"ON", 1, false);
            let found = kept(&host, 3).await;
            assert!(
                found
                    .iter()
                    .any(|(event, payload)| event.contains("PlugChanged")
                        && payload.contains("plug-1")
                        && payload.contains("\"ON\"")),
                "{found:?}"
            );
            // An empty payload deletes a retained message: nothing kept.
            server.publish("tele/plug-1/STATE", b"", 1, false);
            // Unreadable: parked, by its connection and filter.
            server.publish("zigbee2mqtt/porch", b"not json", 1, false);
            for _ in 0..250 {
                let parked = host
                    .host()
                    .rows("SELECT 1 FROM \"jadpo_parked_messages\"")
                    .await;
                if parked.len() == 1 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            // Kept, then the acknowledgement lost, as when the server
            // stops between its commit and its PUBACK: the broker sends it
            // again, marked, once the connection is found again, and it is
            // dropped as a repeat.
            server.with(|state| state.lose_acks = 1);
            server.publish(
                "zigbee2mqtt/kitchen",
                br#"{"temperature": 20.0, "battery": 70}"#,
                1,
                false,
            );
            kept(&host, 4).await;
            server.drop_connection();
            until(&server, |state| state.connections.len() == 2).await;
            until(&server, |state| state.acks.len() >= 6).await;
            // A command, received and published to the topic its fields
            // build.
            server.publish("house/plug-2/command", b"ON", 1, false);
            until(&server, |state| !state.received.is_empty()).await;
        })
        .await;
        broker.release();
        let found = events(&host).await;
        assert_eq!(found.len(), 5, "{found:?}");
        // Neither the repeat nor the retained message again: the session
        // was found, so nothing was subscribed to again.
        assert_eq!(server.with(|state| state.subscribes.len()), 1);
        let parked = host
            .host()
            .rows("SELECT \"reason\", \"queue\" FROM \"jadpo_parked_messages\"")
            .await;
        assert_eq!(
            parked,
            vec![vec![
                SqlValue::Text("unreadable".into()),
                SqlValue::Text("house zigbee2mqtt/{device}".into())
            ]]
        );
        let received = server.with(|state| state.received.clone());
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].topic, "cmnd/plug-2/POWER");
        assert_eq!(received[0].payload, b"ON");
        assert_eq!(received[0].level, if only_311 { 4 } else { 5 });
        let levels = server.with(|state| state.connections.clone());
        assert!(
            levels
                .iter()
                .all(|level| *level == if only_311 { 4 } else { 5 }),
            "{levels:?}"
        );

        // A command kept while no server held the session, and still not
        // sent 30 seconds on, fails as `expired` once it is held again.
        host.host().set_now(T0 + 1_000);
        let queue = Executor::plan(program)
            .receiving()
            .and_then(|receiving| {
                receiving
                    .queues
                    .iter()
                    .find(|queue| queue.parked_as().ends_with("command"))
                    .cloned()
            })
            .expect("the command's queue");
        let mut ctx = host.host().ctx_on(program, &host);
        let taken = take(
            program,
            &queue,
            &mut ctx,
            r#"{"device":"plug-3","state":"ON"}"#,
        )
        .await;
        drop(ctx);
        assert!(matches!(taken, Taken::Kept(_)), "{taken:?}");
        host.host().set_now(T0 + 40_000);
        while_holding(hold(program, &host), async {
            until(&server, |state| state.connections.len() == 3).await;
            for _ in 0..250 {
                let states = deliveries(&host).await;
                if states
                    .last()
                    .is_some_and(|last| last[0] == SqlValue::Text("failed".into()))
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        broker.release();
        assert_eq!(
            deliveries(&host).await.last().cloned(),
            Some(vec![
                SqlValue::Text("failed".into()),
                SqlValue::Text("expired".into())
            ])
        );
        assert_eq!(server.with(|state| state.received.len()), 1);
    });
}

#[test]
fn a_brokers_messages_are_kept_once_and_commands_published_on_mqtt_5() {
    run(false);
}

#[test]
fn a_brokers_messages_are_kept_once_and_commands_published_on_mqtt_3_1_1() {
    run(true);
}
