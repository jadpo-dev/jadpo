//! The egress gateway (area 11, "How a service reaches the hosts it is
//! granted"; chunk K11c): the one program in the image Jadpo starts beside
//! an app whose services are granted hosts, run as two containers.
//!
//! **The gateway** (`--through <way out>`) is on the app's network, where
//! the services are, and holds the granted names there as its own, so a
//! service that looks one up finds the gateway:
//!
//! - **DNS** ([`dns`]): a granted name's address is the gateway's own, and
//!   any other name doesn't exist. Nothing is looked up for a service.
//! - **TCP 443** ([`tls`]): the server name in the TLS ClientHello says
//!   where to connect; the connection is then passed through untouched.
//! - **TCP 80** ([`http`]): the request's `Host` says where to connect.
//!
//! A connection is passed on only when the service it comes from, told by
//! its address on the app's network, is granted the host it asks for. The
//! engine gives each service its address, so the gateway finds it by
//! looking up the service's container by name, as the engine's own DNS
//! answers on that network.
//!
//! **The way out** (`--from <gateway>`) is on the network with a way out
//! alone, where the granted names aren't the gateway's, so it looks them
//! up as the machine does. It takes connections from the gateway only,
//! each led by the host and port it is for, and connects to the host's
//! public addresses alone ([`address`]). The gateway reaches it over that
//! network, which the gateway is on too.
//!
//! Everything else is closed, and said on standard error. It has no
//! dependencies, holds no secret and keeps nothing: what it lets through
//! is its arguments, `<container>=<host>[,<host>...]` for each service
//! ([`grants`]).

pub mod address;
pub mod dns;
pub mod grants;
pub mod http;
pub mod tls;

use std::io::{self, Read as _, Write as _};
use std::net::{
    IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use grants::{Grants, host_name};

/// What the start of a connection says of the host it asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Read {
    /// Not enough has come yet to say.
    More,
    /// The host, lower-case and without a final dot.
    Name(String),
    /// It can't be passed on, and why.
    Refused(&'static str),
}

/// How long a connection has to say which host it wants, and the gateway
/// to reach it.
const WAIT: Duration = Duration::from_secs(10);
/// The most connections passed through at once.
const MOST_OPEN: usize = 512;

/// The addresses a service's container has, as the engine's DNS gives
/// them on the app's network.
pub trait Peers: Send + Sync {
    fn addresses(&self, container: &str) -> Vec<IpAddr>;
}

/// A connection to a granted host's port.
pub trait Outside: Send + Sync {
    fn connect(&self, host: &str, port: u16) -> io::Result<TcpStream>;
}

/// The port the way out takes connections from the gateway on.
pub const WAY_OUT_PORT: u16 = 8080;

/// The longest line leading a connection to the way out: a host's name,
/// a colon and a port.
const LONGEST_LEAD: usize = 253 + 6 + 1;

/// The machine's own resolver: the engine's DNS, which knows the
/// containers on the container's networks and asks the machine's servers
/// for everything else.
#[derive(Clone, Copy, Debug, Default)]
pub struct System;

impl Peers for System {
    fn addresses(&self, container: &str) -> Vec<IpAddr> {
        (container, 0)
            .to_socket_addrs()
            .map(|found| found.map(|address| address.ip()).collect())
            .unwrap_or_default()
    }
}

impl Outside for System {
    fn connect(&self, host: &str, port: u16) -> io::Result<TcpStream> {
        let found: Vec<SocketAddr> = (host, port).to_socket_addrs()?.collect();
        let public: Vec<SocketAddr> = found
            .iter()
            .copied()
            .filter(|address| address::outside(address.ip()))
            .collect();
        if public.is_empty() {
            return Err(io::Error::other(if found.is_empty() {
                "it has no address".to_string()
            } else {
                "it has no public address".to_string()
            }));
        }
        let mut last = None;
        for address in public {
            match TcpStream::connect_timeout(&address, WAIT) {
                Ok(stream) => return Ok(stream),
                Err(error) => last = Some(error),
            }
        }
        Err(last.unwrap_or_else(|| io::Error::other("it couldn't be reached")))
    }
}

/// The gateway's way to a host: through the way out, at the address
/// `address` gives, each connection led by the host and port it is for.
pub struct Through {
    address: Box<dyn Fn() -> io::Result<SocketAddr> + Send + Sync>,
}

impl Through {
    /// Through the way out in container `container`, found by its name.
    pub fn container(container: &str) -> Through {
        let container = container.to_string();
        Through::at(move || {
            (container.as_str(), WAY_OUT_PORT)
                .to_socket_addrs()?
                .next()
                .ok_or_else(|| io::Error::other("the way out has no address"))
        })
    }

    /// Through the way out at whatever `address` gives.
    pub fn at(address: impl Fn() -> io::Result<SocketAddr> + Send + Sync + 'static) -> Through {
        Through {
            address: Box::new(address),
        }
    }
}

impl std::fmt::Debug for Through {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Through").finish_non_exhaustive()
    }
}

