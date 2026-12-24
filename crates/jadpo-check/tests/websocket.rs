//! The WebSocket driver's connections (area 11, "The WebSocket driver";
//! chunk WS4): a connection with `driver: Driver.websocket` names its
//! socket's address, says whether it is on a private network, is secured
//! as a database connection is, `tls: false` only on a private network,
//! sends a bearer or Basic credential from secret settings and may ask for
//! a subprotocol; `receiving:` reads it, its id optional, and
//! `publishing:` writes to it, saying how long an event stays worth
//! sending and listing a package's public event in the device's spelling.

use crate::support;

use jadpo_db::Layout;

const CONFIG: &str = "config {\n    hub_address: Url\n    hub_token: Text {\n        secret: true\n    }\n    hub_password: Text {\n        secret: true\n    }\n    plain_token: Text\n    hub_authority: Certificate\n}\n";

const PRESSED: &str = "/// A button was pressed.\npublic type ButtonPressed = Event {\n    wire_name: \"button.pressed\"\n    button: Text {\n        max_length: 40\n    }\n}\n";

const HUB: &str = "            driver: Driver.websocket\n            address: config.hub_address\n            private_network: true\n            authority: config.hub_authority\n            credential: {\n                bearer: config.hub_token\n            }\n            protocol: \"hub.v1\"\n";

const RECEIVING: &str = "    receiving: {\n        hub: {\n            type_at: \"type\"\n            events: [ButtonPressed]\n        }\n    }\n";

const PUBLISHING: &str = "    publishing: {\n        hub: {\n            events: [ButtonPressed]\n            expires_after: 30s\n        }\n    }\n";

const PACKAGE: &[(&str, &str)] = &[
    (
        "shared/providers/acme_plugs/v1/package.jadpo",
        "/// Acme's plugs.\npackage AcmePlugs.v1 {\n    licence: Licence.proprietary\n    jadpo: \"1.0\"\n}\n",
    ),
    (
        "shared/providers/acme_plugs/v1/provider.jadpo",
        "/// Acme's plug hub API.\nprovider {\n    protocol: Protocol.json_http\n    hosts: {\n        live: \"https://api.acme-plugs.example\"\n        sandbox: \"https://sandbox.acme-plugs.example\"\n    }\n    credential: CredentialScheme.bearer\n}\n",
    ),
    (
        "shared/providers/acme_plugs/v1/types/plug_switch.jadpo",
        "/// Whether a plug is to be on.\npublic type PlugSwitch = Enum {\n    on: {\n        wire_name: \"ON\"\n    }\n    off: {\n        wire_name: \"OFF\"\n    }\n}\n",
    ),
    (
        "shared/providers/acme_plugs/v1/events/plug_switched.jadpo",
        "/// A plug told to switch.\npublic type PlugSwitched = Event {\n    wire_name: \"plug.switched\"\n    device: Text {\n        max_length: 64\n    }\n    switch_to: PlugSwitch\n}\n",
    ),
];

