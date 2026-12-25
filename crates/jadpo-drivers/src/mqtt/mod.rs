//! The MQTT driver (area 11, "The MQTT driver" and "How the MQTT driver
//! holds its session"; chunk WS5): a client's session with a broker over
//! the host's [`Transport`], speaking MQTT 5 and falling back to 3.1.1.
//!
//! - **The address** is checked before anything connects, as a socket's
//!   is: this machine's addresses and, with `private_network: true`,
//!   private ones, otherwise public ones, never a link-local one.
//! - **TLS** for an `mqtts://` address, checked against the host's roots
//!   or the connection's `authority:`; `mqtt://` has none.
//! - **Connecting**: CONNECT with the connection's client id, never a
//!   clean start, so the broker keeps the session; on MQTT 5 an hour's
//!   session expiry, a Receive Maximum of 10 and a Maximum Packet Size of
//!   1 MiB. A broker that answers in 3.1.1, or says MQTT 5 isn't
//!   supported, is spoken to in 3.1.1 from then on, unless `version:`
//!   pins MQTT 5. A refused credential or client id, a certificate that
//!   doesn't check, a refused subscription and a session another client
//!   took over are `misconfigured`, retried at the longest wait.
//! - **Staying open**: a PINGREQ each keep-alive, 30 seconds or what the
//!   broker asks, and the connection closed after three keep-alives with
//!   nothing from the broker; one that closes, or can't be opened, is
//!   opened again after a wait from one second doubling to a minute, at a
//!   random point within it.
//! - **Publishing** writes each delivery as one PUBLISH to the topic its
//!   event's fields fill, and ends once the broker acknowledges it at
//!   QoS 1 or 2, or once it is written at QoS 0. Only the worker that
//!   holds the session writes; every other worker's driver says it is
//!   elsewhere ([`Capability::elsewhere`]).
//!
//! What it hears goes to the runtime ([`jadpo_runtime::brokers`]), which
//! acknowledges each message once its event is kept. No credential is
//! ever logged or written into why a connection closed.

pub mod wire;

#[cfg(feature = "mqtt-testing")]
pub mod testing;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt;
use std::io;
use std::net::IpAddr;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use jadpo_runtime::LocalFuture;
use jadpo_runtime::brokers::{Broker, Heard, Message, Subscription};
use jadpo_runtime::capability::{Answer, Call, Capability};
use jadpo_runtime::publishing::Published;
use jadpo_std::MqttVersion;
use jadpo_std::mqtt::{BrokerAddress, Level, TopicEvent, TopicPlan};
use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf};

use crate::transport::{Endpoint, Stream, Transport, Trust, within};
use wire::Broken;

/// How long one try at opening the connection may take, from looking up
/// its host to the broker's CONNACK.
pub const OPEN_MS: u64 = 10_000;

/// How long the broker has to acknowledge a subscription or a message.
pub const ACK_MS: u64 = 30_000;

/// What a delivery whose topic or payload can't be published fails as.
pub const REFUSED: &str = "refused";

/// How the connection is secured.
#[derive(Clone, PartialEq, Eq)]
pub enum Security {
    /// TLS checked against the host's roots.
    Roots,
    /// TLS checked against these authorities only, each in DER.
    Authorities(Vec<Vec<u8>>),
    /// `tls: false`: none.
    Plain,
}

impl fmt::Debug for Security {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Security::Roots => "Roots",
            Security::Authorities(_) => "Authorities",
            Security::Plain => "Plain",
        })
    }
}

/// What a connection's driver is built from.
#[derive(Clone, PartialEq, Eq)]
pub struct Settings {
    address: BrokerAddress,
    private_network: bool,
    security: Security,
    client_id: String,
    username: Option<String>,
    /// Never logged.
    password: Option<String>,
    version: Option<MqttVersion>,
    publishing: Vec<TopicPlan>,
}

/// Its address, how it is secured, its client id and version, never its
/// credential.
impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Settings")
            .field("host", &self.address.host)
            .field("port", &self.address.port)
            .field("private_network", &self.private_network)
            .field("security", &self.security)
            .field("client_id", &self.client_id)
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl Settings {
    /// The settings for a session with the broker at `address`, or why
    /// they don't make one, never a secret.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        address: &str,
        private_network: bool,
        security: Security,
        client_id: &str,
        credential: Option<(String, String)>,
        version: Option<MqttVersion>,
        publishing: Vec<TopicPlan>,
    ) -> Result<Settings, String> {
        let address = jadpo_std::mqtt::address(address)?;
        if !jadpo_std::mqtt::client_id_ok(client_id) {
            return Err("its client id isn't one a broker takes".to_string());
        }
        match (&security, address.secure) {
            (Security::Plain, true) => {
                return Err("its `mqtts://` address goes without TLS".to_string());
            }
            (Security::Plain, false) if !private_network => {
                return Err("`tls: false` needs `private_network: true`".to_string());
            }
            (Security::Roots | Security::Authorities(_), false)
                if !jadpo_std::kafka::this_machine(&address.host) =>
            {
                return Err(
                    "an `mqtt://` address to another machine needs `tls: false`".to_string()
                );
            }
            _ => {}
        }
        let (username, password) = match credential {
            Some((username, password)) => (Some(username), Some(password)),
            None => (None, None),
        };
        Ok(Settings {
            address,
            private_network,
            security,
            client_id: client_id.to_string(),
            username,
            password,
            version,
            publishing,
        })
    }
}

