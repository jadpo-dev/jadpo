//! The MQTT driver through the native host (chunk WS5): over this
//! machine's sockets, against the in-process broker, on MQTT 5 and 3.1.1,
//! it connects keeping its session, falls back to 3.1.1 for a broker that
//! speaks only that, subscribes, hands on each message, acknowledges it
//! when asked, reconnects after the broker drops it and hears again, marked
//! as a repeat, what it hadn't acknowledged, publishes a delivery to the
//! topic its event fills with its id and type on MQTT 5, is refused as
//! `misconfigured` for a credential the broker refuses and for a session
//! another client takes over, and reads past a message over 1 MiB; and,
//! when the run names a real broker in `JADPO_TEST_MQTT_URL`, publishes
//! to it and hears what it published.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use jadpo_drivers::Transport;
use jadpo_drivers::mqtt::testing::Server;
use jadpo_drivers::mqtt::{BrokerStates, Mqtt, Security, Settings, Timing};
use jadpo_host_native::{NativeTransport, Runtime};
use jadpo_runtime::brokers::{Broker, Heard, Message, Subscription};
use jadpo_runtime::capability::{Answer, Capability};
use jadpo_runtime::publishing::Published;
use jadpo_std::MqttVersion;
use jadpo_std::mqtt::{TopicEvent, TopicPlan};

fn driver(address: &str, version: Option<MqttVersion>, credential: Option<(&str, &str)>) -> Mqtt {
    named(address, "house-server", version, credential)
}

fn named(
    address: &str,
    client_id: &str,
    version: Option<MqttVersion>,
    credential: Option<(&str, &str)>,
) -> Mqtt {
    let publishing = vec![TopicPlan {
        topic: "cmnd/{device}/POWER".into(),
        payload_field: Some("state".into()),
        qos: 1,
        retain: false,
        events: vec![TopicEvent {
            type_name: "plug.switched".into(),
            members: vec![
                ("device".into(), "device".into()),
                ("state".into(), "state".into()),
            ],
        }],
    }];
    let settings = Settings::new(
        address,
        false,
        Security::Roots,
        client_id,
        credential.map(|(username, password)| (username.to_string(), password.to_string())),
        version,
        publishing,
    )
    .expect("the settings read");
    Mqtt::new(
        "house",
        settings,
        Rc::new(NativeTransport) as Rc<dyn Transport>,
        Arc::new(BrokerStates::default()),
    )
    .with_timing(Timing {
        keep_alive_seconds: 1,
        first_wait_ms: 50,
        longest_wait_ms: 200,
    })
}

/// What the driver hears next, within a few seconds.
async fn next(broker: &Mqtt) -> Heard {
    tokio::time::timeout(Duration::from_secs(5), broker.heard())
        .await
        .expect("heard within five seconds")
}

/// The next message the driver hears, past what else it hears.
async fn message(broker: &Mqtt) -> Message {
    loop {
        if let Heard::Message(message) = next(broker).await {
            return message;
        }
    }
}

/// `work`'s output, the driver hearing the broker meanwhile, as the
/// runtime's holder does, so the broker's acknowledgements are read.
async fn while_hearing<T>(broker: &Mqtt, work: impl std::future::Future<Output = T>) -> T {
    let mut work = std::pin::pin!(work);
    let mut hearing = std::pin::pin!(async {
        loop {
            let _ = broker.heard().await;
        }
    });
    std::future::poll_fn(|cx| {
        if let std::task::Poll::Ready(done) = work.as_mut().poll(cx) {
            return std::task::Poll::Ready(done);
        }
        let _ = hearing.as_mut().poll(cx);
        std::task::Poll::Pending
    })
    .await
}

fn subscriptions() -> Vec<Subscription> {
    vec![Subscription {
        filter: "zigbee2mqtt/+".into(),
        qos: 1,
        retained: true,
    }]
}

