//! The WebSocket driver through the native host (chunk WS4): over this
//! machine's sockets, against the in-process WebSocket server, it upgrades
//! with the credential and subprotocol, hands on each frame the device
//! sends, answers its pings, pings it and closes after a silence, closes
//! with 1009 on a frame over 64 KiB, reconnects after the server closes,
//! is refused as `misconfigured` on a 401, writes a delivery as a text
//! frame, and refuses a public address with `private_network: true` and a
//! private one without it before connecting.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use jadpo_drivers::Transport;
use jadpo_drivers::websocket::testing::Server;
use jadpo_drivers::websocket::{Credential, Security, Settings, SocketStates, Timing, WebSocket};
use jadpo_host_native::{NativeTransport, Runtime};
use jadpo_runtime::capability::{Answer, Capability};
use jadpo_runtime::publishing::Published;
use jadpo_runtime::sockets::{Heard, Socket};

fn driver(address: &str, private_network: bool, credential: Option<Credential>) -> WebSocket {
    let security = if private_network {
        Security::Plain
    } else {
        Security::Roots
    };
    let settings = Settings::new(address, private_network, security, credential, None)
        .expect("the settings read");
    WebSocket::new(
        "hall_hub",
        settings,
        Rc::new(NativeTransport) as Rc<dyn Transport>,
        Arc::new(SocketStates::default()),
    )
    .with_timing(Timing {
        ping_ms: 300,
        silence_ms: 900,
        first_wait_ms: 50,
        longest_wait_ms: 200,
    })
}

/// What the driver hears next, within a few seconds.
async fn next(socket: &WebSocket) -> Heard {
    tokio::time::timeout(Duration::from_secs(20), socket.heard())
        .await
        .expect("heard within twenty seconds")
}

