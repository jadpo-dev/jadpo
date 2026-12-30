//! A connection with `driver: Driver.websocket`, as plain data (area 11,
//! "The WebSocket driver"; chunk WS4): the socket's address, whether it is
//! on a private network, how it is secured, the credential sent with the
//! upgrade and the subprotocol asked for. The checker reads these from
//! `app.jadpo`; the driver (`jadpo_drivers::websocket`) is built from
//! them, and holds the socket open on one server of a deployable.

use std::net::IpAddr;

use serde::Serialize;

use crate::connections::{DatabaseTls, Said};

/// One connection with `driver: Driver.websocket`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub struct WebSocketPlan {
    /// `address:`, the socket's `wss://` address, or `ws://` to this
    /// machine or with `tls: false`.
    pub address: Said,
    /// `private_network: true`: the address is on a private network, so
    /// only private addresses are connected to, never public or
    /// link-local ones; otherwise only public ones. This machine either
    /// way.
    pub private_network: bool,
    /// How it is secured, as a database connection is (area 5,
    /// "PostgreSQL over TLS"): TLS against the roots, against
    /// `authority:`'s certificate, or `tls: false`.
    pub tls: DatabaseTls,
    /// `credential:`, sent once, with the upgrade.
    pub credential: Option<WebSocketCredential>,
    /// `protocol:`, the subprotocol asked for in `Sec-WebSocket-Protocol`.
    pub protocol: Option<Said>,
}

/// What a WebSocket connection's `credential:` sends with the upgrade.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, jadpo_std_derive::Decode)]
#[cfg_attr(feature = "testing", derive(serde::Deserialize))]
pub enum WebSocketCredential {
    /// `bearer:`, the secret setting numbered here, sent as
    /// `Authorization: Bearer`.
    Bearer(u32),
    /// `username:` and `password:`, the password a secret setting by
    /// number, sent as HTTP Basic.
    Basic { username: Said, password: u32 },
}

impl WebSocketPlan {
    /// The settings it is built from, by number.
    pub fn settings(&self) -> Vec<u32> {
        let authority = match self.tls {
            DatabaseTls::Authority(at) => Some(at),
            DatabaseTls::Roots | DatabaseTls::Off => None,
        };
        let credential = match &self.credential {
            None => Vec::new(),
            Some(WebSocketCredential::Bearer(at)) => vec![*at],
            Some(WebSocketCredential::Basic { username, password }) => {
                username.setting().into_iter().chain([*password]).collect()
            }
        };
        self.address
            .setting()
            .into_iter()
            .chain(authority)
            .chain(credential)
            .chain(self.protocol.as_ref().and_then(Said::setting))
            .collect()
    }
}

/// How often Jadpo pings the socket.
pub const PING_MS: u64 = 30_000;

/// How long the socket may say nothing, not even a pong, before Jadpo
/// opens it again.
pub const SILENCE_MS: u64 = 90_000;

/// The first wait before a socket that closed is opened again, doubled
/// after each failed try up to [`LONGEST_WAIT_MS`], at a random point
/// within each wait.
pub const FIRST_WAIT_MS: u64 = 1_000;
pub const LONGEST_WAIT_MS: u64 = 60_000;

/// The most one message may hold: a frame over it closes the socket with
/// 1009, as a WebSocket route's does.
pub const FRAME_LIMIT: usize = 64 * 1024;

/// How often the server holding a socket checks it still holds its lock,
/// and the others try to take it: within ten seconds of the holder
/// stopping, another holds it.
pub const LOCK_CHECK_MS: u64 = 5_000;

/// How often the server holding a socket sends what waits for it.
pub const SEND_EVERY_MS: u64 = 1_000;

/// The longest `expires_after:` a WebSocket publishing entry may give: a
/// delivery is retried for 24 hours.
pub const EXPIRES_MAX_MS: u64 = 24 * 60 * 60 * 1000;

/// How a socket's state is listed under `/health/ready`'s `integrations`.
pub const CONNECTED: &str = "connected";
pub const RECONNECTING: &str = "reconnecting";

/// The identity of the lock in the events store whose holder holds the
/// socket of connection `connection`: the first eight bytes of a hash of
/// its name, as PostgreSQL's `pg_try_advisory_lock` takes a key.
pub fn lock_key(connection: &str) -> i64 {
    // FNV-1a, fixed here, so every server and release names the same lock.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in b"jadpo websocket ".iter().chain(connection.as_bytes()) {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    i64::from_ne_bytes(hash.to_ne_bytes())
}

/// A socket's address, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SocketAddress {
    /// `wss://`, rather than `ws://`.
    pub secure: bool,
    /// Its host, an IPv6 address without its brackets.
    pub host: String,
    pub port: u16,
    /// Its path and query, `/` when it gives none.
    pub target: String,
}

