//! The WebSocket driver (area 11, "The WebSocket driver"; chunk WS4): a
//! socket the app holds open to a device or another server, as its
//! client, over the host's [`Transport`].
//!
//! - **The address** is checked before anything connects: its host's
//!   addresses are looked up, and only this machine's and, with
//!   `private_network: true`, private ones (IPv4's private and shared
//!   ranges, IPv6's unique local ones), or without it public ones, are
//!   reached, never a link-local one; the socket goes to an address
//!   checked, so a name that changes can't move it.
//! - **TLS** for a `wss://` address, checked against the host's roots or
//!   the connection's `authority:`; a `ws://` address has none.
//! - **The upgrade** (RFC 6455 §4) carries the credential, `Authorization:
//!   Bearer` or HTTP Basic, and the subprotocol asked for. A 401, a 403, a
//!   certificate that doesn't check or a subprotocol refused is
//!   `misconfigured`, retried at the longest wait.
//! - **Staying open**: a ping every 30 seconds, and the socket closed
//!   after 90 seconds with nothing from the device; one that closes, or
//!   can't be opened, is opened again after a wait from one second
//!   doubling to a minute, at a random point within it.
//! - **Publishing** writes each delivery's body as one text frame: written
//!   is sent. Only the worker that holds the socket writes; every other
//!   worker's driver says the socket is elsewhere
//!   ([`Capability::elsewhere`]), so its delivery is given back for the
//!   holder.
//!
//! What it hears goes to the runtime, which keeps each frame as a queue's
//! message ([`jadpo_runtime::sockets`]). No credential is ever logged or
//! written into why a socket closed.

pub mod wire;

#[cfg(feature = "websocket-testing")]
pub mod testing;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::net::IpAddr;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use jadpo_runtime::LocalFuture;
use jadpo_runtime::capability::{Answer, Call, Capability};
use jadpo_runtime::publishing::Published;
use jadpo_runtime::sockets::{Heard, Socket};
use jadpo_std::websocket::SocketAddress;
use tokio::io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf};

use crate::transport::{Endpoint, Stream, Transport, Trust, within};
use wire::{Broken, Joining, Message};

/// How long one try at opening the socket may take, from looking up its
/// host to the server's `101`.
pub const OPEN_MS: u64 = 10_000;

/// The most an upgrade's answer may hold before its blank line.
const MOST_HEADERS: usize = 16 * 1024;

/// How the socket is secured.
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

/// The credential sent with the upgrade.
#[derive(Clone, PartialEq, Eq)]
pub enum Credential {
    Bearer(String),
    Basic { username: String, password: String },
}

/// Which kind it is, never what it holds.
impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Credential::Bearer(_) => "Bearer",
            Credential::Basic { .. } => "Basic",
        })
    }
}

/// What a connection's driver is built from.
#[derive(Clone, PartialEq, Eq)]
pub struct Settings {
    address: SocketAddress,
    private_network: bool,
    security: Security,
    /// `Authorization:`'s value, never logged.
    authorization: Option<String>,
    protocol: Option<String>,
}

/// Its address and how it is secured, never its credential.
impl fmt::Debug for Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Settings")
            .field("host", &self.address.host)
            .field("port", &self.address.port)
            .field("private_network", &self.private_network)
            .field("security", &self.security)
            .field("protocol", &self.protocol)
            .finish_non_exhaustive()
    }
}

impl Settings {
    /// The settings for a socket at `address`, or why they don't make
    /// one, never a secret.
    pub fn new(
        address: &str,
        private_network: bool,
        security: Security,
        credential: Option<Credential>,
        protocol: Option<String>,
    ) -> Result<Settings, String> {
        let address = jadpo_std::websocket::address(address)?;
        match (&security, address.secure) {
            (Security::Plain, true) => {
                return Err("its `wss://` address goes without TLS".to_string());
            }
            (Security::Plain, false) if !private_network => {
                return Err("`tls: false` needs `private_network: true`".to_string());
            }
            (Security::Roots | Security::Authorities(_), false)
                if !jadpo_std::kafka::this_machine(&address.host) =>
            {
                return Err("a `ws://` address to another machine needs `tls: false`".to_string());
            }
            _ => {}
        }
        let authorization = credential.map(|credential| match credential {
            Credential::Bearer(token) => format!("Bearer {token}"),
            Credential::Basic { username, password } => format!(
                "Basic {}",
                jadpo_value::encoding::to_base64(format!("{username}:{password}").as_bytes())
            ),
        });
        Ok(Settings {
            address,
            private_network,
            security,
            authorization,
            protocol,
        })
    }
}