impl Outside for Through {
    fn connect(&self, host: &str, port: u16) -> io::Result<TcpStream> {
        let mut stream = TcpStream::connect_timeout(&(self.address)()?, WAIT)?;
        stream.write_all(format!("{host}:{port}\n").as_bytes())?;
        Ok(stream)
    }
}

/// One gateway: its grants, how it finds a service and reaches a host,
/// and where it says what it refused.
pub struct Gateway {
    grants: Grants,
    peers: Box<dyn Peers>,
    outside: Box<dyn Outside>,
    open: AtomicUsize,
    say: Box<dyn Fn(&str) + Send + Sync>,
}

impl std::fmt::Debug for Gateway {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gateway")
            .field("grants", &self.grants)
            .finish_non_exhaustive()
    }
}

impl Gateway {
    pub fn new(
        grants: Grants,
        peers: Box<dyn Peers>,
        outside: Box<dyn Outside>,
        say: Box<dyn Fn(&str) + Send + Sync>,
    ) -> Arc<Gateway> {
        Arc::new(Gateway {
            grants,
            peers,
            outside,
            open: AtomicUsize::new(0),
            say,
        })
    }

    /// The container of the service at `peer` granted `host`, if one is.
    /// Each connection looks the services up afresh, so a service started
    /// again at another address is found there, and its old address,
    /// perhaps another container's now, isn't trusted.
    pub fn granted_to(&self, peer: IpAddr, host: &str) -> Option<&str> {
        self.grants
            .granted(host)
            .find(|container| self.peers.addresses(container).contains(&peer))
    }

    /// Answers DNS on `socket` until it fails.
    pub fn answer_dns(&self, socket: &UdpSocket) {
        let mut buffer = [0u8; 1500];
        loop {
            let Ok((size, from)) = socket.recv_from(&mut buffer) else {
                continue;
            };
            let Some(query) = buffer.get(..size) else {
                continue;
            };
            let address = facing(from);
            let granted = |name: &str| self.grants.any(name);
            if let Some(answer) = dns::answer(query, &granted, address) {
                let _ = socket.send_to(&answer, from);
            }
        }
    }

    /// Passes connections on `listener`, for `port`, through to the hosts
    /// they ask for, each on a thread of its own.
    pub fn pass(self: &Arc<Self>, listener: &TcpListener, port: u16) {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            if self.open.fetch_add(1, Ordering::SeqCst) >= MOST_OPEN {
                self.open.fetch_sub(1, Ordering::SeqCst);
                drop(stream);
                continue;
            }
            let gateway = Arc::clone(self);
            let spawned = std::thread::Builder::new()
                .name("connection".to_string())
                .spawn(move || {
                    gateway.connection(stream, port);
                    gateway.open.fetch_sub(1, Ordering::SeqCst);
                });
            if spawned.is_err() {
                self.open.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }

    /// One connection: read which host it asks for, check that its service
    /// is granted it, connect, and copy both ways until either ends.
    fn connection(&self, mut stream: TcpStream, port: u16) {
        let Ok(peer) = stream.peer_addr() else { return };
        let peer = peer.ip();
        let _ = stream.set_read_timeout(Some(WAIT));
        let (read, longest): (fn(&[u8]) -> Read, usize) = if port == 443 {
            (tls::server_name, tls::LONGEST)
        } else {
            (http::host, http::LONGEST)
        };
        let mut start = Vec::new();
        let mut chunk = [0u8; 4096];
        let host = loop {
            match read(&start) {
                Read::More => {}
                Read::Name(host) => break host,
                Read::Refused(why) => {
                    (self.say)(&format!("refused {peer} on port {port}: {why}"));
                    return;
                }
            }
            if start.len() >= longest {
                (self.say)(&format!(
                    "refused {peer} on port {port}: it said nothing readable"
                ));
                return;
            }
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(size) => start.extend_from_slice(chunk.get(..size).unwrap_or_default()),
            }
        };
        if !host_name(&host) || self.granted_to(peer, &host).is_none() {
            (self.say)(&format!(
                "refused {peer} to {host}:{port}: it isn't granted to the service there"
            ));
            return;
        }
        let mut upstream = match self.outside.connect(&host, port) {
            Ok(upstream) => upstream,
            Err(error) => {
                (self.say)(&format!("couldn't reach {host}:{port} for {peer}: {error}"));
                return;
            }
        };
        let _ = stream.set_read_timeout(None);
        let _ = upstream.set_nodelay(true);
        if upstream.write_all(&start).is_err() {
            return;
        }
        splice(stream, upstream);
    }
}

