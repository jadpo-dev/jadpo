//! The Kafka driver against the in-process double ([`super::testing`]),
//! over pipes on one thread: what it publishes and where, how its group
//! hands out partitions and keeps offsets, what it reads of every codec
//! and transaction, signing in, and how each connection is secured.

use std::cell::{Cell, RefCell};
use std::io;
use std::rc::Rc;

use jadpo_runtime::LocalFuture;
use jadpo_runtime::capability::{Answer, Call, Capability, Repeat};
use jadpo_runtime::publishing::Published;
use jadpo_runtime::receiving::{Consumer, Settled};
use jadpo_std::kafka::Broker;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

use super::testing::{Double, Session};
use super::wire::{Compression, code};
use super::*;
use crate::{Endpoint, Stream, Transport, Trust};

/// A host whose connections are pipes to one double, played on the same
/// thread.
struct Doubled {
    double: Rc<RefCell<Double>>,
    clock: Rc<Cell<i64>>,
    connects: RefCell<Vec<Endpoint>>,
    /// Each upgrade: the name, and whether only an authority was trusted.
    upgrades: RefCell<Vec<(String, bool)>>,
    refused: Cell<bool>,
}

impl Doubled {
    fn new(double: Double) -> Rc<Doubled> {
        Rc::new(Doubled {
            double: Rc::new(RefCell::new(double)),
            clock: Rc::new(Cell::new(1_792_486_800_000)),
            connects: RefCell::default(),
            upgrades: RefCell::default(),
            refused: Cell::new(false),
        })
    }

    /// Another server's host, reaching the same cluster.
    fn beside(&self) -> Rc<Doubled> {
        Rc::new(Doubled {
            double: Rc::clone(&self.double),
            clock: Rc::clone(&self.clock),
            connects: RefCell::default(),
            upgrades: RefCell::default(),
            refused: Cell::new(false),
        })
    }
}

impl Transport for Doubled {
    fn connect(&self, endpoint: &Endpoint) -> LocalFuture<'_, io::Result<Box<dyn Stream>>> {
        self.connects.borrow_mut().push(endpoint.clone());
        if self.refused.get() {
            return Box::pin(async { Err(io::Error::from(io::ErrorKind::ConnectionRefused)) });
        }
        let (client, server) = tokio::io::duplex(1 << 20);
        tokio::task::spawn_local(play(server, Rc::clone(&self.double)));
        Box::pin(async move { Ok(Box::new(client) as Box<dyn Stream>) })
    }

    fn upgrade<'a>(
        &'a self,
        stream: Box<dyn Stream>,
        name: &'a str,
        trust: Trust<'a>,
    ) -> LocalFuture<'a, io::Result<Box<dyn Stream>>> {
        self.upgrades
            .borrow_mut()
            .push((name.to_string(), matches!(trust, Trust::Authorities(_))));
        Box::pin(async move { Ok(stream) })
    }

    fn spawn(&self, task: LocalFuture<'static, ()>) {
        tokio::task::spawn_local(task);
    }

    fn sleep(&self, _: u64) -> LocalFuture<'_, ()> {
        Box::pin(std::future::pending())
    }

    fn now_ms(&self) -> Option<i64> {
        Some(self.clock.get())
    }

    fn random(&self, bytes: &mut [u8]) -> bool {
        for (at, byte) in bytes.iter_mut().enumerate() {
            *byte = (at as u8).wrapping_mul(31).wrapping_add(7);
        }
        true
    }
}

/// Plays the double for one connection until the client goes, or the
/// double closes it.
async fn play(mut server: DuplexStream, double: Rc<RefCell<Double>>) {
    let mut session = Session::default();
    let mut input = Vec::new();
    let mut buffer = [0u8; 8192];
    while let Ok(read) = server.read(&mut buffer).await {
        if read == 0 {
            return;
        }
        input.extend_from_slice(&buffer[..read]);
        for request in Double::frames(&mut input) {
            let answer = double.borrow_mut().answer(&mut session, &request);
            match answer {
                Some(answer) => {
                    if server.write_all(&answer).await.is_err() {
                        return;
                    }
                }
                None => return,
            }
        }
    }
}

