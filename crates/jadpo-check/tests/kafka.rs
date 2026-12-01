//! Kafka as a built-in driver (area 11, "The Kafka driver"; chunk L2g): a
//! connection with `driver: Driver.kafka` names its brokers and the one
//! topic it reads and publishes to; `receiving:` reads it through the
//! consumer group its `group:` names, and `publishing:` publishes to it;
//! it signs in with SASL from settings, its password a secret one, and is
//! secured as a database connection is.

use crate::support;

use jadpo_db::Layout;

const CONFIG: &str = "config {\n    kafka_brokers: Text\n    kafka_username: Text\n    kafka_password: Text {\n        secret: true\n    }\n    kafka_authority: Certificate\n    plain_password: Text\n}\n";

const SHIPPED: &str = "/// An order left the warehouse.\ntype OrderShipped = Event {\n    wire_name: \"order.shipped\"\n    order: Text {\n        max_length: 40\n    }\n}\n";

const PARCEL: &str = "/// A parcel was sent.\npublic type ParcelSent = Event {\n    wire_name: \"parcel.sent\"\n    order: Text {\n        max_length: 40\n    }\n}\n";

const TOPIC: &str = "            driver: Driver.kafka\n            brokers: config.kafka_brokers\n            topic: \"warehouse-events\"\n            group: \"shop\"\n            credential: {\n                mechanism: SaslMechanism.scram_sha_512\n                username: config.kafka_username\n                password: config.kafka_password\n            }\n            authority: config.kafka_authority\n";

const RECEIVING: &str = "    receiving: {\n        warehouse: {\n            type_at: \"type\"\n            id_at: \"message_id\"\n            events: [OrderShipped]\n        }\n    }\n";

const PUBLISHING: &str =
    "    publishing: {\n        parcels: {\n            events: [ParcelSent]\n        }\n    }\n";

const PARCELS: &str = "        parcels: {\n            driver: Driver.kafka\n            brokers: \"localhost:9092\"\n            topic: \"parcels\"\n            tls: false\n        }\n";

/// Each problem of an app whose connection `warehouse` holds `topic`,
/// with `more` connections and `uses` sections after `connections:`.
fn problems(topic: &str, more: &str, uses: &str) -> Vec<String> {
    let app = format!(
        "use stock/events {{ OrderShipped }}\nuse shipping/events {{ ParcelSent }}\n\napplication {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        warehouse: {{\n{topic}        }}\n{more}    }}\n    events: {{\n        store: main\n    }}\n{uses}}}\n"
    );
    let files = [
        ("app.jadpo", app.as_str()),
        ("config.jadpo", CONFIG),
        ("domains/stock/events/order_shipped.jadpo", SHIPPED),
        ("domains/shipping/events/parcel_sent.jadpo", PARCEL),
        (
            "domains/stock/entities/shipment.jadpo",
            "entity Shipment {\n    id: Uuid\n    order: Text {\n        max_length: 40\n    }\n\n    policy: {\n        create: [Access.system]\n        read: [Access.system]\n    }\n}\n",
        ),
    ];
    support::problems(Layout::Project, &files)
        .into_iter()
        .filter(|problem| {
            ![
                "import.unused",
                "layout.unused_declaration",
                "visibility.public_unused",
            ]
            .iter()
            .any(|rule| problem.contains(&format!(" {rule}:")))
                && !problem.contains(" migration.")
                && !problem.contains(" record.")
        })
        .collect()
}

#[test]
fn a_topic_is_received_through_a_group_and_published_to() {
    let uses = format!("{RECEIVING}{PUBLISHING}");
    assert_eq!(problems(TOPIC, PARCELS, &uses), Vec::<String>::new());
}

#[test]
fn a_kafka_connection_gives_its_brokers_and_topic() {
    let cases: Vec<(String, &str)> = vec![
        (
            TOPIC.replace("            brokers: config.kafka_brokers\n", ""),
            "app.jadpo connection.key_missing: `warehouse` doesn't say where its brokers are",
        ),
        (
            TOPIC.replace("            topic: \"warehouse-events\"\n", ""),
            "app.jadpo connection.key_missing: `warehouse` doesn't say which topic it reads",
        ),
        (
            TOPIC.replace("\"warehouse-events\"", "\"warehouse events\""),
            "app.jadpo connection.value_invalid: `warehouse`'s `topic:` isn't a name Kafka takes",
        ),
        (
            TOPIC.replace("config.kafka_brokers", "\"kafka://localhost:9092\""),
            "app.jadpo connection.value_invalid: `warehouse`'s `brokers:` isn't a list of brokers",
        ),
        (
            format!("{TOPIC}            partitions: 3\n"),
            "app.jadpo connection.key_invalid: A connection with `driver: Driver.kafka` takes no `partitions:`",
        ),
        (
            format!("{TOPIC}            tls: false\n"),
            "app.jadpo connection.key_invalid: `warehouse` names an authority and goes without TLS",
        ),
        (
            TOPIC.replace("config.kafka_password", "config.plain_password"),
            "app.jadpo connection.value_invalid: `warehouse`'s `password:` must be a secret setting",
        ),
        (
            TOPIC.replace("SaslMechanism.scram_sha_512", "SaslMechanism.gssapi"),
            "app.jadpo connection.value_invalid: `warehouse`'s `mechanism:` isn't a SASL mechanism",
        ),
        (
            TOPIC.replace(
                "                mechanism: SaslMechanism.scram_sha_512\n",
                "",
            ),
            "app.jadpo connection.key_missing: `warehouse`'s credential doesn't give `mechanism:`",
        ),
        (
            TOPIC.replace("config.kafka_authority", "config.kafka_username"),
            "app.jadpo connection.value_invalid: `warehouse`'s `authority:` must be a `Certificate` setting",
        ),
    ];
    for (topic, problem) in cases {
        assert_eq!(problems(&topic, "", RECEIVING), [problem], "{topic}");
    }
}

#[test]
fn a_topic_received_names_its_consumer_group() {
    let topic = TOPIC.replace("            group: \"shop\"\n", "");
    assert_eq!(
        problems(&topic, "", RECEIVING),
        [
            "app.jadpo connection.key_missing: `warehouse` doesn't say which consumer group reads its topic"
        ]
    );
    // A topic only published to needs no group.
    assert_eq!(problems(&topic, PARCELS, PUBLISHING), Vec::<String>::new());
}