/// How long the driver waits: the pages' times, shorter in its own tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub keep_alive_seconds: u16,
    pub first_wait_ms: u64,
    pub longest_wait_ms: u64,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            keep_alive_seconds: jadpo_std::mqtt::KEEP_ALIVE_SECONDS,
            first_wait_ms: jadpo_std::mqtt::FIRST_WAIT_MS,
            longest_wait_ms: jadpo_std::mqtt::LONGEST_WAIT_MS,
        }
    }
}

/// Whether each connection's session is open, shared by every worker of a
/// server, so each one's `/health/ready` says so.
#[derive(Debug, Default)]
pub struct BrokerStates(Mutex<BTreeMap<String, bool>>);

impl BrokerStates {
    fn set(&self, connection: &str, open: bool) {
        if let Ok(mut states) = self.0.lock() {
            states.insert(connection.to_string(), open);
        }
    }

    fn open(&self, connection: &str) -> bool {
        self.0
            .lock()
            .is_ok_and(|states| states.get(connection).copied().unwrap_or(false))
    }
}

/// Why a try at opening the connection failed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Failed {
    why: String,
    misconfigured: bool,
    /// The broker speaks only 3.1.1: try again at once in it.
    older: bool,
}

impl Failed {
    fn unavailable(why: impl Into<String>) -> Failed {
        Failed {
            why: why.into(),
            misconfigured: false,
            older: false,
        }
    }

    fn misconfigured(why: impl Into<String>) -> Failed {
        Failed {
            why: why.into(),
            misconfigured: true,
            older: false,
        }
    }
}

/// Whether `ip` may be reached: this machine either way; then private
/// addresses only, or public ones only; never a link-local one.
fn reachable(ip: IpAddr, private_network: bool) -> bool {
    if jadpo_std::websocket::this_machine(ip) {
        return true;
    }
    if private_network {
        jadpo_std::websocket::private(ip)
    } else {
        jadpo_runtime::public_address(ip)
    }
}

/// An open connection: its halves, each behind a lock, so a ping, an
/// acknowledgement and a delivery's PUBLISH never interleave.
struct Open {
    reader: tokio::sync::Mutex<Reader>,
    writer: tokio::sync::Mutex<WriteHalf<Box<dyn Stream>>>,
    /// The protocol level spoken: 5 or 4.
    level: u8,
    /// The most a packet to the broker may be, as it said.
    broker_max: u32,
    keep_alive_ms: u64,
}

struct Reader {
    half: ReadHalf<Box<dyn Stream>>,
    /// What has been read and not yet made a packet.
    buffer: Vec<u8>,
    /// Bytes of a packet too large to keep still to be read past.
    skipping: usize,
}

/// One packet read.
enum Packet {
    Whole {
        kind: u8,
        flags: u8,
        body: Vec<u8>,
    },
    /// A PUBLISH over the most a packet may be: its topic, size, quality
    /// of service and packet id, read past.
    Skipped {
        topic: String,
        size: usize,
        qos: u8,
        packet_id: u16,
    },
}

/// Why reading ended.
enum Ended {
    Broken(Broken),
    Lost,
}

/// One connection's session, on one worker.
pub struct Mqtt {
    connection: String,
    settings: Settings,
    transport: Rc<dyn Transport>,
    states: Arc<BrokerStates>,
    timing: Timing,
    /// Whether this worker holds the session.
    holding: Cell<bool>,
    open: RefCell<Option<Rc<Open>>>,
    /// The protocol level the broker was last found to speak.
    level: Cell<u8>,
    wait: Cell<u64>,
    next_try: Cell<i64>,
    heard_at: Cell<i64>,
    last_sent: Cell<i64>,
    /// What was heard while a subscription waited for its answer.
    pending: RefCell<VecDeque<Heard>>,
    /// Each packet id waiting for the broker's answer, with where its
    /// reason code goes.
    waiting: RefCell<HashMap<u16, tokio::sync::oneshot::Sender<u8>>>,
    next_id: Cell<u16>,
}

impl fmt::Debug for Mqtt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mqtt")
            .field("connection", &self.connection)
            .field("settings", &self.settings)
            .field("holding", &self.holding.get())
            .finish_non_exhaustive()
    }
}

