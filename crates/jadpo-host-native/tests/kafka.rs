//! Kafka through the native host (chunk L2g): the driver over this
//! machine's sockets publishes events to a topic and two servers of one
//! app read it through one consumer group, each message once, the
//! group's offsets committed past what was kept, so a server started
//! again reads on from there. The broker is the Kafka double on a port of
//! this machine, and a real broker too when the run names one in
//! `JADPO_TEST_KAFKA_URL` (`host:port`, plain TCP, no credential); a run
//! without one prints a `skipped:` line.

use std::rc::Rc;

use jadpo_drivers::Transport;
use jadpo_drivers::kafka::testing::{Double, TcpDouble, real};
use jadpo_drivers::kafka::{Kafka, Security, Settings};
use jadpo_host_native::{NativeTransport, Runtime};
use jadpo_runtime::publishing::Published;
use jadpo_runtime::receiving::{Consumer, Settled};

fn driver(brokers: &str, topic: &str, group: Option<&str>) -> Kafka {
    let settings =
        Settings::new(brokers, topic, group, None, Security::Plain).expect("the settings read");
    Kafka::new(settings, Rc::new(NativeTransport) as Rc<dyn Transport>)
}

fn event(id: &str) -> Published {
    Published {
        id: id.into(),
        type_name: "order.shipped".into(),
        body: format!(r#"{{"type":"order.shipped","message_id":"{id}","order":"A-{id}"}}"#),
        traceparent: None,
        expires_at: None,
    }
}

/// Publishes `id`, trying again while a new topic's leaders settle.
async fn publish(kafka: &Kafka, id: &str) {
    for _ in 0..40 {
        if kafka.publish(&event(id), 1_792_486_800_000).await.is_ok() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    panic!("`{id}` was never published");
}

/// Polls `consumer` until `count` messages have come, or a few seconds
/// pass, settling each as kept.
async fn read(consumer: &Kafka, count: usize) -> Vec<String> {
    let mut out = Vec::new();
    for _ in 0..40 {
        let polled = consumer.poll(10).await.expect("a poll");
        let settled: Vec<Settled> = polled
            .iter()
            .map(|message| Settled {
                partition: message.partition,
                offset: message.offset,
                acknowledged: true,
            })
            .collect();
        consumer.settle(&settled).await.expect("settled");
        out.extend(polled.into_iter().map(|message| message.body));
        if out.len() >= count {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    out
}

/// Three events published are each read once by the group; a server
/// started again in the same group reads only what came after.
fn published_events_are_read_once_by_the_group(brokers: &str, topic: &str, group: &str) {
    let runtime = Runtime::new().expect("a runtime");
    runtime.block_on(async {
        let producer = driver(brokers, topic, None);
        for id in ["w-1", "w-2", "w-3"] {
            publish(&producer, id).await;
        }
        let consumer = driver(brokers, topic, Some(group));
        let mut first = read(&consumer, 3).await;
        first.sort();
        assert_eq!(
            first,
            [event("w-1").body, event("w-2").body, event("w-3").body]
        );
        publish(&producer, "w-4").await;
        assert_eq!(read(&consumer, 1).await, [event("w-4").body]);
    });
}

#[test]
fn the_double_on_a_port_is_published_to_and_read() {
    let double = TcpDouble::start(Double::new().with_topic("warehouse-events", 3));
    published_events_are_read_once_by_the_group(&double.brokers(), "warehouse-events", "shop");
    let committed = double.state().committed("shop", "warehouse-events");
    assert_eq!(committed.values().sum::<i64>(), 4, "{committed:?}");
}

/// The same against a real broker, when the run names one.
#[test]
fn a_real_broker_is_published_to_and_read() {
    let Some(kafka) = real() else {
        return;
    };
    let topic = kafka.topic("events", 3);
    published_events_are_read_once_by_the_group(&kafka.brokers, &topic, &format!("{topic}-group"));
}