fn switched(device: &str) -> Published {
    Published {
        id: "0190e1a6-0000-7000-8000-000000000001".into(),
        type_name: "plug.switched".into(),
        body: format!(
            r#"{{"id":"0190e1a6-0000-7000-8000-000000000001","type":"plug.switched","data":{{"device":"{device}","state":"ON"}}}}"#
        ),
        traceparent: None,
        expires_at: Some(i64::MAX / 2),
    }
}

#[test]
fn messages_are_heard_acknowledged_and_sent_again_after_a_reconnect() {
    for only_311 in [false, true] {
        let server = Server::start();
        server.with(|state| state.only_311 = only_311);
        let broker = driver(&server.address(), None, None);
        Runtime::new().expect("runtime").block_on(async {
            let version = if only_311 {
                MqttVersion::V311
            } else {
                MqttVersion::V5
            };
            assert_eq!(
                next(&broker).await,
                Heard::Opened {
                    session_present: false,
                    version
                }
            );
            broker
                .subscribe(&subscriptions(), &[])
                .await
                .expect("subscribed");
            assert_eq!(
                server.with(|state| state.subscribes.clone()),
                [["zigbee2mqtt/+"]]
            );
            server.publish("zigbee2mqtt/hall", br#"{"temperature":21.5}"#, 1, false);
            let first = message(&broker).await;
            assert_eq!(
                (first.topic.as_str(), first.qos, first.dup),
                ("zigbee2mqtt/hall", 1, false)
            );
            // Not acknowledged: the broker sends it again, marked, once the
            // session is found again.
            server.drop_connection();
            match next(&broker).await {
                Heard::Closed { misconfigured, .. } => assert!(!misconfigured),
                other => panic!("{other:?}"),
            }
            assert_eq!(
                next(&broker).await,
                Heard::Opened {
                    session_present: true,
                    version
                }
            );
            let again = message(&broker).await;
            assert_eq!(
                (again.payload.clone(), again.packet_id, again.dup),
                (first.payload.clone(), first.packet_id, true)
            );
            broker.acknowledge(&again).await;
            for _ in 0..100 {
                if server.with(|state| state.acks.contains(&again.packet_id)) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert_eq!(server.with(|state| state.acks.clone()), [again.packet_id]);
            // Two connections, the first at MQTT 5 unless the broker speaks
            // only 3.1.1, which was then remembered.
            let levels = server.with(|state| state.connections.clone());
            assert_eq!(levels, if only_311 { vec![4, 4] } else { vec![5, 5] });
            broker.release();
        });
    }
}

#[test]
fn a_delivery_is_published_to_the_topic_its_event_fills() {
    for only_311 in [false, true] {
        let server = Server::start();
        server.with(|state| state.only_311 = only_311);
        let broker = driver(&server.address(), None, None);
        Runtime::new().expect("runtime").block_on(async {
            assert!(matches!(next(&broker).await, Heard::Opened { .. }));
            let call = switched("plug-1").call("house");
            // The answer is read while the driver hears the broker.
            let answer = while_hearing(&broker, broker.call(&call)).await;
            assert!(matches!(answer, Answer::Value(_)), "{answer:?}");
            let received = server.with(|state| state.received.clone());
            assert_eq!(received.len(), 1);
            assert_eq!(received[0].topic, "cmnd/plug-1/POWER");
            assert_eq!(received[0].payload, b"ON");
            assert!(!received[0].retain);
            if only_311 {
                assert!(received[0].user.is_empty());
                assert_eq!(received[0].expiry, None);
            } else {
                assert_eq!(
                    received[0].user,
                    [
                        (
                            "id".to_string(),
                            "0190e1a6-0000-7000-8000-000000000001".to_string()
                        ),
                        ("type".to_string(), "plug.switched".to_string())
                    ]
                );
                assert!(received[0].expiry.is_some());
            }
            // A field that would publish to another topic fails as refused.
            let answer = while_hearing(&broker, broker.call(&switched("a/b").call("house"))).await;
            assert_eq!(answer, Answer::Failed("refused".into()));
            broker.release();
        });
    }
}

#[test]
fn a_refused_credential_and_a_session_taken_over_are_misconfigured() {
    let server = Server::start();
    server.with(|state| state.refuse = Some(0x86));
    let broker = driver(&server.address(), None, Some(("jadpo", "not-the-password")));
    Runtime::new().expect("runtime").block_on(async {
        match next(&broker).await {
            Heard::Closed { why, misconfigured } => {
                assert!(misconfigured);
                assert!(!why.contains("not-the-password"), "{why}");
            }
            other => panic!("{other:?}"),
        }
        server.with(|state| state.refuse = None);
        assert!(matches!(next(&broker).await, Heard::Opened { .. }));
        server.disconnect(0x8E);
        match next(&broker).await {
            Heard::Closed { why, misconfigured } => {
                assert!(misconfigured, "{why}");
                assert!(why.contains("took the session over"), "{why}");
            }
            other => panic!("{other:?}"),
        }
        broker.release();
    });
}

#[test]
fn a_pinned_version_is_never_fallen_back_from() {
    let server = Server::start();
    server.with(|state| state.only_311 = true);
    let broker = driver(&server.address(), Some(MqttVersion::V5), None);
    Runtime::new().expect("runtime").block_on(async {
        match next(&broker).await {
            Heard::Closed { misconfigured, .. } => assert!(misconfigured),
            other => panic!("{other:?}"),
        }
    });
}

#[test]
fn a_message_over_a_mebibyte_is_read_past_and_never_kept() {
    let server = Server::start();
    server.with(|state| state.only_311 = true);
    let broker = driver(&server.address(), None, None);
    Runtime::new().expect("runtime").block_on(async {
        assert!(matches!(next(&broker).await, Heard::Opened { .. }));
        broker
            .subscribe(&subscriptions(), &[])
            .await
            .expect("subscribed");
        let large = vec![b'x'; 1024 * 1024 + 10];
        server.publish("zigbee2mqtt/hall", &large, 1, false);
        server.publish("zigbee2mqtt/porch", b"{}", 1, false);
        loop {
            match next(&broker).await {
                Heard::Skipped { topic, size } => {
                    assert_eq!(topic, "zigbee2mqtt/hall");
                    assert!(size > 1024 * 1024);
                    break;
                }
                Heard::Message(message) => panic!("{}", message.topic),
                _ => {}
            }
        }
        assert_eq!(message(&broker).await.topic, "zigbee2mqtt/porch");
        broker.release();
    });
}

#[test]
fn a_real_broker_hears_what_is_published_to_it() {
    let Some(address) = jadpo_drivers::mqtt::testing::real() else {
        return;
    };
    let device = format!("jadpo-test-{}", std::process::id());
    let publisher = named(&address, &format!("{device}-out"), None, None);
    let listener = named(&address, &format!("{device}-in"), None, None);
    Runtime::new().expect("runtime").block_on(async {
        assert!(matches!(next(&listener).await, Heard::Opened { .. }));
        let filter = Subscription {
            filter: format!("cmnd/{device}/POWER"),
            qos: 1,
            retained: false,
        };
        listener
            .subscribe(std::slice::from_ref(&filter), &[])
            .await
            .expect("subscribed");
        assert!(matches!(next(&publisher).await, Heard::Opened { .. }));
        let answer =
            while_hearing(&publisher, publisher.call(&switched(&device).call("house"))).await;
        assert!(matches!(answer, Answer::Value(_)), "{answer:?}");
        let heard = message(&listener).await;
        assert_eq!(heard.topic, format!("cmnd/{device}/POWER"));
        assert_eq!(heard.payload, b"ON");
        listener.acknowledge(&heard).await;
        listener
            .subscribe(&[], &[filter.filter])
            .await
            .expect("unsubscribed");
        listener.release();
        publisher.release();
    });
}