impl Mqtt {
    /// `connection`'s session, over `transport`, its state shared through
    /// `states` with the server's other workers.
    pub fn new(
        connection: &str,
        settings: Settings,
        transport: Rc<dyn Transport>,
        states: Arc<BrokerStates>,
    ) -> Mqtt {
        let timing = Timing::default();
        let level = match settings.version {
            Some(MqttVersion::V311) => wire::V311,
            _ => wire::V5,
        };
        Mqtt {
            connection: connection.to_string(),
            settings,
            transport,
            states,
            timing,
            holding: Cell::new(false),
            open: RefCell::new(None),
            level: Cell::new(level),
            wait: Cell::new(timing.first_wait_ms),
            next_try: Cell::new(0),
            heard_at: Cell::new(0),
            last_sent: Cell::new(0),
            pending: RefCell::new(VecDeque::new()),
            waiting: RefCell::new(HashMap::new()),
            next_id: Cell::new(0),
        }
    }

    /// With `timing` in place of the pages' times: the driver's own
    /// tests.
    pub fn with_timing(mut self, timing: Timing) -> Mqtt {
        self.wait.set(timing.first_wait_ms);
        self.timing = timing;
        self
    }

    /// The version it speaks now.
    pub fn version(&self) -> MqttVersion {
        if self.level.get() == wire::V311 {
            MqttVersion::V311
        } else {
            MqttVersion::V5
        }
    }

    fn now(&self) -> i64 {
        self.transport.now_ms().unwrap_or(0)
    }

    /// The next packet id not waiting for an answer.
    fn packet_id(&self) -> u16 {
        loop {
            let next = self.next_id.get().wrapping_add(1).max(1);
            self.next_id.set(next);
            if !self.waiting.borrow().contains_key(&next) {
                return next;
            }
        }
    }

    async fn write(&self, open: &Open, bytes: &[u8]) -> io::Result<()> {
        let mut writer = open.writer.lock().await;
        writer.write_all(bytes).await?;
        writer.flush().await?;
        self.last_sent.set(self.now());
        Ok(())
    }

    /// Forgets the connection, sending DISCONNECT when `disconnecting`, and
    /// sets when it may be opened again: after a random point within the
    /// wait, the longest when it was refused.
    fn closed(&self, disconnecting: bool, misconfigured: bool) {
        if let Some(open) = self.open.borrow_mut().take()
            && disconnecting
        {
            let bytes = wire::packet(wire::DISCONNECT, 0, &[]);
            self.transport.spawn(Box::pin(async move {
                let mut writer = open.writer.lock().await;
                let _ = writer.write_all(&bytes).await;
                let _ = writer.flush().await;
                let _ = writer.shutdown().await;
            }));
        }
        // Each delivery waiting for its answer is tried again; what came in
        // at QoS 0 and wasn't kept is lost, as QoS 0 allows.
        self.waiting.borrow_mut().clear();
        self.pending.borrow_mut().clear();
        self.states.set(&self.connection, false);
        let wait = if misconfigured {
            self.timing.longest_wait_ms
        } else {
            self.wait.get()
        };
        let mut drawn = [0u8; 8];
        let jitter = if self.transport.random(&mut drawn) {
            u64::from_le_bytes(drawn) % wait.saturating_add(1)
        } else {
            wait
        };
        self.next_try.set(
            self.now()
                .saturating_add(i64::try_from(jitter).unwrap_or(i64::MAX)),
        );
        self.wait
            .set(wait.saturating_mul(2).min(self.timing.longest_wait_ms));
    }

    /// The addresses its host is at that it may reach.
    async fn addresses(&self) -> Result<Vec<IpAddr>, Failed> {
        let host = self
            .settings
            .address
            .host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string();
        let found: Vec<IpAddr> = match host.parse::<IpAddr>() {
            Ok(ip) => vec![ip],
            Err(_) => self
                .transport
                .resolve(&host, self.settings.address.port)
                .await
                .map_err(|_| Failed::unavailable(format!("`{host}` couldn't be looked up")))?,
        };
        let allowed: Vec<IpAddr> = found
            .iter()
            .copied()
            .filter(|ip| reachable(*ip, self.settings.private_network))
            .collect();
        if allowed.is_empty() {
            return Err(Failed::misconfigured(if self.settings.private_network {
                format!(
                    "`{host}` isn't on a private network, and `private_network: true` reaches only private addresses"
                )
            } else {
                format!(
                    "`{host}` is on a private network, which only a connection with `private_network: true` reaches"
                )
            }));
        }
        Ok(allowed)
    }

