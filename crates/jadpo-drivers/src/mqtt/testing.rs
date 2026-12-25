//! An in-process MQTT broker on a port of this machine, for the driver's
//! tests and the runtime's (chunk WS5): it speaks MQTT 5 and 3.1.1, or
//! only 3.1.1, on threads of its own; keeps each client id's session, its
//! subscriptions and what it hasn't acknowledged, which it sends again
//! marked as a repeat when the client reconnects; keeps each topic's
//! retained message and sends it to a new subscription as the client's
//! retain handling asks; and keeps what the client published. A test
//! publishes to it, drops the connection, loses acknowledgements, refuses
//! a connection or a publish, and reads what it kept. A run may also name
//! a real broker in [`MQTT_URL_VARIABLE`], which [`real`] reads.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use super::wire;

/// The variable naming a real broker the tests also run against, an
/// `mqtt://host:port` address with no credential.
pub const MQTT_URL_VARIABLE: &str = "JADPO_TEST_MQTT_URL";

/// The real broker [`MQTT_URL_VARIABLE`] names; `None`, after a
/// `skipped:` line, when the run names none.
pub fn real() -> Option<String> {
    match std::env::var(MQTT_URL_VARIABLE) {
        Ok(url) if !url.trim().is_empty() => Some(url.trim().to_string()),
        _ => {
            println!(
                "skipped: no real MQTT broker: {MQTT_URL_VARIABLE} is unset; the in-process broker ran instead"
            );
            None
        }
    }
}

/// A message the client published to the broker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Received {
    pub topic: String,
    pub payload: Vec<u8>,
    pub qos: u8,
    pub retain: bool,
    /// The protocol level it was published at.
    pub level: u8,
    /// Its MQTT 5 user properties and message expiry, in seconds.
    pub user: Vec<(String, String)>,
    pub expiry: Option<u32>,
}

/// A message waiting for a client's acknowledgement.
#[derive(Clone, Debug)]
struct Unacked {
    packet_id: u16,
    topic: String,
    payload: Vec<u8>,
    qos: u8,
    retain: bool,
}

/// What the broker keeps of a client id's session.
#[derive(Clone, Debug, Default)]
pub struct Session {
    /// Each filter subscribed to, with its quality of service.
    pub subscriptions: Vec<(String, u8)>,
    unacked: Vec<Unacked>,
    /// Messages for it while it is away.
    queued: VecDeque<Unacked>,
    next_id: u16,
}

/// What the broker has seen and is asked to do.
#[derive(Debug, Default)]
pub struct State {
    /// Each connection the broker accepted, by the protocol level it
    /// spoke.
    pub connections: Vec<u8>,
    /// Each SUBSCRIBE's filters, in order.
    pub subscribes: Vec<Vec<String>>,
    /// Each UNSUBSCRIBE's filters.
    pub unsubscribes: Vec<Vec<String>>,
    /// Each PUBACK or PUBREC the client sent, by packet id.
    pub acks: Vec<u16>,
    /// What the client published.
    pub received: Vec<Received>,
    /// Each session, by client id.
    pub sessions: HashMap<String, Session>,
    /// Each topic's retained message.
    pub retained: BTreeMap<String, Vec<u8>>,
    /// Whether it speaks only 3.1.1.
    pub only_311: bool,
    /// The reason code it refuses each connection with, while set.
    pub refuse: Option<u8>,
    /// The reason code it answers each publish with.
    pub publish_code: u8,
    /// How many of the client's next acknowledgements it loses.
    pub lose_acks: usize,
    /// Whether to drop the open connection at once.
    drop_now: bool,
    /// Packets to write to the open connection.
    outgoing: VecDeque<Vec<u8>>,
    /// The open connection's client id and level.
    open: Option<(String, u8)>,
}

/// The broker.
#[derive(Debug, Clone)]
pub struct Server {
    port: u16,
    state: Arc<Mutex<State>>,
}

