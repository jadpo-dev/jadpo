//! The MQTT driver's connections (area 11, "The MQTT driver"; chunk WS5):
//! a connection with `driver: Driver.mqtt` names its broker's address and
//! the client id the broker knows the deployment by, is secured as a
//! socket is, signs in with a username and a secret password and may pin
//! a version; `receiving:` maps each topic filter onto the events its
//! messages are, and `publishing:` each topic onto the events sent there.

use crate::support;

use jadpo_db::Layout;

const CONFIG: &str = "config {\n    broker_address: Url\n    broker_password: Text {\n        secret: true\n    }\n    plain_password: Text\n}\n";

const REPORTED: &str = "/// A sensor reported.\npublic type SensorReported = Event {\n    device: Text {\n        max_length: 64\n    }\n    temperature: Temperature\n    battery: Percentage\n}\n";

const PACKAGE: &[(&str, &str)] = &[
    (
        "shared/providers/acme_house/v1/package.jadpo",
        "/// Acme's house devices.\npackage AcmeHouse.v1 {\n    licence: Licence.proprietary\n    jadpo: \"1.0\"\n}\n",
    ),
    (
        "shared/providers/acme_house/v1/provider.jadpo",
        "/// Acme's device API.\nprovider {\n    protocol: Protocol.json_http\n    hosts: {\n        live: \"https://api.acme-house.example\"\n        sandbox: \"https://sandbox.acme-house.example\"\n    }\n    credential: CredentialScheme.bearer\n}\n",
    ),
    (
        "shared/providers/acme_house/v1/types/plug_state.jadpo",
        "/// Whether a plug is on.\npublic type PlugState = Enum {\n    on: {\n        wire_name: \"ON\"\n    }\n    off: {\n        wire_name: \"OFF\"\n    }\n}\n",
    ),
    (
        "shared/providers/acme_house/v1/events/plug_changed.jadpo",
        "/// A plug's state changed.\npublic type PlugChanged = Event {\n    wire_name: \"plug.changed\"\n    device: Text {\n        max_length: 64\n    }\n    state: PlugState\n}\n",
    ),
    (
        "shared/providers/acme_house/v1/events/plug_switched.jadpo",
        "/// A plug told to switch.\npublic type PlugSwitched = Event {\n    wire_name: \"plug.switched\"\n    device: Text {\n        max_length: 64\n    }\n    state: PlugState\n}\n",
    ),
];

const BROKER: &str = "            driver: Driver.mqtt\n            address: config.broker_address\n            private_network: true\n            client_id: \"house-server\"\n            credential: {\n                username: \"jadpo\"\n                password: config.broker_password\n            }\n";

const RECEIVING: &str = "    receiving: {\n        house: {\n            topics: {\n                \"zigbee2mqtt/{device}\": {\n                    events: [SensorReported]\n                }\n                \"tele/{device}/STATE\": {\n                    events: [AcmeHouse.PlugChanged]\n                    payload_field: \"state\"\n                }\n            }\n        }\n    }\n";

const PUBLISHING: &str = "    publishing: {\n        house: {\n            topics: {\n                \"cmnd/{device}/POWER\": {\n                    events: [AcmeHouse.PlugSwitched]\n                    payload_field: \"state\"\n                }\n            }\n            expires_after: 30s\n        }\n    }\n";

/// Each problem of an app whose connection `house` holds `house`, with
/// `uses` sections after `connections:`.
fn problems(house: &str, uses: &str) -> Vec<String> {
    let app = format!(
        "use devices/events {{ SensorReported }}\n\napplication {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        house: {{\n{house}        }}\n    }}\n    events: {{\n        store: main\n    }}\n{uses}}}\n"
    );
    let mut files = vec![
        ("app.jadpo", app.as_str()),
        ("config.jadpo", CONFIG),
        ("domains/devices/events/sensor_reported.jadpo", REPORTED),
        (
            "domains/devices/entities/reading.jadpo",
            "entity Reading {\n    id: Uuid\n    device: Text {\n        max_length: 64\n    }\n\n    policy: {\n        create: [Access.system]\n        read: [Access.system]\n    }\n}\n",
        ),
    ];
    files.extend_from_slice(PACKAGE);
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
                && !problem.contains(" package.")
        })
        .collect()
}

/// `RECEIVING`'s filters replaced by `filters`.
fn receiving(filters: &str) -> String {
    format!(
        "    receiving: {{\n        house: {{\n            topics: {{\n{filters}            }}\n        }}\n    }}\n"
    )
}