/// Waits until `server` says `done`.
async fn until(server: &Server, done: impl Fn(&jadpo_drivers::websocket::testing::State) -> bool) {
    for _ in 0..200 {
        if server.with(|state| done(state)) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!(
        "the server never got there: {:?}",
        server.with(|state| format!("{state:?}"))
    );
}

#[test]
fn frames_are_heard_in_order_and_the_socket_is_opened_again_after_it_closes() {
    let server = Server::start();
    let socket = driver(
        &server.address(),
        false,
        Some(Credential::Bearer("hub-token".into())),
    );
    Runtime::new().expect("runtime").block_on(async {
        assert_eq!(next(&socket).await, Heard::Opened);
        assert_eq!(socket.state(), "connected");
        let upgrade = server.with(|state| state.upgrades[0].clone());
        assert!(
            upgrade.contains(&("authorization".into(), "Bearer hub-token".into())),
            "{upgrade:?}"
        );
        server.send_text(r#"{"type":"button.pressed","id":"b-1"}"#);
        server.send_binary(&[0, 1, 2]);
        assert_eq!(
            next(&socket).await,
            Heard::Text(r#"{"type":"button.pressed","id":"b-1"}"#.into())
        );
        assert_eq!(next(&socket).await, Heard::Binary(vec![0, 1, 2]));
        // The server goes: the socket is opened again after a short wait.
        server.drop_socket();
        assert!(matches!(
            next(&socket).await,
            Heard::Closed {
                misconfigured: false,
                ..
            }
        ));
        assert_eq!(socket.state(), "reconnecting");
        assert_eq!(next(&socket).await, Heard::Opened);
        assert_eq!(server.with(|state| state.connections), 2);
        server.send_text("after");
        assert_eq!(next(&socket).await, Heard::Text("after".into()));
    });
}

#[test]
fn a_delivery_is_written_as_one_text_frame_by_the_worker_holding_the_socket() {
    let server = Server::start();
    let socket = driver(&server.address(), false, None);
    let published = Published {
        id: "0190e1a6-0000-7000-8000-000000000001".into(),
        type_name: "light.commanded".into(),
        body: r#"{"id":"0190e1a6-0000-7000-8000-000000000001","type":"light.commanded","data":{"on":true}}"#.into(),
        traceparent: None,
        expires_at: None,
    };
    let call = published.call("hall_hub");
    Runtime::new().expect("runtime").block_on(async {
        // Before it holds the socket, it is another worker's to send.
        assert!(socket.elsewhere());
        assert_eq!(next(&socket).await, Heard::Opened);
        assert!(!socket.elsewhere());
        assert_eq!(
            socket.call(&call).await,
            Answer::Value(jadpo_value::Value::Unit)
        );
        until(&server, |state| state.received.len() == 1).await;
        assert_eq!(
            server.with(|state| state.received[0].clone()),
            published.body
        );
        // Down, the delivery surely did nothing, and is tried again.
        socket.release();
        assert!(socket.elsewhere());
        until(&server, |state| state.closes == [1000]).await;
    });
}

#[test]
fn pings_go_every_interval_and_a_silence_closes_the_socket() {
    let server = Server::start();
    let socket = driver(&server.address(), false, None);
    Runtime::new().expect("runtime").block_on(async {
        assert_eq!(next(&socket).await, Heard::Opened);
        // The device's ping is answered, and its pongs keep it open.
        server.send_raw(jadpo_drivers::websocket::testing::frame(0x9, b"hi"));
        let heard = tokio::time::timeout(Duration::from_millis(700), socket.heard()).await;
        assert!(heard.is_err(), "nothing to hear: {heard:?}");
        assert!(server.with(|state| state.pings) >= 2);
        // Silent, it is closed once the silence has lasted.
        server.go_silent();
        let closed = next(&socket).await;
        assert!(
            matches!(&closed, Heard::Closed { why, .. } if why.contains("nothing from it")),
            "{closed:?}"
        );
    });
}

#[test]
fn a_frame_over_64_kib_closes_the_socket_with_1009() {
    let server = Server::start();
    let socket = driver(&server.address(), false, None);
    Runtime::new().expect("runtime").block_on(async {
        assert_eq!(next(&socket).await, Heard::Opened);
        server.send_text(&"x".repeat(64 * 1024 + 1));
        let closed = next(&socket).await;
        assert!(
            matches!(&closed, Heard::Closed { why, .. } if why.contains("64 KiB")),
            "{closed:?}"
        );
        until(&server, |state| state.closes == [1009]).await;
    });
}

#[test]
fn a_refused_credential_or_subprotocol_is_misconfigured() {
    let server = Server::start();
    server.refuse(Some(401));
    let socket = driver(&server.address(), false, None);
    let protocol = Settings::new(
        &server.address(),
        false,
        Security::Roots,
        None,
        Some("hub.v1".into()),
    )
    .expect("settings");
    let asks = WebSocket::new(
        "hall_hub",
        protocol,
        Rc::new(NativeTransport) as Rc<dyn Transport>,
        Arc::new(SocketStates::default()),
    )
    .with_timing(Timing {
        ping_ms: 30_000,
        silence_ms: 90_000,
        first_wait_ms: 50,
        longest_wait_ms: 200,
    });
    Runtime::new().expect("runtime").block_on(async {
        let refused = next(&socket).await;
        assert!(
            matches!(&refused, Heard::Closed { misconfigured: true, why } if why.contains("401")),
            "{refused:?}"
        );
        server.refuse(None);
        let refused = next(&asks).await;
        assert!(
            matches!(&refused, Heard::Closed { misconfigured: true, why } if why.contains("hub.v1")),
            "{refused:?}"
        );
        server.agree_to("hub.v1");
        assert_eq!(next(&asks).await, Heard::Opened);
    });
}

#[test]
fn an_address_off_the_network_the_connection_says_is_refused_before_connecting() {
    // A public address with `private_network: true`, and a private one
    // without it: neither is connected to.
    let public = driver("ws://8.8.8.8:9/events", true, None);
    let private = Settings::new(
        "wss://10.20.30.40:9/events",
        false,
        Security::Roots,
        None,
        None,
    )
    .map(|settings| {
        WebSocket::new(
            "hall_hub",
            settings,
            Rc::new(NativeTransport) as Rc<dyn Transport>,
            Arc::new(SocketStates::default()),
        )
    })
    .expect("settings");
    Runtime::new().expect("runtime").block_on(async {
        let refused = next(&public).await;
        assert!(
            matches!(&refused, Heard::Closed { misconfigured: true, why } if why.contains("isn't on a private network")),
            "{refused:?}"
        );
        let refused = next(&private).await;
        assert!(
            matches!(&refused, Heard::Closed { misconfigured: true, why } if why.contains("is on a private network")),
            "{refused:?}"
        );
    });
}