fn on_one_thread<T>(work: impl AsyncFnOnce() -> T) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime");
    let local = tokio::task::LocalSet::new();
    local.block_on(&runtime, work())
}

const TOPIC: &str = "warehouse-events";
const GROUP: &str = "shop";

fn settings(group: Option<&str>) -> Settings {
    Settings::new("localhost:9092", TOPIC, group, None, Security::Roots).expect("settings")
}

fn kafka(host: &Rc<Doubled>, settings: Settings) -> Kafka {
    Kafka::new(settings, Rc::clone(host) as Rc<dyn Transport>)
}

fn published(id: &str) -> Published {
    Published {
        id: id.into(),
        type_name: "parcel.shipped".into(),
        body: format!(r#"{{"id":"{id}","type":"parcel.shipped","data":{{}}}}"#),
        traceparent: Some("00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01".into()),
    }
}

fn publish_call(id: &str) -> Call {
    published(id).call("warehouse")
}

/// Each event is one record, keyed by its id, in the partition Kafka's own
/// partitioner gives that key, its value the event's body and its headers
/// its content type and trace.
#[test]
fn an_event_is_published_as_one_record_keyed_by_its_id() {
    let host = Doubled::new(Double::new().with_topic(TOPIC, 3));
    let driver = kafka(&host, settings(None));
    let answers = on_one_thread(async || {
        let mut answers = Vec::new();
        for id in ["0b9c-1", "0b9c-2", "0b9c-3", "0b9c-4"] {
            answers.push(driver.call(&publish_call(id)).await);
        }
        answers
    });
    assert!(
        answers
            .iter()
            .all(|answer| *answer == Answer::Value(jadpo_value::Value::Unit)),
        "{answers:?}"
    );
    let records = host.double.borrow().records(TOPIC);
    assert_eq!(records.len(), 4);
    for (partition, record) in &records {
        let id = String::from_utf8(record.key.clone().unwrap()).unwrap();
        assert_eq!(*partition as usize, wire::partition_of(id.as_bytes(), 3));
        assert_eq!(
            record.value.as_deref(),
            Some(published(&id).body.as_bytes())
        );
        assert_eq!(
            record.headers,
            [
                ("content-type".to_string(), b"application/json".to_vec()),
                (
                    "traceparent".to_string(),
                    published(&id).traceparent.unwrap().into_bytes()
                ),
            ]
        );
    }
    // The leaders were asked once, and reached over one kept connection;
    // to this machine without TLS.
    let seen = host.double.borrow().seen.clone();
    assert_eq!(
        seen,
        [
            wire::Api::Metadata,
            wire::Api::Produce,
            wire::Api::Produce,
            wire::Api::Produce,
            wire::Api::Produce
        ]
    );
    assert_eq!(host.connects.borrow().len(), 1);
    assert!(host.upgrades.borrow().is_empty());
}

/// A topic the cluster doesn't have, or brokers that can't be reached,
/// are tried again later; a credential refused is `misconfigured`; a
/// record the broker refuses as too large fails as `refused`.
#[test]
fn what_the_broker_answers_decides_a_publish() {
    let host = Doubled::new(Double::new());
    let driver = kafka(&host, settings(None));
    assert_eq!(
        on_one_thread(async || driver.call(&publish_call("a")).await),
        Answer::Unavailable
    );
    host.refused.set(true);
    assert_eq!(
        on_one_thread(async || driver.call(&publish_call("a")).await),
        Answer::Unavailable
    );
    let locked = Doubled::new(Double::new().with_topic(TOPIC, 1).signing_in(
        SaslMechanism::ScramSha512,
        "shop",
        "right",
    ));
    let wrong = Settings::new(
        "localhost:9092",
        TOPIC,
        None,
        Some(Credential {
            mechanism: SaslMechanism::ScramSha512,
            username: "shop".into(),
            password: "wrong".into(),
        }),
        Security::Roots,
    )
    .unwrap();
    let driver = kafka(&locked, wrong);
    assert_eq!(
        on_one_thread(async || driver.call(&publish_call("a")).await),
        Answer::Misconfigured
    );
    assert_eq!(
        answer(Err(Error::Refused(code::MESSAGE_TOO_LARGE))),
        Answer::Failed("refused".into())
    );
    assert_eq!(
        answer(Err(Error::Refused(code::TOPIC_AUTHORIZATION_FAILED))),
        Answer::Misconfigured
    );
    assert_eq!(
        answer(Err(Error::Refused(code::NOT_LEADER_OR_FOLLOWER))),
        Answer::Unavailable
    );
    assert_eq!(answer(Err(Error::Lost)), Answer::Unknown);
    // Anything but a published event is refused before it is sent.
    let other = Call::new("warehouse", "send", jadpo_value::Value::Unit, Repeat::Keyed);
    assert_eq!(
        on_one_thread(async || driver.call(&other).await),
        Answer::Misconfigured
    );
}

/// SCRAM signs in with either hash, the password never sent, and the
/// broker's own proof checked; PLAIN signs in to this machine, and is
/// refused toward a broker elsewhere without TLS.
#[test]
fn each_connection_signs_in_with_sasl() {
    for mechanism in [
        SaslMechanism::ScramSha256,
        SaslMechanism::ScramSha512,
        SaslMechanism::Plain,
    ] {
        let host = Doubled::new(
            Double::new()
                .with_topic(TOPIC, 1)
                .signing_in(mechanism, "shop", "hunter2"),
        );
        let credential = Credential {
            mechanism,
            username: "shop".into(),
            password: "hunter2".into(),
        };
        let driver = kafka(
            &host,
            Settings::new(
                "localhost:9092",
                TOPIC,
                None,
                Some(credential.clone()),
                Security::Roots,
            )
            .unwrap(),
        );
        assert_eq!(
            on_one_thread(async || driver.call(&publish_call("a")).await),
            Answer::Value(jadpo_value::Value::Unit),
            "{mechanism:?}"
        );
        assert_eq!(
            host.double.borrow().mechanisms,
            [sasl::name(mechanism).to_string()]
        );
        assert!(!format!("{driver:?}{credential:?}").contains("hunter2"));
    }
    let plain = Credential {
        mechanism: SaslMechanism::Plain,
        username: "shop".into(),
        password: "hunter2".into(),
    };
    let refused = Settings::new(
        "kafka.example.test:9092",
        TOPIC,
        None,
        Some(plain),
        Security::Plain,
    )
    .unwrap_err();
    assert!(
        refused.contains("in the clear") && !refused.contains("hunter2"),
        "{refused}"
    );
}

/// TLS to a broker elsewhere, checked for its name against the host's
/// roots; none to this machine unless an authority is named; none at all
/// with `tls: false`.
#[test]
fn each_connection_is_secured_as_its_settings_say() {
    let remote = |security: Security| {
        let host = Doubled::new(Double::new().with_topic(TOPIC, 1));
        host.double.borrow_mut().host = "b-1.kafka.example.test".into();
        host.double.borrow_mut().port = 9096;
        let driver = kafka(
            &host,
            Settings::new("b-1.kafka.example.test:9096", TOPIC, None, None, security).unwrap(),
        );
        let answer = on_one_thread(async || driver.call(&publish_call("a")).await);
        assert_eq!(answer, Answer::Value(jadpo_value::Value::Unit));
        let upgrades = host.upgrades.borrow().clone();
        upgrades
    };
    assert_eq!(
        remote(Security::Roots),
        [("b-1.kafka.example.test".to_string(), false)]
    );
    assert_eq!(
        remote(Security::Authorities(vec![vec![1, 2, 3]])),
        [("b-1.kafka.example.test".to_string(), true)]
    );
    assert!(remote(Security::Plain).is_empty());
}

fn polled(consumer: &Kafka, max: usize) -> Vec<(i32, i64, String)> {
    on_one_thread(async || consumer.poll(max).await)
        .expect("a poll")
        .into_iter()
        .map(|polled| (polled.partition, polled.offset, polled.body))
        .collect()
}

fn settle_all(consumer: &Kafka, messages: &[(i32, i64, String)]) {
    let settled: Vec<Settled> = messages
        .iter()
        .map(|(partition, offset, _)| Settled {
            partition: *partition,
            offset: *offset,
            acknowledged: true,
        })
        .collect();
    on_one_thread(async || consumer.settle(&settled).await).expect("settled");
}

/// A member joins the group, reads every partition from the earliest
/// offset Kafka keeps, each in order, and commits past what it kept; a
/// server started again reads on from the committed offsets.
#[test]
fn a_member_reads_its_partitions_and_commits_what_it_kept() {
    let host = Doubled::new(Double::new().with_topic(TOPIC, 2));
    {
        let mut double = host.double.borrow_mut();
        double.send(TOPIC, 0, &["a0", "a1"], Compression::None);
        double.send(TOPIC, 1, &["b0"], Compression::None);
        double.send(TOPIC, 0, &["a2"], Compression::None);
    }
    let consumer = kafka(&host, settings(Some(GROUP)));
    let first = polled(&consumer, 10);
    assert_eq!(
        first,
        [
            (0, 0, "a0".to_string()),
            (0, 1, "a1".to_string()),
            (0, 2, "a2".to_string()),
            (1, 0, "b0".to_string()),
        ]
    );
    settle_all(&consumer, &first);
    assert_eq!(
        host.double.borrow().committed(GROUP, TOPIC),
        [(0, 3), (1, 1)].into_iter().collect()
    );
    assert!(polled(&consumer, 10).is_empty());
    host.double
        .borrow_mut()
        .send(TOPIC, 1, &["b1"], Compression::None);
    // The member's session lapses, as a server that stops; another reads
    // on from where the group committed.
    let member = host.double.borrow().members(GROUP)[0].clone();
    host.double.borrow_mut().expire(GROUP, &member);
    let again = kafka(&host.beside(), settings(Some(GROUP)));
    assert_eq!(polled(&again, 10), [(1, 1, "b1".to_string())]);
}

/// Two servers of one app share the topic: the second to join leads a
/// rebalance, the first joins again at its next poll, and each reads
/// partitions the other doesn't.
#[test]
fn two_members_of_one_group_share_the_partitions() {
    let host = Doubled::new(Double::new().with_topic(TOPIC, 4));
    for partition in 0..4 {
        host.double.borrow_mut().send(
            TOPIC,
            partition,
            &[&format!("p{partition}")],
            Compression::None,
        );
    }
    let one = kafka(&host, settings(Some(GROUP)));
    let two = kafka(&host.beside(), settings(Some(GROUP)));
    assert!(polled(&one, 0).is_empty());
    host.clock.set(host.clock.get() + HEARTBEAT_MS);
    let read_two = polled(&two, 10);
    host.clock.set(host.clock.get() + HEARTBEAT_MS);
    let read_one = polled(&one, 10);
    let partitions = |read: &[(i32, i64, String)]| -> Vec<i32> {
        read.iter().map(|(partition, ..)| *partition).collect()
    };
    let mut all = [partitions(&read_one), partitions(&read_two)].concat();
    all.sort_unstable();
    assert_eq!(all, [0, 1, 2, 3], "{read_one:?} {read_two:?}");
    assert_eq!(partitions(&read_one).len(), 2);
    assert_eq!(host.double.borrow().members(GROUP).len(), 2);
}

/// A message the store couldn't take stops its partition there: the
/// offset is committed only up to it, and the next poll reads it again,
/// with the messages after it, while other partitions carry on.
#[test]
fn a_message_left_is_read_again_with_those_after_it() {
    let host = Doubled::new(Double::new().with_topic(TOPIC, 2));
    host.double
        .borrow_mut()
        .send(TOPIC, 0, &["a0", "a1", "a2"], Compression::None);
    host.double
        .borrow_mut()
        .send(TOPIC, 1, &["b0"], Compression::None);
    let consumer = kafka(&host, settings(Some(GROUP)));
    let first = polled(&consumer, 10);
    assert_eq!(first.len(), 4);
    let settled = [
        Settled {
            partition: 0,
            offset: 0,
            acknowledged: true,
        },
        Settled {
            partition: 0,
            offset: 1,
            acknowledged: false,
        },
        Settled {
            partition: 0,
            offset: 2,
            acknowledged: false,
        },
        Settled {
            partition: 1,
            offset: 0,
            acknowledged: true,
        },
    ];
    on_one_thread(async || consumer.settle(&settled).await).unwrap();
    assert_eq!(
        host.double.borrow().committed(GROUP, TOPIC),
        [(0, 1), (1, 1)].into_iter().collect()
    );
    assert_eq!(
        polled(&consumer, 10),
        [(0, 1, "a1".to_string()), (0, 2, "a2".to_string())]
    );
    // Messages handed out and never settled are read again too.
    assert_eq!(
        polled(&consumer, 10),
        [(0, 1, "a1".to_string()), (0, 2, "a2".to_string())]
    );
}

/// Batches in every codec Kafka names are read; an aborted transaction's
/// records and the transaction markers are not.
#[test]
fn every_codec_is_read_and_aborted_transactions_skipped() {
    let host = Doubled::new(Double::new().with_topic(TOPIC, 1));
    {
        let mut double = host.double.borrow_mut();
        double.send(TOPIC, 0, &["plain"], Compression::None);
        double.send(TOPIC, 0, &["gzip"], Compression::Gzip);
        double.send_aborted(TOPIC, 0, 42, &["never"]);
        double.send(TOPIC, 0, &["snappy"], Compression::Snappy);
        double.send(TOPIC, 0, &["lz4"], Compression::Lz4);
        double.send(TOPIC, 0, &["zstd"], Compression::Zstd);
    }
    let consumer = kafka(&host, settings(Some(GROUP)));
    let read: Vec<String> = polled(&consumer, 10)
        .into_iter()
        .map(|(_, _, body)| body)
        .collect();
    assert_eq!(read, ["plain", "gzip", "snappy", "lz4", "zstd"]);
}

/// A position Kafka no longer keeps, its retention past it, is read from
/// the earliest offset it still does.
#[test]
fn a_position_past_retention_starts_again_at_the_earliest_kept() {
    let host = Doubled::new(Double::new().with_topic(TOPIC, 1));
    host.double
        .borrow_mut()
        .send(TOPIC, 0, &["m0", "m1", "m2"], Compression::None);
    let consumer = kafka(&host, settings(Some(GROUP)));
    let first = polled(&consumer, 10);
    settle_all(&consumer, &first);
    {
        let mut double = host.double.borrow_mut();
        double.send(TOPIC, 0, &["m3"], Compression::None);
        double.send(TOPIC, 0, &["m4"], Compression::None);
        double.truncate(TOPIC, 0, 4);
    }
    assert!(polled(&consumer, 10).is_empty());
    assert_eq!(polled(&consumer, 10), [(0, 4, "m4".to_string())]);
}

#[test]
fn the_range_assignor_gives_runs_of_partitions() {
    let members = vec!["a".to_string(), "b".to_string(), "c".to_string()];
    assert_eq!(
        range(&members, &[0, 1, 2, 3, 4]),
        [
            ("a".to_string(), vec![0, 1]),
            ("b".to_string(), vec![2, 3]),
            ("c".to_string(), vec![4]),
        ]
    );
    assert_eq!(range(&members[..1], &[]), [("a".to_string(), vec![])]);
}

#[test]
fn brokers_settings_read_and_never_echo_values() {
    assert_eq!(
        settings(None).brokers,
        [Broker {
            host: "localhost".into(),
            port: 9092
        }]
    );
    assert!(Settings::new("", TOPIC, None, None, Security::Roots).is_err());
    assert!(Settings::new("a:9092", "bad topic", None, None, Security::Roots).is_err());
    assert!(Settings::new("a:9092", TOPIC, Some(""), None, Security::Roots).is_err());
}