/// Each problem of an app whose connection `hub` holds `hub`, with `more`
/// connections and `uses` sections after `connections:`, and `extra`
/// files.
fn problems(hub: &str, more: &str, uses: &str, extra: &[(&str, &str)]) -> Vec<String> {
    let app = format!(
        "use devices/events {{ ButtonPressed }}\n\napplication {{\n    connections: {{\n        main: {{\n            driver: Driver.postgres\n        }}\n        hub: {{\n{hub}        }}\n{more}    }}\n    events: {{\n        store: main\n    }}\n{uses}}}\n"
    );
    let mut files = vec![
        ("app.jadpo", app.as_str()),
        ("config.jadpo", CONFIG),
        ("domains/devices/events/button_pressed.jadpo", PRESSED),
        (
            "domains/devices/entities/press.jadpo",
            "entity Press {\n    id: Uuid\n    button: Text {\n        max_length: 40\n    }\n\n    policy: {\n        create: [Access.system]\n        read: [Access.system]\n    }\n}\n",
        ),
    ];
    files.extend_from_slice(extra);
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
fn a_socket_is_received_with_no_id_and_published_to() {
    let uses = format!("{RECEIVING}{PUBLISHING}");
    assert_eq!(problems(HUB, "", &uses, &[]), Vec::<String>::new());
}

#[test]
fn a_websocket_connection_gives_its_address_and_how_it_is_reached() {
    let cases: Vec<(String, &str)> = vec![
        (
            HUB.replace("            address: config.hub_address\n", ""),
            "app.jadpo connection.key_missing: `hub` doesn't say where its socket is",
        ),
        (
            HUB.replace("config.hub_address", "\"https://hub.lan/events\""),
            "app.jadpo connection.value_invalid: `hub`'s `address:` isn't a socket's address: it isn't a `wss://` or `ws://` address",
        ),
        (
            HUB.replace("config.hub_address", "\"ws://hub.lan/events\""),
            "app.jadpo connection.value_invalid: `hub`'s `address:` is plain `ws://` to another machine",
        ),
        (
            format!("{HUB}            port: 8443\n"),
            "app.jadpo connection.key_invalid: A connection with `driver: Driver.websocket` takes no `port:`",
        ),
        (
            format!("{HUB}            tls: false\n"),
            "app.jadpo connection.key_invalid: `hub` names an authority and goes without TLS",
        ),
        (
            HUB.replace("            private_network: true\n", "")
                .replace(
                    "            authority: config.hub_authority\n",
                    "            tls: false\n",
                )
                .replace("config.hub_address", "\"ws://10.0.0.5/events\""),
            "app.jadpo connection.key_invalid: `hub` goes without TLS off a private network",
        ),
        (
            HUB.replace("private_network: true", "private_network: false"),
            "app.jadpo connection.value_invalid: `hub`'s `private_network:` is written only as `true`",
        ),
        (
            HUB.replace("config.hub_token", "config.plain_token"),
            "app.jadpo connection.value_invalid: `hub`'s `bearer:` must be a secret setting",
        ),
        (
            HUB.replace(
                "                bearer: config.hub_token\n",
                "                username: \"hub\"\n",
            ),
            "app.jadpo connection.key_missing: `hub`'s credential doesn't give `password:`",
        ),
        (
            HUB.replace("\"hub.v1\"", "\"hub v1\""),
            "app.jadpo connection.value_invalid: `hub`'s `protocol:` must be text",
        ),
    ];
    for (hub, problem) in cases {
        assert_eq!(problems(&hub, "", RECEIVING, &[]), [problem], "{hub}");
    }
    // HTTP Basic, from a username and a secret password.
    let basic = HUB.replace(
        "                bearer: config.hub_token\n",
        "                username: \"hub\"\n                password: config.hub_password\n",
    );
    assert_eq!(problems(&basic, "", RECEIVING, &[]), Vec::<String>::new());
    // Plain text on a private network, which the report says.
    let plain = HUB
        .replace(
            "            authority: config.hub_authority\n",
            "            tls: false\n",
        )
        .replace("config.hub_address", "\"ws://10.0.0.5/events\"");
    assert_eq!(problems(&plain, "", RECEIVING, &[]), Vec::<String>::new());
}

#[test]
fn publishing_to_a_socket_says_how_long_an_event_stays_worth_sending() {
    let without = PUBLISHING.replace("            expires_after: 30s\n", "");
    assert_eq!(
        problems(HUB, "", &without, &[]),
        ["app.jadpo publishing.invalid: `hub` doesn't say how long an event stays worth sending"]
    );
    let long = PUBLISHING.replace("30s", "2d");
    assert_eq!(
        problems(HUB, "", &long, &[]),
        ["app.jadpo publishing.invalid: `expires_after:` is longer than 24 hours"]
    );
    // A webhook keeps each event until it is delivered.
    let hook = "        hook: {\n            driver: Driver.webhook\n            url: \"https://partner.example/hooks\"\n            secret: config.hub_token\n        }\n";
    let hooked = "    publishing: {\n        hook: {\n            events: [ButtonPressed]\n            expires_after: 30s\n        }\n    }\n";
    assert_eq!(
        problems(HUB, hook, hooked, &[]),
        [
            "app.jadpo publishing.invalid: `hook` isn't a device's connection, so it takes no `expires_after:`"
        ]
    );
}

#[test]
fn a_devices_socket_may_publish_a_packages_public_event_in_its_spelling() {
    let publishing = "    publishing: {\n        hub: {\n            events: [AcmePlugs.PlugSwitched]\n            expires_after: 30s\n        }\n    }\n";
    let used = |uses: &str| {
        problems(HUB, "", uses, PACKAGE)
            .into_iter()
            .filter(|problem| !problem.contains("package."))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        used(&publishing.replace("{\n    publishing", "{\n    publishing")),
        Vec::<String>::new()
    );
    // Through a webhook, what leaves is the app's own contract.
    let hook = "        hook: {\n            driver: Driver.webhook\n            url: \"https://partner.example/hooks\"\n            secret: config.hub_token\n        }\n";
    let hooked = "    publishing: {\n        hook: {\n            events: [AcmePlugs.PlugSwitched]\n        }\n    }\n";
    assert_eq!(
        problems(HUB, hook, hooked, PACKAGE)
            .into_iter()
            .filter(|problem| !problem.contains("package."))
            .collect::<Vec<_>>(),
        [
            "app.jadpo publishing.invalid: `AcmePlugs.PlugSwitched` isn't one of the app's own events"
        ]
    );
}