    /// One try at opening the connection, at protocol level `level`.
    async fn connect(&self, level: u8) -> Result<(Open, bool), Failed> {
        let addresses = self.addresses().await?;
        let port = self.settings.address.port;
        let mut stream = None;
        for ip in addresses {
            let endpoint = Endpoint::Tcp {
                host: ip.to_string(),
                port,
            };
            if let Ok(opened) = self.transport.connect(&endpoint).await {
                stream = Some(opened);
                break;
            }
        }
        let Some(stream) = stream else {
            return Err(Failed::unavailable("no address of it could be reached"));
        };
        let host = self
            .settings
            .address
            .host
            .trim_start_matches('[')
            .trim_end_matches(']');
        let stream = if self.settings.address.secure {
            let trust = match &self.settings.security {
                Security::Authorities(authorities) => Trust::Authorities(authorities),
                _ => Trust::Roots,
            };
            match self.transport.upgrade(stream, host, trust).await {
                Ok(secure) => secure,
                Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                    return Err(Failed::misconfigured("its certificate doesn't check"));
                }
                Err(_) => return Err(Failed::unavailable("TLS couldn't be set up")),
            }
        } else {
            stream
        };
        let (half, mut writer) = tokio::io::split(stream);
        let opening = wire::connect(&wire::Connect {
            level,
            client_id: &self.settings.client_id,
            username: self.settings.username.as_deref(),
            password: self.settings.password.as_deref(),
            keep_alive: self.timing.keep_alive_seconds,
            session_expiry: jadpo_std::mqtt::SESSION_EXPIRY_SECONDS,
            receive_maximum: jadpo_std::mqtt::RECEIVE_MAXIMUM,
            maximum_packet: jadpo_std::mqtt::MAXIMUM_PACKET,
        });
        if writer.write_all(&opening).await.is_err() || writer.flush().await.is_err() {
            return Err(Failed::unavailable("the connection was lost"));
        }
        let mut reader = Reader {
            half,
            buffer: Vec::new(),
            skipping: 0,
        };
        let answer = match Mqtt::packet(&mut reader).await {
            Ok(Packet::Whole {
                kind: wire::CONNACK,
                body,
                ..
            }) => wire::connack(&body, level).map_err(|broken| {
                Failed::unavailable(format!("its CONNACK doesn't read: {}", broken.0))
            })?,
            Ok(_) => return Err(Failed::unavailable("it didn't answer with a CONNACK")),
            // A 3.1.1 broker may close a connection that asked for MQTT 5.
            Err(_) if level == wire::V5 && self.settings.version.is_none() => {
                return Err(Failed {
                    why: "it closed the connection that asked for MQTT 5".into(),
                    misconfigured: false,
                    older: true,
                });
            }
            Err(_) => return Err(Failed::unavailable("the connection was lost")),
        };
        if answer.code != 0 {
            let older =
                level == wire::V5 && (answer.short && answer.code == 1 || answer.code == 0x84);
            if older {
                if self.settings.version == Some(MqttVersion::V5) {
                    return Err(Failed::misconfigured(
                        "it doesn't speak MQTT 5, which `version: MqttVersion.v5` pins",
                    ));
                }
                return Err(Failed {
                    why: "it speaks MQTT 3.1.1".into(),
                    misconfigured: false,
                    older: true,
                });
            }
            return Err(refused(answer.code, level == wire::V5 && !answer.short));
        }
        let keep_alive = answer.keep_alive.unwrap_or(self.timing.keep_alive_seconds);
        Ok((
            Open {
                reader: tokio::sync::Mutex::new(reader),
                writer: tokio::sync::Mutex::new(writer),
                level,
                broker_max: answer.maximum_packet.unwrap_or(u32::MAX),
                keep_alive_ms: u64::from(keep_alive.max(1)) * 1000,
            },
            answer.session_present,
        ))
    }

    /// The next whole packet `reader` reads, or one too large to keep read
    /// past.
    async fn packet(reader: &mut Reader) -> Result<Packet, Ended> {
        loop {
            if reader.skipping > 0 {
                let dropped = reader.skipping.min(reader.buffer.len());
                reader.buffer.drain(..dropped);
                reader.skipping -= dropped;
            }
            if reader.skipping == 0 {
                match wire::header(&reader.buffer) {
                    Ok(Some(header)) => {
                        let whole = header.took + header.length;
                        if header.length > jadpo_std::mqtt::MAXIMUM_PACKET as usize {
                            // Enough to read its topic and packet id.
                            let topic = reader.buffer.get(header.took..).and_then(wire::topic_of);
                            if let Some(topic) = topic {
                                let qos = (header.flags >> 1) & 0x03;
                                let at = header.took + 2 + topic.len();
                                let packet_id = match reader.buffer.get(at..at + 2) {
                                    Some([high, low]) if qos > 0 => {
                                        u16::from_be_bytes([*high, *low])
                                    }
                                    None if qos > 0 => 0,
                                    _ => 0,
                                };
                                if qos == 0 || packet_id != 0 {
                                    reader.skipping = whole;
                                    return Ok(Packet::Skipped {
                                        topic,
                                        size: header.length,
                                        qos,
                                        packet_id,
                                    });
                                }
                            }
                        } else if let Some(body) = reader.buffer.get(header.took..whole) {
                            let body = body.to_vec();
                            reader.buffer.drain(..whole);
                            return Ok(Packet::Whole {
                                kind: header.kind,
                                flags: header.flags,
                                body,
                            });
                        }
                    }
                    Ok(None) => {}
                    Err(broken) => return Err(Ended::Broken(broken)),
                }
            }
            let mut chunk = [0u8; 8192];
            match reader.half.read(&mut chunk).await {
                Ok(0) | Err(_) => return Err(Ended::Lost),
                Ok(got) => reader.buffer.extend(chunk.iter().take(got)),
            }
        }
    }

    /// Opens the connection, after the wait the last closing left.
    async fn open_one(&self) -> Heard {
        let wait = self.next_try.get().saturating_sub(self.now());
        if wait > 0 {
            self.transport.sleep(u64::try_from(wait).unwrap_or(0)).await;
        }
        let mut level = self.level.get();
        loop {
            let tried = within(&*self.transport, OPEN_MS, self.connect(level)).await;
            return match tried {
                Some(Ok((open, session_present))) => {
                    *self.open.borrow_mut() = Some(Rc::new(open));
                    self.level.set(level);
                    self.wait.set(self.timing.first_wait_ms);
                    let now = self.now();
                    self.heard_at.set(now);
                    self.last_sent.set(now);
                    self.states.set(&self.connection, true);
                    Heard::Opened {
                        session_present,
                        version: self.version(),
                    }
                }
                // Spoken to in 3.1.1 at once, and from then on.
                Some(Err(failed)) if failed.older && level == wire::V5 => {
                    level = wire::V311;
                    continue;
                }
                Some(Err(failed)) => {
                    self.closed(false, failed.misconfigured);
                    Heard::Closed {
                        why: failed.why,
                        misconfigured: failed.misconfigured,
                    }
                }
                None => {
                    self.closed(false, false);
                    Heard::Closed {
                        why: "it didn't open within 10 seconds".to_string(),
                        misconfigured: false,
                    }
                }
            };
        }
    }

    /// What `packet` means: something to hand the runtime, or an answer
    /// handed to what waits for it.
    async fn dispatch(&self, open: &Open, packet: Packet) -> Option<Heard> {
        let (kind, flags, body) = match packet {
            Packet::Whole { kind, flags, body } => (kind, flags, body),
            Packet::Skipped {
                topic,
                size,
                qos,
                packet_id,
            } => {
                // Never kept: acknowledged, so the broker sends it no more.
                let kind = match qos {
                    1 => Some(wire::PUBACK),
                    2 => Some(wire::PUBREC),
                    _ => None,
                };
                if let Some(kind) = kind {
                    let _ = self.write(open, &wire::ack(kind, packet_id)).await;
                }
                return Some(Heard::Skipped { topic, size });
            }
        };
        let answered = |id: u16, code: u8| {
            if let Some(sender) = self.waiting.borrow_mut().remove(&id) {
                let _ = sender.send(code);
            }
        };
        match kind {
            wire::PUBLISH => match wire::publish(flags, &body, open.level) {
                Ok(publish) => Some(Heard::Message(Message {
                    topic: publish.topic,
                    payload: publish.payload,
                    qos: publish.qos,
                    packet_id: publish.packet_id,
                    dup: publish.dup,
                    retained: publish.retain,
                })),
                Err(broken) => {
                    self.closed(false, false);
                    Some(Heard::Closed {
                        why: format!("it sent a PUBLISH that doesn't read: {}", broken.0),
                        misconfigured: false,
                    })
                }
            },
            wire::PUBACK | wire::PUBCOMP => {
                if let Ok((id, code)) = wire::acked(&body) {
                    answered(id, code);
                }
                None
            }
            wire::PUBREC => {
                if let Ok((id, code)) = wire::acked(&body) {
                    if code < 0x80 {
                        let _ = self.write(open, &wire::ack(wire::PUBREL, id)).await;
                    } else {
                        answered(id, code);
                    }
                }
                None
            }
            wire::PUBREL => {
                if let Ok((id, _)) = wire::acked(&body) {
                    let _ = self.write(open, &wire::ack(wire::PUBCOMP, id)).await;
                }
                None
            }
            wire::SUBACK | wire::UNSUBACK => {
                if let Ok((id, codes)) = wire::suback(&body, open.level) {
                    let worst = codes
                        .iter()
                        .copied()
                        .find(|code| *code >= 0x80)
                        .unwrap_or(0);
                    answered(id, worst);
                }
                None
            }
            wire::DISCONNECT => {
                let code = wire::disconnect_code(&body);
                let (why, misconfigured) = match code {
                    0x8E => (
                        "another client took the session over, with the same `client_id:`"
                            .to_string(),
                        true,
                    ),
                    0x86 | 0x87 | 0x85 | 0x8C => (
                        format!("it refused the connection ({})", refusal(code)),
                        true,
                    ),
                    _ => (format!("it closed the connection (0x{code:02x})"), false),
                };
                self.closed(false, misconfigured);
                Some(Heard::Closed { why, misconfigured })
            }
            _ => None,
        }
    }

    /// Reads one packet from the open connection, or what became of it.
    async fn read_one(&self, open: &Rc<Open>) -> Option<Heard> {
        let now = self.now();
        let keep_alive = i64::try_from(open.keep_alive_ms).unwrap_or(i64::MAX);
        let silent_at = self
            .heard_at
            .get()
            .saturating_add(keep_alive.saturating_mul(3));
        let ping_at = self.last_sent.get().saturating_add(keep_alive);
        if now >= silent_at {
            self.closed(true, false);
            return Some(Heard::Closed {
                why: format!(
                    "{} seconds passed with nothing from it",
                    open.keep_alive_ms * 3 / 1000
                ),
                misconfigured: false,
            });
        }
        if now >= ping_at {
            let _ = self.write(open, &wire::packet(wire::PINGREQ, 0, &[])).await;
            return None;
        }
        let until = u64::try_from(silent_at.min(ping_at).saturating_sub(now)).unwrap_or(0);
        let read = within(&*self.transport, until, async {
            let mut reader = open.reader.lock().await;
            Mqtt::packet(&mut reader).await
        })
        .await?;
        match read {
            Ok(packet) => {
                self.heard_at.set(self.now());
                self.dispatch(open, packet).await
            }
            Err(Ended::Broken(broken)) => {
                self.closed(false, false);
                Some(Heard::Closed {
                    why: format!("it sent what isn't an MQTT packet: {}", broken.0),
                    misconfigured: false,
                })
            }
            Err(Ended::Lost) => {
                self.closed(false, false);
                Some(Heard::Closed {
                    why: "the connection was lost".to_string(),
                    misconfigured: false,
                })
            }
        }
    }

    /// What the broker says next, or what became of the connection.
    async fn next(&self) -> Heard {
        loop {
            if let Some(heard) = self.pending.borrow_mut().pop_front() {
                return heard;
            }
            let open = self.open.borrow().clone();
            let Some(open) = open else {
                return self.open_one().await;
            };
            if let Some(heard) = self.read_one(&open).await {
                return heard;
            }
        }
    }

    /// Sends `bytes`, waiting for the broker's answer to `id` while reading
    /// what else it sends: its reason code.
    async fn answer_to(&self, open: &Rc<Open>, id: u16, bytes: &[u8]) -> Result<u8, String> {
        let (sender, mut receiver) = tokio::sync::oneshot::channel();
        self.waiting.borrow_mut().insert(id, sender);
        if self.write(open, bytes).await.is_err() {
            self.closed(false, false);
            return Err("the connection was lost".into());
        }
        let waited = within(&*self.transport, ACK_MS, async {
            loop {
                if let Ok(code) = receiver.try_recv() {
                    return Ok(code);
                }
                if self.open.borrow().is_none() {
                    return Err("the connection was lost".to_string());
                }
                if let Some(heard) = self.read_one(open).await {
                    let closed = matches!(heard, Heard::Closed { .. });
                    self.pending.borrow_mut().push_back(heard);
                    if closed {
                        return Err("the connection closed".to_string());
                    }
                }
            }
        })
        .await;
        waited.unwrap_or_else(|| Err("the broker didn't answer within 30 seconds".into()))
    }

    /// The topic and payload `published` goes to as `plan` and `event`
    /// say, or why it can't.
    fn built(
        plan: &TopicPlan,
        event: &TopicEvent,
        published: &Published,
    ) -> Option<(String, Vec<u8>)> {
        let (envelope, numbers) = jadpo_value::json::parse(published.body.as_bytes())?;
        let data = envelope.get("data")?;
        let serde_json::Value::Object(members) = data else {
            return None;
        };
        let member_of = |field: &str| {
            event
                .members
                .iter()
                .find(|(known, _)| known == field)
                .map(|(_, member)| member.clone())
        };
        let text_of = |value: &serde_json::Value, at: &str| -> Option<String> {
            match value {
                serde_json::Value::Null => None,
                serde_json::Value::String(text) => Some(text.clone()),
                other => Some(jadpo_runtime::brokers::written(
                    other,
                    &numbers,
                    &mut vec!["data".to_string(), at.to_string()],
                )),
            }
        };
        let levels = jadpo_std::mqtt::levels(&plan.topic).ok()?;
        let mut topic = Vec::new();
        let mut used = Vec::new();
        for level in &levels {
            match level {
                Level::Text(text) => topic.push(text.clone()),
                Level::Field(field) => {
                    let member = member_of(field)?;
                    let value = text_of(members.get(&member)?, &member)?;
                    // Empty, or holding what would publish to another
                    // topic.
                    if value.is_empty() || value.contains(['/', '+', '#']) {
                        return None;
                    }
                    topic.push(value);
                    used.push(member);
                }
                Level::One | Level::Rest => return None,
            }
        }
        let payload = match &plan.payload_field {
            Some(field) => {
                let member = member_of(field)?;
                text_of(members.get(&member)?, &member)?.into_bytes()
            }
            None => {
                let mut kept = serde_json::Map::new();
                for (member, value) in members {
                    if !used.contains(member) {
                        kept.insert(member.clone(), value.clone());
                    }
                }
                jadpo_runtime::brokers::written(
                    &serde_json::Value::Object(kept),
                    &numbers,
                    &mut vec!["data".to_string()],
                )
                .into_bytes()
            }
        };
        Some((topic.join("/"), payload))
    }
}