impl Gateway {
    /// As the way out: takes connections on `listener` from the gateway in
    /// container `from` alone, each led by `<host>:<port>`, and passes
    /// each through to that host when it is granted and the port is 80 or
    /// 443, each on a thread of its own.
    pub fn way_out(self: &Arc<Self>, listener: &TcpListener, from: &str) {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            if self.open.fetch_add(1, Ordering::SeqCst) >= MOST_OPEN {
                self.open.fetch_sub(1, Ordering::SeqCst);
                drop(stream);
                continue;
            }
            let gateway = Arc::clone(self);
            let from = from.to_string();
            let spawned = std::thread::Builder::new()
                .name("way-out".to_string())
                .spawn(move || {
                    gateway.leaving(stream, &from);
                    gateway.open.fetch_sub(1, Ordering::SeqCst);
                });
            if spawned.is_err() {
                self.open.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }

    fn leaving(&self, mut stream: TcpStream, from: &str) {
        let Ok(peer) = stream.peer_addr() else { return };
        let peer = peer.ip();
        if !self.peers.addresses(from).contains(&peer) {
            (self.say)(&format!(
                "refused {peer}: only the gateway may use the way out"
            ));
            return;
        }
        let _ = stream.set_read_timeout(Some(WAIT));
        // The lead, a byte at a time, so nothing after it is taken.
        let mut lead = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            match stream.read(&mut byte) {
                Ok(1) if byte[0] == b'\n' => break,
                Ok(1) if lead.len() < LONGEST_LEAD => lead.push(byte[0]),
                _ => return,
            }
        }
        let lead = String::from_utf8_lossy(&lead).into_owned();
        let parsed = lead
            .rsplit_once(':')
            .and_then(|(host, port)| Some((host, port.parse::<u16>().ok()?)));
        let Some((host, port)) = parsed.filter(|(host, port)| {
            host_name(host) && self.grants.any(host) && matches!(port, 80 | 443)
        }) else {
            (self.say)(&format!("refused `{lead}`: no service is granted it"));
            return;
        };
        let upstream = match self.outside.connect(host, port) {
            Ok(upstream) => upstream,
            Err(error) => {
                (self.say)(&format!("couldn't reach {host}:{port}: {error}"));
                return;
            }
        };
        let _ = stream.set_read_timeout(None);
        let _ = upstream.set_nodelay(true);
        splice(stream, upstream);
    }
}

/// Copies `client` to `upstream` and back until both have ended.
fn splice(client: TcpStream, upstream: TcpStream) {
    let (Ok(mut client_in), Ok(mut upstream_out)) = (client.try_clone(), upstream.try_clone())
    else {
        return;
    };
    let forward = std::thread::Builder::new()
        .name("forward".to_string())
        .spawn(move || {
            let _ = io::copy(&mut client_in, &mut upstream_out);
            let _ = upstream_out.shutdown(Shutdown::Write);
        });
    let (mut upstream_in, mut client_out) = (upstream, client);
    let _ = io::copy(&mut upstream_in, &mut client_out);
    let _ = client_out.shutdown(Shutdown::Write);
    if let Ok(forward) = forward {
        let _ = forward.join();
    }
}