#[test]
fn a_broker_is_received_from_and_published_to() {
    let uses = format!("{RECEIVING}{PUBLISHING}");
    assert_eq!(problems(BROKER, &uses), Vec::<String>::new());
}

#[test]
fn an_mqtt_connection_gives_its_address_and_client_id() {
    let cases: Vec<(String, &str)> = vec![
        (
            BROKER.replace("            address: config.broker_address\n", ""),
            "app.jadpo connection.key_missing: `house` doesn't say where its broker is",
        ),
        (
            BROKER.replace("            client_id: \"house-server\"\n", ""),
            "app.jadpo connection.key_missing: `house` doesn't say what the broker knows it by",
        ),
        (
            BROKER.replace("\"house-server\"", "\"house server\""),
            "app.jadpo connection.value_invalid: `house`'s `client_id:` isn't one the broker takes",
        ),
        (
            BROKER.replace("config.broker_address", "\"https://broker.lan\""),
            "app.jadpo connection.value_invalid: `house`'s `address:` isn't a broker's address: it isn't an `mqtts://` or `mqtt://` address",
        ),
        (
            BROKER.replace("config.broker_address", "\"mqtt://broker.lan\""),
            "app.jadpo connection.value_invalid: `house`'s `address:` is plain `mqtt://` to another machine",
        ),
        (
            BROKER.replace("config.broker_password", "config.plain_password"),
            "app.jadpo connection.value_invalid: `house`'s `password:` must be a secret setting",
        ),
        (
            format!("{BROKER}            version: MqttVersion.v4\n"),
            "app.jadpo connection.value_invalid: `house`'s `version:` isn't a version of MQTT",
        ),
    ];
    for (house, problem) in cases {
        assert_eq!(problems(&house, RECEIVING), [problem], "{house}");
    }
    // Plain text on a private network, and a pinned version.
    let plain = BROKER
        .replace("config.broker_address", "\"mqtt://192.168.1.20\"")
        .replace(
            "            private_network: true\n",
            "            private_network: true\n            tls: false\n            version: MqttVersion.v3_1_1\n",
        );
    assert_eq!(problems(&plain, RECEIVING), Vec::<String>::new());
}

#[test]
fn a_topic_filter_is_refused_as_receiving_invalid() {
    let cases: Vec<(&str, &str)> = vec![
        (
            "                \"tele/#/STATE\": {\n                    events: [AcmeHouse.PlugChanged]\n                }\n",
            "app.jadpo receiving.invalid: `tele/#/STATE` has `#` somewhere but alone in its last level",
        ),
        (
            "                \"tele/dev+/STATE\": {\n                    events: [AcmeHouse.PlugChanged]\n                }\n",
            "app.jadpo receiving.invalid: `tele/dev+/STATE`'s level `dev+` mixes a wildcard or `{name}` with other characters",
        ),
        (
            "                \"tele/{room}/STATE\": {\n                    events: [AcmeHouse.PlugChanged]\n                    payload_field: \"state\"\n                }\n",
            "app.jadpo receiving.invalid: `tele/{room}/STATE` puts a level in `room`, which isn't a field of `AcmeHouse.PlugChanged`",
        ),
        (
            "                \"tele/{device}/STATE\": {\n                    events: [AcmeHouse.PlugChanged]\n                    payload_field: \"power\"\n                }\n",
            "app.jadpo receiving.invalid: `payload_field:` names `power`, which isn't a field of `AcmeHouse.PlugChanged`",
        ),
        (
            "                \"tele/STATE\": {\n                    events: [AcmeHouse.PlugChanged]\n                    payload_field: \"state\"\n                }\n",
            "app.jadpo receiving.invalid: `AcmeHouse.PlugChanged` requires `device`, which neither `tele/STATE` nor its payload gives",
        ),
        (
            "                \"tele/{device}/STATE\": {\n                    events: [AcmeHouse.PlugChanged]\n                }\n                \"tele/#\": {\n                    events: [AcmeHouse.PlugChanged]\n                }\n",
            "app.jadpo receiving.invalid: `tele/#` and `tele/{device}/STATE` could both match one topic",
        ),
        (
            "                \"$share/house/tele/#\": {\n                    events: [AcmeHouse.PlugChanged]\n                }\n",
            "app.jadpo receiving.invalid: `$share/house/tele/#` is a shared subscription",
        ),
        (
            "                \"tele/{device}/STATE\": {\n                    events: [AcmeHouse.PlugChanged]\n                    payload_field: \"state\"\n                    type_at: \"type\"\n                }\n",
            "app.jadpo receiving.invalid: `tele/{device}/STATE` reads a bare payload, which holds no `type_at:`",
        ),
        (
            "                \"tele/{device}/STATE\": {\n                    events: [AcmeHouse.PlugChanged]\n                    qos: 3\n                }\n",
            "app.jadpo receiving.invalid: `qos:` isn't a quality of service",
        ),
        (
            "                \"tele/{device}/STATE\": {\n                    events: [AcmeHouse.PlugChanged]\n                    retained: true\n                }\n",
            "app.jadpo receiving.invalid: `retained:` is written only as `false`",
        ),
    ];
    for (filters, problem) in cases {
        assert_eq!(
            problems(BROKER, &receiving(filters)),
            [problem],
            "{filters}"
        );
    }
    // Filters that match different topics, one without retained
    // messages at QoS 2.
    let apart = "                \"tele/{device}/STATE\": {\n                    events: [AcmeHouse.PlugChanged]\n                    payload_field: \"state\"\n                    qos: 2\n                    retained: false\n                }\n                \"stat/+/RESULT\": {\n                    events: [AcmeHouse.PlugChanged]\n                    id_at: \"id\"\n                }\n";
    assert_eq!(problems(BROKER, &receiving(apart)), Vec::<String>::new());
}