/// Why a broker refused a connection, as a 3.1.1 return code or an MQTT
/// 5 reason code says it.
fn refused(code: u8, five: bool) -> Failed {
    let misconfigured = if five {
        matches!(code, 0x85 | 0x86 | 0x87 | 0x8A | 0x8C | 0x84 | 0x9C | 0x9D)
    } else {
        matches!(code, 1 | 2 | 4 | 5)
    };
    let why = if five {
        format!("it refused the connection ({})", refusal(code))
    } else {
        format!(
            "it refused the connection ({})",
            match code {
                1 => "the protocol version",
                2 => "the client id",
                3 => "the server is unavailable",
                4 => "the username or password",
                5 => "not authorized",
                _ => "an unknown reason",
            }
        )
    };
    if misconfigured {
        Failed::misconfigured(why)
    } else {
        Failed::unavailable(why)
    }
}

/// An MQTT 5 reason code in words.
fn refusal(code: u8) -> &'static str {
    match code {
        0x84 => "the protocol version",
        0x85 => "the client id",
        0x86 => "the username or password",
        0x87 => "not authorized",
        0x88 => "the server is unavailable",
        0x89 => "the server is busy",
        0x8A => "banned",
        0x8C => "the authentication method",
        0x97 => "quota exceeded",
        0x9C | 0x9D => "use another server",
        _ => "an unknown reason",
    }
}