/// How long the driver waits: the pages' times, shorter in its own tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub ping_ms: u64,
    pub silence_ms: u64,
    pub first_wait_ms: u64,
    pub longest_wait_ms: u64,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            ping_ms: jadpo_std::websocket::PING_MS,
            silence_ms: jadpo_std::websocket::SILENCE_MS,
            first_wait_ms: jadpo_std::websocket::FIRST_WAIT_MS,
            longest_wait_ms: jadpo_std::websocket::LONGEST_WAIT_MS,
        }
    }
}

/// Whether each connection's socket is open, shared by every worker of a
/// server, so each one's `/health/ready` says so.
#[derive(Debug, Default)]
pub struct SocketStates(Mutex<BTreeMap<String, bool>>);

impl SocketStates {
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

/// Why a try at opening the socket failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    /// Why, never a secret.
    pub why: String,
    /// Whether the address, credential, certificate or subprotocol was
    /// refused, which waits the longest.
    pub misconfigured: bool,
}

impl Failed {
    fn unavailable(why: impl Into<String>) -> Failed {
        Failed {
            why: why.into(),
            misconfigured: false,
        }
    }

    fn misconfigured(why: impl Into<String>) -> Failed {
        Failed {
            why: why.into(),
            misconfigured: true,
        }
    }
}

/// Whether `ip` may be reached by a socket on a private network, or not:
/// this machine either way; then private addresses only, or public ones
/// only; never a link-local one.
pub fn reachable(ip: IpAddr, private_network: bool) -> bool {
    if jadpo_std::websocket::this_machine(ip) {
        return true;
    }
    if private_network {
        jadpo_std::websocket::private(ip)
    } else {
        jadpo_runtime::public_address(ip)
    }
}

/// An open socket: its halves, each behind a lock, so a ping, a pong and
/// a delivery's frame never interleave.
struct Open {
    reader: tokio::sync::Mutex<Reader>,
    writer: tokio::sync::Mutex<WriteHalf<Box<dyn Stream>>>,
}

struct Reader {
    half: ReadHalf<Box<dyn Stream>>,
    /// What has been read and not yet made a frame.
    buffer: Vec<u8>,
    joining: Joining,
}

/// Why reading the next message ended.
enum Ended {
    Broken(Broken),
    Lost,
}

/// One connection's socket, on one worker.
pub struct WebSocket {
    connection: String,
    settings: Settings,
    transport: Rc<dyn Transport>,
    states: Arc<SocketStates>,
    timing: Timing,
    /// Whether this worker holds the socket: from when it is first asked
    /// what the device says until it lets go.
    holding: Cell<bool>,
    open: RefCell<Option<Rc<Open>>>,
    /// The next wait after a closing, doubled each time to the longest.
    wait: Cell<u64>,
    /// When the next try may start, on the transport's clock.
    next_try: Cell<i64>,
    /// When the device was last heard, and Jadpo last pinged it.
    heard_at: Cell<i64>,
    pinged_at: Cell<i64>,
}

impl fmt::Debug for WebSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebSocket")
            .field("connection", &self.connection)
            .field("settings", &self.settings)
            .field("holding", &self.holding.get())
            .finish_non_exhaustive()
    }
}

impl WebSocket {
    /// `connection`'s socket, over `transport`, its state shared through
    /// `states` with the server's other workers.
    pub fn new(
        connection: &str,
        settings: Settings,
        transport: Rc<dyn Transport>,
        states: Arc<SocketStates>,
    ) -> WebSocket {
        let timing = Timing::default();
        WebSocket {
            connection: connection.to_string(),
            settings,
            transport,
            states,
            timing,
            holding: Cell::new(false),
            open: RefCell::new(None),
            wait: Cell::new(timing.first_wait_ms),
            next_try: Cell::new(0),
            heard_at: Cell::new(0),
            pinged_at: Cell::new(0),
        }
    }