/// The gateway's own address on the network `peer` asked from: where the
/// machine would send to `peer` from.
fn facing(peer: SocketAddr) -> Ipv4Addr {
    let local = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|socket| {
            socket.connect(peer)?;
            socket.local_addr()
        })
        .map(|local| local.ip());
    match local {
        Ok(IpAddr::V4(address)) => address,
        _ => Ipv4Addr::UNSPECIFIED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    /// Services by container, all at this machine's loopback address but
    /// those `elsewhere` names.
    struct Here {
        elsewhere: Vec<&'static str>,
    }

    impl Peers for Here {
        fn addresses(&self, container: &str) -> Vec<IpAddr> {
            if self.elsewhere.contains(&container) {
                vec![IpAddr::V4(Ipv4Addr::new(10, 0, 0, 9))]
            } else {
                vec![IpAddr::V4(Ipv4Addr::LOCALHOST)]
            }
        }
    }

    /// Hosts answered by listeners on this machine, by name.
    struct Local(BTreeMap<String, SocketAddr>);

    impl Outside for Local {
        fn connect(&self, host: &str, _port: u16) -> io::Result<TcpStream> {
            let address = self
                .0
                .get(host)
                .ok_or_else(|| io::Error::other("it has no address"))?;
            TcpStream::connect(address)
        }
    }

    /// A host that answers each connection with its name and then what it
    /// was sent.
    fn host(name: &'static str) -> SocketAddr {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let address = listener.local_addr().expect("an address");
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                std::thread::spawn(move || {
                    let mut got = vec![0u8; 8192];
                    let size = stream.read(&mut got).unwrap_or(0);
                    let _ = stream.write_all(name.as_bytes());
                    let _ = stream.write_all(b"|");
                    let _ = stream.write_all(&got[..size]);
                });
            }
        });
        address
    }

    struct Running {
        port: u16,
        said: Arc<Mutex<Vec<String>>>,
    }

    fn gateway(args: &[&str], elsewhere: Vec<&'static str>, tls: bool) -> Running {
        let grants = Grants::parse(
            &args
                .iter()
                .map(|arg| (*arg).to_string())
                .collect::<Vec<_>>(),
        )
        .expect("grants");
        let hosts = Local(BTreeMap::from([
            ("fonts.example.com".to_string(), host("fonts")),
            ("tracker.example.com".to_string(), host("tracker")),
        ]));
        let said = Arc::new(Mutex::new(Vec::new()));
        let saying = Arc::clone(&said);
        let gateway = Gateway::new(
            grants,
            Box::new(Here { elsewhere }),
            Box::new(hosts),
            Box::new(move |line| saying.lock().expect("said").push(line.to_string())),
        );
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let as_port = if tls { 443 } else { 80 };
        std::thread::spawn(move || gateway.pass(&listener, as_port));
        Running { port, said }
    }

    /// What the gateway on `port` sends back for `request`: empty when it
    /// closed the connection.
    fn send(port: u16, request: &[u8]) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connected");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        stream.write_all(request).expect("sent");
        // The gateway may already have answered and closed the connection,
        // which Linux reports here as NotConnected; that is not a failure.
        let _ = stream.shutdown(Shutdown::Write);
        let mut out = Vec::new();
        let _ = stream.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    }

    #[test]
    fn a_granted_host_is_reached_by_its_name() {
        let running = gateway(&["desk-pdfs=fonts.example.com"], Vec::new(), true);
        let opening = tls::tests::handshake(Some("fonts.example.com"), true);
        let back = send(running.port, &opening);
        assert!(back.starts_with("fonts|"), "{back}");
        // The handshake is passed on whole and untouched.
        assert_eq!(back.as_bytes()["fonts|".len()..], opening[..]);

        let running = gateway(&["desk-pdfs=fonts.example.com"], Vec::new(), false);
        let request = b"GET /css HTTP/1.1\r\nHost: fonts.example.com\r\n\r\n";
        assert_eq!(
            send(running.port, request),
            format!("fonts|{}", String::from_utf8_lossy(request))
        );
    }

    #[test]
    fn a_host_not_granted_is_refused() {
        let running = gateway(&["desk-pdfs=fonts.example.com"], Vec::new(), true);
        let opening = tls::tests::handshake(Some("tracker.example.com"), false);
        assert_eq!(send(running.port, &opening), "");
        let unnamed = tls::tests::handshake(None, false);
        assert_eq!(send(running.port, &unnamed), "");
        let said = running.said.lock().expect("said").clone();
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(
            said[0].ends_with("to tracker.example.com:443: it isn't granted to the service there"),
            "{said:?}"
        );
        assert!(
            said[1].ends_with("on port 443: it names no server"),
            "{said:?}"
        );

        let running = gateway(&["desk-pdfs=fonts.example.com"], Vec::new(), false);
        assert_eq!(
            send(
                running.port,
                b"GET / HTTP/1.1\r\nHost: tracker.example.com\r\n\r\n"
            ),
            ""
        );
        // Not HTTP at all, as a raw connection to an address would be.
        assert_eq!(send(running.port, b"\x00\x01\x02\x03\r\n\r\n"), "");
    }

    #[test]
    fn a_host_granted_to_another_service_is_refused() {
        // The scanner's container is elsewhere: this connection comes from
        // the PDF service, which isn't granted the tracker.
        let running = gateway(
            &[
                "desk-pdfs=fonts.example.com",
                "desk-scans=tracker.example.com",
            ],
            vec!["desk-scans"],
            true,
        );
        let opening = tls::tests::handshake(Some("tracker.example.com"), false);
        assert_eq!(send(running.port, &opening), "");
        let opening = tls::tests::handshake(Some("fonts.example.com"), false);
        assert!(send(running.port, &opening).starts_with("fonts|"));
    }

    #[test]
    fn dns_answers_granted_names_only() {
        let grants = Grants::parse(&["desk-pdfs=fonts.example.com".to_string()]).expect("grants");
        let gateway = Gateway::new(
            grants,
            Box::new(Here {
                elsewhere: Vec::new(),
            }),
            Box::new(Local(BTreeMap::new())),
            Box::new(|_| {}),
        );
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let at = socket.local_addr().expect("an address");
        std::thread::spawn(move || gateway.answer_dns(&socket));
        let client = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        let ask = |name: &str| {
            client
                .send_to(&dns::tests::query(1, name, 1), at)
                .expect("sent");
            let mut answer = [0u8; 512];
            let (size, _) = client.recv_from(&mut answer).expect("an answer");
            dns::tests::read(&answer[..size])
        };
        assert_eq!(ask("fonts.example.com"), (0, 1, Some(Ipv4Addr::LOCALHOST)));
        assert_eq!(ask("example.org"), (3, 0, None));
    }

    #[test]
    fn the_gateway_reaches_a_host_through_the_way_out() {
        let grants =
            || Grants::parse(&["desk-pdfs=fonts.example.com".to_string()]).expect("grants");
        let hosts = Local(BTreeMap::from([(
            "fonts.example.com".to_string(),
            host("fonts"),
        )]));
        let said = Arc::new(Mutex::new(Vec::new()));
        let saying = Arc::clone(&said);
        // The way out, which takes connections from the gateway, here at
        // this machine's loopback address, alone.
        let way_out = Gateway::new(
            grants(),
            Box::new(Here {
                elsewhere: Vec::new(),
            }),
            Box::new(hosts),
            Box::new(move |line| saying.lock().expect("said").push(line.to_string())),
        );
        let out = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let out_at = out.local_addr().expect("an address");
        std::thread::spawn(move || way_out.way_out(&out, "desk--gateway"));
        let gateway = Gateway::new(
            grants(),
            Box::new(Here {
                elsewhere: Vec::new(),
            }),
            Box::new(Through::at(move || Ok(out_at))),
            Box::new(|_| {}),
        );
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let port = listener.local_addr().expect("an address").port();
        std::thread::spawn(move || gateway.pass(&listener, 443));
        let opening = tls::tests::handshake(Some("fonts.example.com"), false);
        let back = send(port, &opening);
        assert!(back.starts_with("fonts|"), "{back}");
        assert_eq!(back.as_bytes()["fonts|".len()..], opening[..]);

        // Led by a host nobody is granted, or a port other than 80 and
        // 443, the way out closes the connection.
        assert_eq!(send(out_at.port(), b"tracker.example.com:443\nping"), "");
        assert_eq!(send(out_at.port(), b"fonts.example.com:22\nping"), "");
        assert_eq!(
            send(out_at.port(), b"fonts.example.com:443\nping"),
            "fonts|ping"
        );
        let said = said.lock().expect("said").clone();
        assert_eq!(
            said,
            [
                "refused `tracker.example.com:443`: no service is granted it",
                "refused `fonts.example.com:22`: no service is granted it",
            ]
        );
    }

    #[test]
    fn the_way_out_takes_connections_from_the_gateway_alone() {
        let said = Arc::new(Mutex::new(Vec::new()));
        let saying = Arc::clone(&said);
        let way_out = Gateway::new(
            Grants::parse(&["desk-pdfs=fonts.example.com".to_string()]).expect("grants"),
            Box::new(Here {
                elsewhere: vec!["desk--gateway"],
            }),
            Box::new(Local(BTreeMap::from([(
                "fonts.example.com".to_string(),
                host("fonts"),
            )]))),
            Box::new(move |line| saying.lock().expect("said").push(line.to_string())),
        );
        let out = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let port = out.local_addr().expect("an address").port();
        std::thread::spawn(move || way_out.way_out(&out, "desk--gateway"));
        assert_eq!(send(port, b"fonts.example.com:443\nping"), "");
        assert_eq!(
            said.lock().expect("said").clone(),
            ["refused 127.0.0.1: only the gateway may use the way out"]
        );
    }

    #[test]
    fn a_host_is_reached_only_at_a_public_address() {
        let error = System.connect("localhost", 443).expect_err("refused");
        assert_eq!(error.to_string(), "it has no public address");
    }
}