impl Server {
    /// Listens on a free port of this machine.
    pub fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("address").port();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = Arc::clone(&state);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let state = Arc::clone(&shared);
                thread::spawn(move || serve(stream, &state));
            }
        });
        Server { port, state }
    }

    /// Its address, `mqtt://127.0.0.1:<port>`.
    pub fn address(&self) -> String {
        format!("mqtt://127.0.0.1:{}", self.port)
    }

    /// Reads its state.
    pub fn with<T>(&self, read: impl FnOnce(&mut State) -> T) -> T {
        read(&mut self.state.lock().expect("state"))
    }

    /// Publishes `payload` to `topic` at `qos`, keeping it as the topic's
    /// retained message when `retain`: sent to each session subscribed,
    /// now or once it reconnects.
    pub fn publish(&self, topic: &str, payload: &[u8], qos: u8, retain: bool) {
        self.with(|state| {
            if retain {
                if payload.is_empty() {
                    state.retained.remove(topic);
                } else {
                    state.retained.insert(topic.to_string(), payload.to_vec());
                }
            }
            let open = state.open.clone();
            let mut writes = Vec::new();
            for (client, session) in &mut state.sessions {
                let Some(granted) = session
                    .subscriptions
                    .iter()
                    .filter(|(filter, _)| matches(filter, topic))
                    .map(|(_, qos)| *qos)
                    .max()
                else {
                    continue;
                };
                let qos = qos.min(granted);
                let id = if qos > 0 { next_id(session) } else { 0 };
                let message = Unacked {
                    packet_id: id,
                    topic: topic.to_string(),
                    payload: payload.to_vec(),
                    qos,
                    retain: false,
                };
                match &open {
                    Some((connected, level)) if connected == client => {
                        writes.push(publish_bytes(&message, false, *level));
                        if qos > 0 {
                            session.unacked.push(message);
                        }
                    }
                    _ if qos > 0 => session.queued.push_back(message),
                    _ => {}
                }
            }
            state.outgoing.extend(writes);
        });
    }

    /// Drops the open connection with no DISCONNECT.
    pub fn drop_connection(&self) {
        self.with(|state| state.drop_now = true);
    }

    /// Sends the open connection a DISCONNECT with `code`, then drops it.
    pub fn disconnect(&self, code: u8) {
        self.with(|state| {
            state
                .outgoing
                .push_back(wire::packet(wire::DISCONNECT, 0, &[code, 0]));
            state.drop_now = true;
        });
    }

    /// Forgets every session, as a broker restarted without them does.
    pub fn forget_sessions(&self) {
        self.with(|state| state.sessions.clear());
    }
}

fn next_id(session: &mut Session) -> u16 {
    session.next_id = session.next_id.wrapping_add(1).max(1);
    session.next_id
}

/// Whether `filter` matches `topic`, as MQTT says.
pub fn matches(filter: &str, topic: &str) -> bool {
    let filter: Vec<&str> = filter.split('/').collect();
    let topic: Vec<&str> = topic.split('/').collect();
    if topic.first().is_some_and(|level| level.starts_with('$'))
        && filter
            .first()
            .is_some_and(|level| *level == "+" || *level == "#")
    {
        return false;
    }
    for (at, level) in filter.iter().enumerate() {
        match *level {
            "#" => return true,
            "+" if at < topic.len() => {}
            exact if topic.get(at) == Some(&exact) => {}
            _ => return false,
        }
    }
    filter.len() == topic.len()
}

fn publish_bytes(message: &Unacked, dup: bool, level: u8) -> Vec<u8> {
    wire::publish_packet(
        &wire::Publish {
            topic: message.topic.clone(),
            qos: message.qos,
            dup,
            retain: message.retain,
            packet_id: message.packet_id,
            payload: message.payload.clone(),
        },
        level,
        &[],
        None,
    )
}

/// One whole packet at the start of `buffer`: its kind, flags, body and
/// length.
fn whole(buffer: &[u8]) -> Option<(u8, u8, Vec<u8>, usize)> {
    let header = wire::header(buffer).ok()??;
    let end = header.took + header.length;
    let body = buffer.get(header.took..end)?.to_vec();
    Some((header.kind, header.flags, body, end))
}

/// User properties and message expiry of a PUBLISH's MQTT 5 properties.
fn publish_properties(body: &[u8], qos: u8) -> (Vec<(String, String)>, Option<u32>) {
    let mut fields = wire::Fields::new(body);
    let _ = fields.string();
    if qos > 0 {
        let _ = fields.u16();
    }
    let Ok(length) = fields.varint() else {
        return (Vec::new(), None);
    };
    let mut user = Vec::new();
    let mut expiry = None;
    let mut read = 0;
    while read < length {
        let Ok(id) = fields.byte() else { break };
        read += 1;
        match id {
            wire::MESSAGE_EXPIRY => {
                expiry = fields.u32().ok();
                read += 4;
            }
            wire::USER_PROPERTY => {
                let name = fields.string().unwrap_or_default();
                let value = fields.string().unwrap_or_default();
                read += 4 + name.len() + value.len();
                user.push((name, value));
            }
            _ => break,
        }
    }
    (user, expiry)
}