impl Broker for Mqtt {
    fn heard(&self) -> LocalFuture<'_, Heard> {
        self.holding.set(true);
        Box::pin(self.next())
    }

    fn subscribe<'a>(
        &'a self,
        add: &'a [Subscription],
        remove: &'a [String],
    ) -> LocalFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let open = self.open.borrow().clone();
            let Some(open) = open else {
                return Err("the connection isn't open".into());
            };
            if !add.is_empty() {
                let filters: Vec<(&str, u8, u8)> = add
                    .iter()
                    .map(|subscription| {
                        // Retained messages once per subscription, or none.
                        let handling = if subscription.retained { 1 } else { 2 };
                        (subscription.filter.as_str(), subscription.qos, handling)
                    })
                    .collect();
                let id = self.packet_id();
                let code = self
                    .answer_to(&open, id, &wire::subscribe(id, &filters, open.level))
                    .await?;
                if code >= 0x80 {
                    self.closed(true, true);
                    return Err(format!(
                        "it refused a subscription (0x{code:02x}), so the connection's filters can't be received"
                    ));
                }
            }
            if !remove.is_empty() {
                let filters: Vec<&str> = remove.iter().map(String::as_str).collect();
                let id = self.packet_id();
                self.answer_to(&open, id, &wire::unsubscribe(id, &filters, open.level))
                    .await?;
            }
            Ok(())
        })
    }

    fn acknowledge<'a>(&'a self, message: &'a Message) -> LocalFuture<'a, ()> {
        Box::pin(async move {
            let kind = match message.qos {
                1 => wire::PUBACK,
                2 => wire::PUBREC,
                _ => return,
            };
            let open = self.open.borrow().clone();
            if let Some(open) = open {
                let _ = self.write(&open, &wire::ack(kind, message.packet_id)).await;
            }
        })
    }

    fn release(&self) {
        self.holding.set(false);
        if self.open.borrow().is_some() {
            self.closed(true, false);
        }
        self.next_try.set(0);
        self.wait.set(self.timing.first_wait_ms);
    }

    fn connected(&self) -> bool {
        self.holding.get() && self.open.borrow().is_some()
    }

    fn state(&self) -> &'static str {
        if self.states.open(&self.connection) {
            jadpo_std::websocket::CONNECTED
        } else {
            jadpo_std::websocket::RECONNECTING
        }
    }
}