#[test]
fn a_topic_is_refused_as_publishing_invalid() {
    let topic = |topics: &str| {
        format!(
            "    publishing: {{\n        house: {{\n            topics: {{\n{topics}            }}\n            expires_after: 30s\n        }}\n    }}\n"
        )
    };
    let cases: Vec<(String, &str)> = vec![
        (
            topic("                \"cmnd/+/POWER\": {\n                    events: [AcmeHouse.PlugSwitched]\n                }\n"),
            "app.jadpo publishing.invalid: `cmnd/+/POWER` holds a wildcard, and a message is published to one topic",
        ),
        (
            topic("                \"cmnd/{device}/POWER\": {\n                    events: [AcmeHouse.PlugSwitched]\n                }\n                \"cmnd/{device}/STATE\": {\n                    events: [AcmeHouse.PlugSwitched]\n                }\n"),
            "app.jadpo publishing.invalid: `AcmeHouse.PlugSwitched` is published to two topics",
        ),
        (
            topic("                \"cmnd/{room}/POWER\": {\n                    events: [AcmeHouse.PlugSwitched]\n                }\n"),
            "app.jadpo publishing.invalid: `cmnd/{room}/POWER` fills a level from `room`, which isn't a field of `AcmeHouse.PlugSwitched`",
        ),
        (
            topic("                \"cmnd/POWER\": {\n                    events: [AcmeHouse.PlugSwitched]\n                    payload_field: \"state\"\n                }\n"),
            "app.jadpo publishing.invalid: `AcmeHouse.PlugSwitched`'s `device` would be left out: neither `cmnd/POWER` nor its payload gives it",
        ),
        (
            topic("                \"tele/{device}/STATE\": {\n                    events: [AcmeHouse.PlugSwitched]\n                    payload_field: \"state\"\n                }\n"),
            "app.jadpo publishing.invalid: The connection receives `tele/{device}/STATE`, which matches `tele/{device}/STATE`",
        ),
        (
            PUBLISHING.replace("            expires_after: 30s\n", ""),
            "app.jadpo publishing.invalid: `house` doesn't say how long an event stays worth sending",
        ),
        (
            "    publishing: {\n        house: {\n            events: [AcmeHouse.PlugSwitched]\n            expires_after: 30s\n        }\n    }\n".to_string(),
            "app.jadpo publishing.invalid: `house` publishes to topics, so its events are listed under `topics:`",
        ),
    ];
    for (publishing, problem) in cases {
        let uses = format!("{RECEIVING}{publishing}");
        assert_eq!(problems(BROKER, &uses), [problem], "{publishing}");
    }
    // A retained topic at QoS 0.
    let retained = topic(
        "                \"cmnd/{device}/POWER\": {\n                    events: [AcmeHouse.PlugSwitched]\n                    payload_field: \"state\"\n                    qos: 0\n                    retain: true\n                }\n",
    );
    assert_eq!(
        problems(BROKER, &format!("{RECEIVING}{retained}")),
        Vec::<String>::new()
    );
}

#[test]
fn a_quoted_key_outside_topics_is_still_refused() {
    let quoted = RECEIVING.replace("            topics: {\n", "            \"topics\": {\n");
    assert!(
        problems(BROKER, &quoted)
            .iter()
            .any(|problem| problem.contains("syntax.unexpected_token")),
        "{quoted}"
    );
}
