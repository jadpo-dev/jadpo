//! A Kafka topic received as events and events published to one, against
//! live PostgreSQL and the Kafka double on a port of this machine (area
//! 11, "The Kafka driver"; chunk L2g): the app's tick reads the warehouse's
//! topic through its consumer group; each message is kept once as its
//! event, with its id in `jadpo_received_events`, and the group's offset
//! committed past it; a repeat keeps nothing and is committed past too; a
//! message that can't be read as its event is parked whole for an
//! operator and committed past; and the event, which the app publishes
//! onward, is written to the `parcels` topic, keyed by its id. The
//! database is the one `JADPO_TEST_DATABASE_URL` names or one started
//! from the machine's PostgreSQL tools; `JADPO_SKIP_POSTGRES=1` skips
//! them.

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use jadpo_cli::{Output, run};
use jadpo_drivers::Transport;
use jadpo_drivers::kafka::testing::{Double, TcpDouble};
use jadpo_drivers::kafka::wire::Compression;
use jadpo_drivers::kafka::{Kafka, Security, Settings};
use jadpo_host_native::{NativeTransport, Runtime};
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::capability::{Capability, Faked};
use jadpo_runtime::receiving::Consumer;
use jadpo_runtime::schedules::tick;
use jadpo_runtime::{Outcome, SqlValue};
use jadpo_term::Environment;
use jadpo_test::host::Harness;

const FILES: &[(&str, &str)] = &[
    (
        "app.jadpo",
        r#"use stock/events { OrderShipped }

application {
    connections: {
        warehouse_events: {
            driver: Driver.kafka
            brokers: config.kafka_brokers
            topic: "warehouse-events"
            group: "shop"
            tls: false
        }
        parcels: {
            driver: Driver.kafka
            brokers: config.kafka_brokers
            topic: "parcels"
            tls: false
        }
    }
    receiving: {
        warehouse_events: {
            type_at: "type"
            id_at: "message_id"
            events: [OrderShipped]
        }
    }
    publishing: {
        parcels: {
            events: [OrderShipped]
        }
    }
}
"#,
    ),
    (
        "config.jadpo",
        r#"config {
    kafka_brokers: Text
}
"#,
    ),
    (
        "domains/stock/events/order_shipped.jadpo",
        r#"/// An order left the warehouse.
public type OrderShipped = Event {
    wire_name: "order.shipped"
    order: Text {
        max_length: 12
    }
}
"#,
    ),
    (
        "domains/stock/entities/shipment.jadpo",
        r#"entity Shipment {
    id: Uuid
    order: Text {
        max_length: 12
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
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut env = Environment::empty()
        .with_var("SOURCE_DATE_EPOCH", &(T0 / 1000).to_string())
        .with_var("NO_COLOR", "1")
        .with_var("USER", "sam");
    if let Ok(url) = std::env::var("JADPO_TEST_DATABASE_URL") {
        env = env.with_var("JADPO_TEST_DATABASE_URL", &url);
    }
    run(&args, &env.with_cwd(cwd))
}

struct Loaded {
    _root: PathBuf,
    program: Program,
    _databases: jadpo_test::database::TestDatabases,
    url: String,
}

/// The project, checked, with its migration, reading `brokers`, and a test
/// database of its own; `None` when live tests are skipped.
fn load(name: &str, brokers: &str) -> Option<Loaded> {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("kafka-l2g-{name}"));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in FILES {
        write(&root, path, text);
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
    let brokers = brokers.to_string();
    let variables =
        move |name: &str| -> Option<String> { (name == "KAFKA_BROKERS").then(|| brokers.clone()) };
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

fn kafka(brokers: &str, topic: &str, group: Option<&str>) -> Rc<Kafka> {
    let settings = Settings::new(brokers, topic, group, None, Security::Plain).expect("settings");
    Rc::new(Kafka::new(
        settings,
        Rc::new(NativeTransport) as Rc<dyn Transport>,
    ))
}

fn shipped(id: &str, order: &str) -> String {
    format!(r#"{{"type":"order.shipped","message_id":"{id}","order":"{order}"}}"#)
}

/// The topic's messages are kept once as events and parked when they
/// can't be read, the group's offset committed past each; the event is
/// published onward to `parcels`, keyed by its id.
#[test]
fn a_topics_messages_are_kept_once_and_published_onward() {
    let double = TcpDouble::start(
        Double::new()
            .with_topic("warehouse-events", 2)
            .with_topic("parcels", 3),
    );
    let Some(loaded) = load("kept", &double.brokers()) else {
        return;
    };
    let (first, repeat, unreadable) = (
        shipped("w-1", "A-100"),
        shipped("w-1", "A-100"),
        "not json".to_string(),
    );
    let second = shipped("w-2", "A-101");
    double.with(|double| {
        double.send(
            "warehouse-events",
            0,
            &[&first, &repeat, &unreadable],
            Compression::None,
        );
        double.send("warehouse-events", 1, &[&second], Compression::Lz4);
    });
    let consumer = kafka(&double.brokers(), "warehouse-events", Some("shop"));
    let producer = kafka(&double.brokers(), "parcels", None);
    let host = Faked::new(Harness::postgres(&loaded.url).at(T0).random_from(0))
        .with_consumer("warehouse_events", Rc::clone(&consumer) as Rc<dyn Consumer>)
        .with("parcels", Rc::clone(&producer) as Rc<dyn Capability>);
    let runtime = Runtime::new().expect("runtime");
    runtime.block_on(async {
        let ticked = tick(&loaded.program, &host, T0).await;
        assert!(ticked.problems.is_empty(), "{:?}", ticked.problems);
        let received = ticked.received.expect("messages received");
        assert_eq!(
            (
                received.kept,
                received.repeats,
                received.parked,
                received.left
            ),
            (2, 1, 1, 0)
        );
        assert!(
            ticked
                .deliveries
                .iter()
                .all(|outcome| matches!(outcome, Outcome::Value(_))),
            "{:?}",
            ticked.deliveries
        );
        let ids = host
            .host()
            .rows("SELECT \"source\", \"event_id\" FROM \"jadpo_received_events\" ORDER BY 2")
            .await;
        assert_eq!(
            ids,
            vec![
                vec![
                    SqlValue::Text("queue warehouse_events".into()),
                    SqlValue::Text("w-1".into())
                ],
                vec![
                    SqlValue::Text("queue warehouse_events".into()),
                    SqlValue::Text("w-2".into())
                ],
            ]
        );
        let parked = host
            .host()
            .rows("SELECT \"reason\", \"queue\" FROM \"jadpo_parked_messages\"")
            .await;
        assert_eq!(
            parked,
            vec![vec![
                SqlValue::Text("unreadable".into()),
                SqlValue::Text("warehouse_events".into())
            ]]
        );
        // Nothing more to receive: the next tick keeps nothing.
        host.host().set_now(T0 + 10_000);
        let again = tick(&loaded.program, &host, T0 + 10_000).await;
        assert!(again.problems.is_empty(), "{:?}", again.problems);
        assert_eq!(again.received, None);
    });
    let state = double.state();
    assert_eq!(
        state.committed("shop", "warehouse-events"),
        [(0, 3), (1, 1)].into_iter().collect()
    );
    let published = state.records("parcels");
    assert_eq!(published.len(), 2, "{published:?}");
    for (_, record) in &published {
        let body = String::from_utf8(record.value.clone().unwrap()).unwrap();
        let id = String::from_utf8(record.key.clone().unwrap()).unwrap();
        assert!(
            body.contains(&format!(r#""id":"{id}""#)) && body.contains(r#""type":"order.shipped""#),
            "{body}"
        );
    }
}