impl SocketAddress {
    /// Its host as `Host:` names it, an IPv6 address in brackets, with its
    /// port when it isn't the scheme's.
    pub fn authority(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        let default = if self.secure { 443 } else { 80 };
        if self.port == default {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

/// `text` read as a socket's address: `wss://` or `ws://`, a host, a port
/// when it isn't the scheme's, and a path and query; no user, password or
/// fragment. Why not, never the text itself, when it doesn't read.
pub fn address(text: &str) -> Result<SocketAddress, String> {
    let text = text.trim();
    let (secure, rest) = if let Some(rest) = text.strip_prefix("wss://") {
        (true, rest)
    } else if let Some(rest) = text.strip_prefix("ws://") {
        (false, rest)
    } else {
        return Err("it isn't a `wss://` or `ws://` address".to_string());
    };
    if rest.contains('#') {
        return Err("it has a fragment, which a socket's address never sends".to_string());
    }
    let (authority, target) = match rest.find(['/', '?']) {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    if authority.contains('@') {
        return Err(
            "it names a user, which is sent as `credential:`, never in the address".to_string(),
        );
    }
    let (host, port) = if let Some(after) = authority.strip_prefix('[') {
        let Some((host, after)) = after.split_once(']') else {
            return Err("its IPv6 address has no closing `]`".to_string());
        };
        let port = match after.strip_prefix(':') {
            Some(port) => Some(port),
            None if after.is_empty() => None,
            None => return Err("its port doesn't read".to_string()),
        };
        (host.to_string(), port)
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host.to_string(), Some(port)),
            None => (authority.to_string(), None),
        }
    };
    if host.is_empty() || host.chars().any(char::is_whitespace) {
        return Err("it names no host".to_string());
    }
    let port = match port {
        None => {
            if secure {
                443
            } else {
                80
            }
        }
        Some(port) => match port.parse::<u16>() {
            Ok(port) if port > 0 => port,
            _ => return Err("its port isn't a port".to_string()),
        },
    };
    let target = if target.is_empty() {
        "/".to_string()
    } else if target.starts_with('?') {
        format!("/{target}")
    } else {
        target.to_string()
    };
    if target.chars().any(|c| c.is_ascii_control() || c == ' ') {
        return Err("its path holds a space or a control character".to_string());
    }
    Ok(SocketAddress {
        secure,
        host,
        port,
        target,
    })
}

/// Whether `ip` is this machine: a loopback address, which a socket
/// reaches whether or not it is on a private network.
pub fn this_machine(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}

/// Whether `ip` is on a private network as `private_network: true` takes
/// one: IPv4's private ranges (10/8, 172.16/12, 192.168/16), its shared
/// range (100.64/10, which Tailscale's addresses are in), and IPv6's
/// unique local addresses (fc00::/7). Never a link-local address, where a
/// cloud's metadata service answers, and never a public one.
pub fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, _, _] = v4.octets();
            v4.is_private() || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => private(IpAddr::V4(v4)),
            None => (v6.segments()[0] & 0xfe00) == 0xfc00,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_reads_as_its_scheme_host_port_and_path() {
        assert_eq!(
            address("wss://hall-hub.lan:8443/events"),
            Ok(SocketAddress {
                secure: true,
                host: "hall-hub.lan".into(),
                port: 8443,
                target: "/events".into(),
            })
        );
        let plain = address("ws://[::1]/feed?since=0").unwrap();
        assert_eq!(
            (
                plain.secure,
                plain.host.as_str(),
                plain.port,
                plain.target.as_str()
            ),
            (false, "::1", 80, "/feed?since=0")
        );
        assert_eq!(plain.authority(), "[::1]");
        assert_eq!(address("wss://hub").unwrap().target, "/");
        assert_eq!(address("wss://hub:9000").unwrap().authority(), "hub:9000");
        for refused in [
            "https://hub",
            "wss://",
            "wss://hub:0",
            "wss://hub:port",
            "wss://hub/#top",
            "wss://[::1",
        ] {
            assert!(address(refused).is_err(), "{refused}");
        }
        // Why it doesn't read never repeats what was given.
        let why = address("wss://sam:hunter2@hub").unwrap_err();
        assert!(!why.contains("hunter2"), "{why}");
    }

    #[test]
    fn a_private_network_is_the_private_and_shared_ranges_and_never_link_local() {
        for inside in [
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.20",
            "100.64.0.1",
            "100.127.255.254",
            "fd00::1",
            "fc12::7",
            "::ffff:192.168.1.20",
        ] {
            assert!(private(inside.parse().unwrap()), "{inside}");
        }
        for outside in [
            "169.254.169.254",
            "fe80::1",
            "93.184.215.14",
            "8.8.8.8",
            "100.128.0.1",
            "172.32.0.1",
            "2606:4700::1111",
            "127.0.0.1",
            "::ffff:169.254.169.254",
        ] {
            assert!(!private(outside.parse().unwrap()), "{outside}");
        }
        assert!(this_machine("127.0.0.1".parse().unwrap()));
        assert!(this_machine("::1".parse().unwrap()));
        assert!(!this_machine("10.0.0.1".parse().unwrap()));
    }

    #[test]
    fn a_connection_is_built_from_its_settings() {
        let plan = WebSocketPlan {
            address: Said::Setting(2),
            private_network: true,
            tls: DatabaseTls::Authority(0),
            credential: Some(WebSocketCredential::Basic {
                username: Said::Written("hub".into()),
                password: 3,
            }),
            protocol: Some(Said::Setting(4)),
        };
        assert_eq!(plan.settings(), [2, 0, 3, 4]);
    }

    #[test]
    fn each_connection_has_a_lock_of_its_own() {
        assert_eq!(lock_key("hall_hub"), lock_key("hall_hub"));
        assert_ne!(lock_key("hall_hub"), lock_key("porch_hub"));
    }
}