impl Capability for Mqtt {
    /// Publishes the delivery to the topic its event's fields fill. While
    /// the connection is down it surely did nothing, so the delivery is
    /// tried again as a webhook's is.
    fn call<'a>(&'a self, call: &'a Call) -> LocalFuture<'a, Answer> {
        Box::pin(async move {
            let published = match (call.operation.as_str(), Published::from_value(&call.input)) {
                (jadpo_std::publishing::PUBLISH, Some(published)) => published,
                _ => return Answer::Misconfigured,
            };
            let Some((plan, event)) = self.settings.publishing.iter().find_map(|plan| {
                plan.events
                    .iter()
                    .find(|event| event.type_name == published.type_name)
                    .map(|event| (plan, event))
            }) else {
                return Answer::Misconfigured;
            };
            let Some((topic, payload)) = Mqtt::built(plan, event, &published) else {
                return Answer::Failed(REFUSED.into());
            };
            let open = self.open.borrow().clone();
            let Some(open) = open else {
                return Answer::Unavailable;
            };
            let packet_id = if plan.qos > 0 { self.packet_id() } else { 0 };
            let expiry = published.expires_at.filter(|_| !plan.retain).map(|at| {
                let left = at.saturating_sub(self.now()).max(1);
                u32::try_from((left + 999) / 1000).unwrap_or(u32::MAX)
            });
            let bytes = wire::publish_packet(
                &wire::Publish {
                    topic,
                    qos: plan.qos,
                    dup: false,
                    retain: plan.retain,
                    packet_id,
                    payload,
                },
                open.level,
                &[("id", &published.id), ("type", &published.type_name)],
                expiry,
            );
            if bytes.len() > open.broker_max as usize {
                return Answer::Failed(REFUSED.into());
            }
            if plan.qos == 0 {
                return match self.write(&open, &bytes).await {
                    Ok(()) => Answer::Value(jadpo_value::Value::Unit),
                    Err(_) => Answer::Unavailable,
                };
            }
            let (sender, receiver) = tokio::sync::oneshot::channel();
            self.waiting.borrow_mut().insert(packet_id, sender);
            if self.write(&open, &bytes).await.is_err() {
                self.waiting.borrow_mut().remove(&packet_id);
                return Answer::Unavailable;
            }
            match within(&*self.transport, ACK_MS, receiver).await {
                Some(Ok(code)) if code < 0x80 => Answer::Value(jadpo_value::Value::Unit),
                Some(Ok(0x87)) => Answer::Misconfigured,
                Some(Ok(0x90 | 0x95 | 0x99)) => Answer::Failed(REFUSED.into()),
                Some(Ok(_) | Err(_)) => Answer::Unavailable,
                None => {
                    self.waiting.borrow_mut().remove(&packet_id);
                    Answer::Unavailable
                }
            }
        })
    }