fn serve(mut stream: TcpStream, state: &Arc<Mutex<State>>) {
    stream
        .set_read_timeout(Some(Duration::from_millis(10)))
        .expect("timeout");
    let mut buffer = Vec::new();
    // CONNECT first.
    let (body, used) = loop {
        if let Some((kind, _, body, used)) = whole(&buffer) {
            if kind != wire::CONNECT {
                return;
            }
            break (body, used);
        }
        let mut chunk = [0u8; 4096];
        match stream.read(&mut chunk) {
            Ok(0) => return,
            Ok(got) => buffer.extend_from_slice(&chunk[..got]),
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
    };
    buffer.drain(..used);
    let mut fields = wire::Fields::new(&body);
    let _ = fields.string();
    let level = fields.byte().unwrap_or(0);
    let flags = fields.byte().unwrap_or(0);
    let _ = fields.u16();
    if level == wire::V5 {
        let _ = fields.properties();
    }
    let client = fields.string().unwrap_or_default();
    let clean = flags & 0x02 != 0;
    let (refuse, only_311) = {
        let state = state.lock().expect("state");
        (state.refuse, state.only_311)
    };
    if level == wire::V5 && only_311 {
        let _ = stream.write_all(&wire::packet(wire::CONNACK, 0, &[0x00, 0x01]));
        return;
    }
    if let Some(code) = refuse {
        let body = if level == wire::V5 {
            vec![0x00, code, 0x00]
        } else {
            vec![0x00, code]
        };
        let _ = stream.write_all(&wire::packet(wire::CONNACK, 0, &body));
        return;
    }
    // The session, kept or new; what it hadn't acknowledged sent again,
    // marked as a repeat, then what came while it was away.
    let (present, resend) = {
        let mut state = state.lock().expect("state");
        if clean {
            state.sessions.remove(&client);
        }
        let present = state.sessions.contains_key(&client);
        let session = state.sessions.entry(client.clone()).or_default();
        let mut resend: Vec<Vec<u8>> = session
            .unacked
            .iter()
            .map(|message| publish_bytes(message, true, level))
            .collect();
        while let Some(message) = session.queued.pop_front() {
            resend.push(publish_bytes(&message, false, level));
            session.unacked.push(message);
        }
        state.connections.push(level);
        state.open = Some((client.clone(), level));
        state.drop_now = false;
        state.outgoing.clear();
        (present, resend)
    };
    let connack = if level == wire::V5 {
        vec![u8::from(present), 0x00, 0x00]
    } else {
        vec![u8::from(present), 0x00]
    };
    if stream
        .write_all(&wire::packet(wire::CONNACK, 0, &connack))
        .is_err()
    {
        return;
    }
    for bytes in resend {
        if stream.write_all(&bytes).is_err() {
            return;
        }
    }
    let close = |state: &Arc<Mutex<State>>| {
        let mut state = state.lock().expect("state");
        if state.open.as_ref().is_some_and(|(open, _)| *open == client) {
            state.open = None;
        }
    };
    loop {
        let (outgoing, drop_now) = {
            let mut state = state.lock().expect("state");
            let outgoing: Vec<Vec<u8>> = state.outgoing.drain(..).collect();
            (outgoing, std::mem::take(&mut state.drop_now))
        };
        for bytes in outgoing {
            if stream.write_all(&bytes).is_err() {
                close(state);
                return;
            }
        }
        if drop_now {
            let _ = stream.shutdown(std::net::Shutdown::Both);
            close(state);
            return;
        }
        let mut chunk = [0u8; 4096];
        match stream.read(&mut chunk) {
            Ok(0) => {
                close(state);
                return;
            }
            Ok(got) => buffer.extend_from_slice(&chunk[..got]),
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => {
                close(state);
                return;
            }
        }
        while let Some((kind, flags, body, used)) = whole(&buffer) {
            buffer.drain(..used);
            let mut replies: Vec<Vec<u8>> = Vec::new();
            let mut disconnected = false;
            {
                let mut state = state.lock().expect("state");
                match kind {
                    wire::PUBLISH => {
                        let publish = wire::publish(flags, &body, level).expect("a PUBLISH");
                        let (user, expiry) = if level == wire::V5 {
                            publish_properties(&body, publish.qos)
                        } else {
                            (Vec::new(), None)
                        };
                        let code = state.publish_code;
                        if code < 0x80 {
                            state.received.push(Received {
                                topic: publish.topic.clone(),
                                payload: publish.payload.clone(),
                                qos: publish.qos,
                                retain: publish.retain,
                                level,
                                user,
                                expiry,
                            });
                        }
                        let answer = |kind: u8| {
                            if level == wire::V5 && code != 0 {
                                let mut body = publish.packet_id.to_be_bytes().to_vec();
                                body.push(code);
                                wire::packet(kind, 0, &body)
                            } else {
                                wire::ack(kind, publish.packet_id)
                            }
                        };
                        match publish.qos {
                            1 => replies.push(answer(wire::PUBACK)),
                            2 => replies.push(answer(wire::PUBREC)),
                            _ => {}
                        }
                    }
                    wire::PUBREL => {
                        let (id, _) = wire::acked(&body).expect("a PUBREL");
                        replies.push(wire::ack(wire::PUBCOMP, id));
                    }
                    wire::PUBACK | wire::PUBREC => {
                        let (id, _) = wire::acked(&body).expect("an acknowledgement");
                        if state.lose_acks > 0 {
                            state.lose_acks -= 1;
                        } else {
                            state.acks.push(id);
                            if let Some(session) = state.sessions.get_mut(&client) {
                                session.unacked.retain(|message| message.packet_id != id);
                            }
                            if kind == wire::PUBREC {
                                let mut body = id.to_be_bytes().to_vec();
                                if level == wire::V5 {
                                    body.push(0);
                                }
                                replies.push(wire::packet(wire::PUBREL, 0x02, &body));
                            }
                        }
                    }
                    wire::PUBCOMP => {}
                    wire::SUBSCRIBE => {
                        let mut fields = wire::Fields::new(&body);
                        let id = fields.u16().expect("an id");
                        if level == wire::V5 {
                            let _ = fields.properties();
                        }
                        let mut filters = Vec::new();
                        let mut codes = Vec::new();
                        let mut retained = Vec::new();
                        while !fields.is_empty() {
                            let filter = fields.string().expect("a filter");
                            let options = fields.byte().expect("options");
                            let qos = options & 0x03;
                            let handling = if level == wire::V5 {
                                (options >> 4) & 0x03
                            } else {
                                0
                            };
                            let session = state.sessions.entry(client.clone()).or_default();
                            let existed = session
                                .subscriptions
                                .iter()
                                .any(|(known, _)| *known == filter);
                            session.subscriptions.retain(|(known, _)| *known != filter);
                            session.subscriptions.push((filter.clone(), qos));
                            let send = match handling {
                                0 => true,
                                1 => !existed,
                                _ => false,
                            };
                            if send {
                                retained.push((filter.clone(), qos));
                            }
                            filters.push(filter);
                            codes.push(qos);
                        }
                        state.subscribes.push(filters);
                        let mut reply = id.to_be_bytes().to_vec();
                        if level == wire::V5 {
                            reply.push(0);
                        }
                        reply.extend(codes);
                        replies.push(wire::packet(wire::SUBACK, 0, &reply));
                        let kept: Vec<(String, Vec<u8>)> = state
                            .retained
                            .iter()
                            .map(|(topic, payload)| (topic.clone(), payload.clone()))
                            .collect();
                        for (filter, qos) in retained {
                            for (topic, payload) in
                                kept.iter().filter(|(topic, _)| matches(&filter, topic))
                            {
                                let session = state.sessions.entry(client.clone()).or_default();
                                let id = if qos > 0 { next_id(session) } else { 0 };
                                let message = Unacked {
                                    packet_id: id,
                                    topic: topic.clone(),
                                    payload: payload.clone(),
                                    qos,
                                    retain: true,
                                };
                                replies.push(publish_bytes(&message, false, level));
                                if qos > 0 {
                                    session.unacked.push(message);
                                }
                            }
                        }
                    }
                    wire::UNSUBSCRIBE => {
                        let mut fields = wire::Fields::new(&body);
                        let id = fields.u16().expect("an id");
                        if level == wire::V5 {
                            let _ = fields.properties();
                        }
                        let mut filters = Vec::new();
                        while !fields.is_empty() {
                            filters.push(fields.string().expect("a filter"));
                        }
                        if let Some(session) = state.sessions.get_mut(&client) {
                            session
                                .subscriptions
                                .retain(|(known, _)| !filters.contains(known));
                        }
                        let mut reply = id.to_be_bytes().to_vec();
                        if level == wire::V5 {
                            reply.push(0);
                            reply.extend(filters.iter().map(|_| 0u8));
                        }
                        state.unsubscribes.push(filters);
                        replies.push(wire::packet(wire::UNSUBACK, 0, &reply));
                    }
                    wire::PINGREQ => replies.push(wire::packet(wire::PINGRESP, 0, &[])),
                    wire::DISCONNECT => disconnected = true,
                    _ => {}
                }
            }
            if disconnected {
                close(state);
                return;
            }
            for bytes in replies {
                if stream.write_all(&bytes).is_err() {
                    close(state);
                    return;
                }
            }
        }
    }
}