    /// With `timing` in place of the pages' times: the driver's own
    /// tests.
    pub fn with_timing(mut self, timing: Timing) -> WebSocket {
        self.wait.set(timing.first_wait_ms);
        self.timing = timing;
        self
    }

    fn now(&self) -> i64 {
        self.transport.now_ms().unwrap_or(0)
    }

    fn mask(&self) -> Option<[u8; 4]> {
        let mut mask = [0u8; 4];
        self.transport.random(&mut mask).then_some(mask)
    }

    /// Writes `bytes` whole to `open`.
    async fn write(open: &Open, bytes: &[u8]) -> io::Result<()> {
        let mut writer = open.writer.lock().await;
        writer.write_all(bytes).await?;
        writer.flush().await
    }

    /// Forgets the socket, closing it with `code` when one is given, and
    /// sets when it may be opened again: after a random point within the
    /// wait, the longest when it was refused.
    fn closed(&self, code: Option<u16>, misconfigured: bool) {
        if let Some(open) = self.open.borrow_mut().take()
            && let (Some(code), Some(mask)) = (code, self.mask())
        {
            let bytes = wire::close(code, mask);
            self.transport.spawn(Box::pin(async move {
                let _ = WebSocket::write(&open, &bytes).await;
            }));
        }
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

    /// One try at opening the socket.
    async fn connect(&self) -> Result<(Open, Vec<u8>), Failed> {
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
        self.upgrade(stream).await
    }

    /// The upgrade (RFC 6455 §4.1), and what came after the server's
    /// answer.
    async fn upgrade(&self, mut stream: Box<dyn Stream>) -> Result<(Open, Vec<u8>), Failed> {
        let mut key = [0u8; 16];
        if !self.transport.random(&mut key) {
            return Err(Failed::unavailable("this host gives no randomness"));
        }
        let key = jadpo_value::encoding::to_base64(&key);
        let address = &self.settings.address;
        let mut request = format!(
            "GET {} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n",
            address.target,
            address.authority()
        );
        if let Some(protocol) = &self.settings.protocol {
            request.push_str(&format!("Sec-WebSocket-Protocol: {protocol}\r\n"));
        }
        if let Some(authorization) = &self.settings.authorization {
            request.push_str(&format!("Authorization: {authorization}\r\n"));
        }
        request.push_str("\r\n");
        let lost = |_| Failed::unavailable("the connection was lost during the upgrade");
        stream.write_all(request.as_bytes()).await.map_err(lost)?;
        stream.flush().await.map_err(lost)?;
        let mut read = Vec::new();
        let end = loop {
            if let Some(end) = read.windows(4).position(|four| four == b"\r\n\r\n") {
                break end + 4;
            }
            if read.len() > MOST_HEADERS {
                return Err(Failed::unavailable("its answer to the upgrade is too long"));
            }
            let mut chunk = [0u8; 2048];
            let got = stream.read(&mut chunk).await.map_err(lost)?;
            if got == 0 {
                return Err(Failed::unavailable("it closed during the upgrade"));
            }
            read.extend(chunk.iter().take(got));
        };
        let rest = read.split_off(end);
        let head = String::from_utf8_lossy(&read).to_string();
        let mut lines = head.split("\r\n");
        let status = lines
            .next()
            .and_then(|line| line.split(' ').nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .unwrap_or(0);
        let headers: Vec<(String, String)> = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
            .collect();
        let header = |name: &str| {
            headers
                .iter()
                .find(|(found, _)| found == name)
                .map(|(_, value)| value.as_str())
        };
        match status {
            101 => {}
            401 | 403 => {
                return Err(Failed::misconfigured(format!(
                    "it refused the credential ({status})"
                )));
            }
            status => {
                return Err(Failed::unavailable(format!(
                    "it answered the upgrade with {status}"
                )));
            }
        }
        let accepted = header("sec-websocket-accept") == Some(&jadpo_runtime::socket::accept(&key))
            && header("upgrade").is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
        if !accepted {
            return Err(Failed::unavailable(
                "its answer to the upgrade isn't a WebSocket's",
            ));
        }
        match (&self.settings.protocol, header("sec-websocket-protocol")) {
            (Some(asked), Some(agreed)) if asked == agreed => {}
            (Some(asked), _) => {
                return Err(Failed::misconfigured(format!(
                    "it didn't agree to the subprotocol `{asked}`"
                )));
            }
            (None, Some(_)) => {
                return Err(Failed::unavailable(
                    "it chose a subprotocol no one asked for",
                ));
            }
            (None, None) => {}
        }
        let (half, writer) = tokio::io::split(stream);
        Ok((
            Open {
                reader: tokio::sync::Mutex::new(Reader {
                    half,
                    buffer: Vec::new(),
                    joining: Joining::default(),
                }),
                writer: tokio::sync::Mutex::new(writer),
            },
            rest,
        ))
    }

    /// The next whole message from `open`. Dropped before it finishes, what
    /// it read stays in the reader for the next call.
    async fn message(open: &Open) -> Result<Message, Ended> {
        let mut reader = open.reader.lock().await;
        loop {
            match wire::read(&reader.buffer) {
                Ok(Some((frame, used))) => {
                    reader.buffer.drain(..used);
                    match reader.joining.take(frame) {
                        Ok(Some(message)) => return Ok(message),
                        Ok(None) => continue,
                        Err(broken) => return Err(Ended::Broken(broken)),
                    }
                }
                Ok(None) => {}
                Err(broken) => return Err(Ended::Broken(broken)),
            }
            let mut chunk = [0u8; 8192];
            match reader.half.read(&mut chunk).await {
                Ok(0) | Err(_) => return Err(Ended::Lost),
                Ok(got) => reader.buffer.extend(chunk.iter().take(got)),
            }
        }
    }

    /// What the device says next, or what became of the socket.
    async fn next(&self) -> Heard {
        loop {
            let open = self.open.borrow().clone();
            let Some(open) = open else {
                let wait = self.next_try.get().saturating_sub(self.now());
                if wait > 0 {
                    self.transport.sleep(u64::try_from(wait).unwrap_or(0)).await;
                }
                let tried = within(&*self.transport, OPEN_MS, self.connect()).await;
                return match tried {
                    Some(Ok((open, rest))) => {
                        open.reader.lock().await.buffer = rest;
                        *self.open.borrow_mut() = Some(Rc::new(open));
                        self.wait.set(self.timing.first_wait_ms);
                        let now = self.now();
                        self.heard_at.set(now);
                        self.pinged_at.set(now);
                        self.states.set(&self.connection, true);
                        Heard::Opened
                    }
                    Some(Err(failed)) => {
                        self.closed(None, failed.misconfigured);
                        Heard::Closed {
                            why: failed.why,
                            misconfigured: failed.misconfigured,
                        }
                    }
                    None => {
                        self.closed(None, false);
                        Heard::Closed {
                            why: "it didn't open within 10 seconds".to_string(),
                            misconfigured: false,
                        }
                    }
                };
            };
            let now = self.now();
            let silent_at = self
                .heard_at
                .get()
                .saturating_add(i64::try_from(self.timing.silence_ms).unwrap_or(i64::MAX));
            let ping_at = self
                .pinged_at
                .get()
                .saturating_add(i64::try_from(self.timing.ping_ms).unwrap_or(i64::MAX));
            if now >= silent_at {
                self.closed(Some(wire::NORMAL), false);
                return Heard::Closed {
                    why: format!(
                        "{} seconds passed with nothing from it",
                        self.timing.silence_ms / 1000
                    ),
                    misconfigured: false,
                };
            }
            if now >= ping_at {
                self.pinged_at.set(now);
                if let Some(mask) = self.mask() {
                    let _ = WebSocket::write(&open, &wire::frame(wire::PING, b"", mask)).await;
                }
                continue;
            }
            let until = u64::try_from(silent_at.min(ping_at).saturating_sub(now)).unwrap_or(0);
            let Some(read) = within(&*self.transport, until, WebSocket::message(&open)).await
            else {
                continue;
            };
            match read {
                Ok(message) => {
                    self.heard_at.set(self.now());
                    match message {
                        Message::Text(text) => return Heard::Text(text),
                        Message::Binary(bytes) => return Heard::Binary(bytes),
                        Message::Ping(payload) => {
                            if let Some(mask) = self.mask() {
                                let pong = wire::frame(wire::PONG, &payload, mask);
                                let _ = WebSocket::write(&open, &pong).await;
                            }
                        }
                        Message::Pong => {}
                        Message::Close(code) => {
                            self.closed(Some(wire::NORMAL), false);
                            return Heard::Closed {
                                why: match code {
                                    Some(code) => format!("it closed the socket ({code})"),
                                    None => "it closed the socket".to_string(),
                                },
                                misconfigured: false,
                            };
                        }
                    }
                }
                Err(Ended::Broken(Broken::TooBig)) => {
                    self.closed(Some(wire::TOO_BIG), false);
                    return Heard::Closed {
                        why: "it sent a frame over 64 KiB".to_string(),
                        misconfigured: false,
                    };
                }
                Err(Ended::Broken(Broken::Invalid(why))) => {
                    self.closed(None, false);
                    return Heard::Closed {
                        why: format!("it sent what isn't a WebSocket frame: {why}"),
                        misconfigured: false,
                    };
                }
                Err(Ended::Lost) => {
                    self.closed(None, false);
                    return Heard::Closed {
                        why: "the connection was lost".to_string(),
                        misconfigured: false,
                    };
                }
            }
        }
    }
}

impl Socket for WebSocket {
    fn heard(&self) -> LocalFuture<'_, Heard> {
        self.holding.set(true);
        Box::pin(self.next())
    }

    fn release(&self) {
        self.holding.set(false);
        if self.open.borrow().is_some() {
            self.closed(Some(wire::NORMAL), false);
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

impl Capability for WebSocket {
    /// Writes the delivery's body as one text frame: written is sent.
    /// While the socket is down it surely did nothing, so the delivery is
    /// tried again as a webhook's is.
    fn call<'a>(&'a self, call: &'a Call) -> LocalFuture<'a, Answer> {
        Box::pin(async move {
            let published = match (call.operation.as_str(), Published::from_value(&call.input)) {
                (jadpo_std::publishing::PUBLISH, Some(published)) => published,
                _ => return Answer::Misconfigured,
            };
            let open = self.open.borrow().clone();
            let (Some(open), Some(mask)) = (open, self.mask()) else {
                return Answer::Unavailable;
            };
            let frame = wire::frame(wire::TEXT, published.body.as_bytes(), mask);
            match WebSocket::write(&open, &frame).await {
                Ok(()) => Answer::Value(jadpo_value::Value::Unit),
                Err(_) => Answer::Unavailable,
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
    fn private_network_reaches_private_addresses_only_and_never_link_local() {
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        for private in [
            "10.1.2.3",
            "192.168.1.20",
            "172.16.0.9",
            "100.101.102.103",
            "fd12::1",
        ] {
            assert!(reachable(ip(private), true), "{private}");
            assert!(!reachable(ip(private), false), "{private}");
        }
        for public in ["8.8.8.8", "2606:4700::1111"] {
            assert!(!reachable(ip(public), true), "{public}");
            assert!(reachable(ip(public), false), "{public}");
        }
        for link_local in ["169.254.169.254", "fe80::1"] {
            assert!(!reachable(ip(link_local), true), "{link_local}");
            assert!(!reachable(ip(link_local), false), "{link_local}");
        }
        for here in ["127.0.0.1", "::1"] {
            assert!(
                reachable(ip(here), true) && reachable(ip(here), false),
                "{here}"
            );
        }
    }

    #[test]
    fn settings_refuse_plain_text_off_a_private_network() {
        let plain = |address: &str, private| {
            Settings::new(address, private, Security::Plain, None, None).err()
        };
        assert_eq!(plain("ws://10.0.0.5/events", true), None);
        assert!(plain("ws://10.0.0.5/events", false).is_some());
        assert!(plain("wss://10.0.0.5/events", true).is_some());
        assert!(Settings::new("ws://hub.lan/x", true, Security::Roots, None, None).is_err());
        assert!(Settings::new("ws://127.0.0.1:9/x", false, Security::Roots, None, None).is_ok());
    }

    #[test]
    fn a_credential_is_never_shown() {
        let settings = Settings::new(
            "wss://hub.example/x",
            false,
            Security::Roots,
            Some(Credential::Bearer("s3cret".into())),
            None,
        )
        .unwrap();
        assert!(!format!("{settings:?}").contains("s3cret"));
        assert_eq!(settings.authorization.as_deref(), Some("Bearer s3cret"));
    }
}