    fn elsewhere(&self) -> bool {
        !self.holding.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_refuse_plain_text_off_a_private_network() {
        let made = |address: &str, private_network: bool, security: Security| {
            Settings::new(
                address,
                private_network,
                security,
                "house",
                None,
                None,
                Vec::new(),
            )
        };
        assert!(made("mqtt://10.0.0.5", true, Security::Plain).is_ok());
        assert!(made("mqtt://10.0.0.5", false, Security::Plain).is_err());
        assert!(made("mqtts://broker.example", false, Security::Plain).is_err());
        assert!(made("mqtt://broker.example", false, Security::Roots).is_err());
        assert!(made("mqtt://localhost", false, Security::Roots).is_ok());
        assert!(
            Settings::new(
                "mqtt://localhost",
                false,
                Security::Roots,
                "a b",
                None,
                None,
                Vec::new()
            )
            .is_err()
        );
    }

    #[test]
    fn a_credential_is_never_shown() {
        let settings = Settings::new(
            "mqtts://broker.example",
            false,
            Security::Roots,
            "house",
            Some(("jadpo".into(), "hunter2".into())),
            None,
            Vec::new(),
        )
        .expect("settings");
        assert!(!format!("{settings:?}").contains("hunter2"));
    }

    #[test]
    fn a_topic_is_filled_from_the_events_fields_and_never_another() {
        let plan = TopicPlan {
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
        };
        let published = |data: &str| Published {
            id: "e-1".into(),
            type_name: "plug.switched".into(),
            body: format!(r#"{{"id":"e-1","type":"plug.switched","data":{data}}}"#),
            traceparent: None,
            expires_at: None,
        };
        assert_eq!(
            Mqtt::built(
                &plan,
                &plan.events[0],
                &published(r#"{"device":"plug-1","state":"ON"}"#)
            ),
            Some(("cmnd/plug-1/POWER".to_string(), b"ON".to_vec()))
        );
        for device in ["", "a/b", "a+", "#"] {
            let data = format!(r#"{{"device":"{device}","state":"ON"}}"#);
            assert_eq!(Mqtt::built(&plan, &plan.events[0], &published(&data)), None);
        }
        let json = TopicPlan {
            payload_field: None,
            ..plan.clone()
        };
        assert_eq!(
            Mqtt::built(
                &json,
                &json.events[0],
                &published(r#"{"device":"plug-1","state":"ON","watts":12.50}"#)
            ),
            Some((
                "cmnd/plug-1/POWER".to_string(),
                br#"{"state":"ON","watts":12.50}"#.to_vec()
            ))
        );
    }
}
