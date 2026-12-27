//! How the controller finds devices (area 11, "Where it runs"): mDNS, on
//! the network interface `interface:` names or on every interface but
//! loopback and those a container engine or VPN made.
//!
//! - **On a Mac** it is the system's own responder, Bonjour, which holds
//!   port 5353 ([`bonjour`]). Bonjour browses every interface; with
//!   `interface:` an address on another is left out.
//! - **On Linux** it is rs-matter's own responder and querier on one
//!   interface, on port 5353 beside any other mDNS on the machine.

#[cfg(target_os = "macos")]
pub mod bonjour;

use rs_matter::Matter;
use rs_matter::crypto::Crypto;
use rs_matter::error::Error;
use rs_matter::transport::network::Address;

/// The names of interfaces a container engine or VPN makes, which Jadpo
/// leaves out unless `interface:` names one.
const MADE: [&str; 16] = [
    "docker",
    "br-",
    "veth",
    "virbr",
    "cni",
    "flannel",
    "cali",
    "vxlan",
    "tun",
    "tap",
    "wg",
    "tailscale",
    "zt",
    "utun",
    "ipsec",
    "ppp",
];

/// Whether the interface `name` is one Jadpo looks for devices on when
/// `interface:` names none.
pub fn eligible(name: &str) -> bool {
    !name.starts_with("lo") && !MADE.iter().any(|made| name.starts_with(made))
}

/// The interface mDNS runs on, and its addresses.
#[derive(Clone, Debug)]
pub struct Interface {
    pub name: String,
    pub index: u32,
    pub ipv4: Option<(std::net::Ipv4Addr, std::net::Ipv4Addr)>,
    pub ipv6: Vec<(std::net::Ipv6Addr, std::net::Ipv6Addr)>,
}

impl Interface {
    /// Whether `addr` is on this interface's networks.
    pub fn holds(&self, addr: &Address) -> bool {
        let Some(addr) = addr.udp() else {
            return false;
        };
        match addr {
            std::net::SocketAddr::V4(v4) => self.ipv4.is_some_and(|(own, mask)| {
                u32::from(*v4.ip()) & u32::from(mask) == u32::from(own) & u32::from(mask)
            }),
            std::net::SocketAddr::V6(v6) => {
                if let Some(v4) = v6.ip().to_ipv4_mapped() {
                    return self.ipv4.is_some_and(|(own, mask)| {
                        u32::from(v4) & u32::from(mask) == u32::from(own) & u32::from(mask)
                    });
                }
                if v6.ip().is_unicast_link_local() {
                    return v6.scope_id() == 0 || v6.scope_id() == self.index;
                }
                self.ipv6.iter().any(|(own, mask)| {
                    u128::from(*v6.ip()) & u128::from(*mask) == u128::from(*own) & u128::from(*mask)
                })
            }
        }
    }
}

/// The interfaces devices may be found on: the one `named`, else every
/// eligible one with an address.
pub fn interfaces(named: Option<&str>) -> Result<Vec<Interface>, String> {
    let all = if_addrs::get_if_addrs()
        .map_err(|error| format!("the machine's network interfaces can't be read: {error}"))?;
    let mut out: Vec<Interface> = Vec::new();
    for entry in &all {
        let wanted = match named {
            Some(named) => entry.name == named,
            None => eligible(&entry.name) && !entry.is_loopback(),
        };
        if !wanted {
            continue;
        }
        let at = match out.iter().position(|known| known.name == entry.name) {
            Some(at) => at,
            None => {
                out.push(Interface {
                    name: entry.name.clone(),
                    index: entry.index.unwrap_or(0),
                    ipv4: None,
                    ipv6: Vec::new(),
                });
                out.len() - 1
            }
        };
        let Some(interface) = out.get_mut(at) else {
            continue;
        };
        match &entry.addr {
            if_addrs::IfAddr::V4(v4) => {
                if interface.ipv4.is_none() {
                    interface.ipv4 = Some((v4.ip, v4.netmask));
                }
            }
            if_addrs::IfAddr::V6(v6) => interface.ipv6.push((v6.ip, v6.netmask)),
        }
    }
    // The system's library leaves link-local addresses out on a Mac, so an
    // interface with any address will do; those with IPv6 come first.
    out.retain(|interface| interface.ipv4.is_some() || !interface.ipv6.is_empty());
    out.sort_by_key(|interface| interface.ipv6.is_empty());
    if out.is_empty() {
        return Err(match named {
            Some(named) => {
                format!("the network interface `{named}` isn't on this machine, or has no address")
            }
            None => "this machine has no network interface with an address".to_string(),
        });
    }
    Ok(out)
}

/// The controller's mDNS.
#[derive(Debug)]
pub struct Mdns {
    /// `interface:`'s, when it names one.
    pub only: Option<Interface>,
    #[cfg(not(target_os = "macos"))]
    on: Interface,
}

impl Mdns {
    /// mDNS on `interface`, or on the machine's first eligible one.
    pub fn open(interface: Option<&str>) -> Result<Mdns, String> {
        let found = interfaces(interface)?;
        let first = found
            .into_iter()
            .next()
            .ok_or_else(|| "no network interface".to_string())?;
        Ok(Mdns {
            only: interface.map(|_| first.clone()),
            #[cfg(not(target_os = "macos"))]
            on: first,
        })
    }

    /// Whether a device found at `addr` is on the interface devices are
    /// looked for on.
    pub fn accepts(&self, addr: &Address) -> bool {
        self.only.as_ref().is_none_or(|only| only.holds(addr))
    }

    #[cfg(target_os = "macos")]
    pub async fn run<C: Crypto>(&self, matter: &Matter<'_>, _crypto: C) -> Result<(), Error> {
        bonjour::run(matter).await
    }

    #[cfg(not(target_os = "macos"))]
    pub async fn run<C: Crypto>(&self, matter: &Matter<'_>, crypto: C) -> Result<(), Error> {
        use rs_matter::error::ErrorCode;

        let socket = socket(&self.on).map_err(|error| {
            log::warn!("matter: mDNS on {} can't start: {error}", self.on.name);
            ErrorCode::StdIoError
        })?;
        let mut suffix = [0u8; 4];
        let _ = getrandom::fill(&mut suffix);
        let hostname = format!("JADPO{:08X}", u32::from_le_bytes(suffix));
        respond(&socket, &self.on, &hostname, matter, crypto).await
    }
}

/// The socket rs-matter's own mDNS runs on, on Linux: port 5353 beside any
/// other mDNS on the machine, in the multicast groups of either family the
/// interface `on` has, since a machine may have only one. The virtual
/// devices of the tests open theirs here too, so they meet the controller
/// on the interface it chose (chunk MT3).
#[cfg(not(target_os = "macos"))]
pub fn socket(on: &Interface) -> std::io::Result<async_io::Async<std::net::UdpSocket>> {
    use rs_matter::transport::network::mdns::{
        MDNS_IPV4_BROADCAST_ADDR, MDNS_IPV6_BROADCAST_ADDR, MDNS_SOCKET_DEFAULT_BIND_ADDR,
    };
    use socket2::{Domain, Protocol, Socket, Type};

    let socket = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    socket.set_only_v6(false)?;
    socket.bind(&MDNS_SOCKET_DEFAULT_BIND_ADDR.into())?;
    let socket = async_io::Async::<std::net::UdpSocket>::new_nonblocking(socket.into())?;
    let v6 = if on.ipv6.is_empty() {
        Err(std::io::ErrorKind::AddrNotAvailable.into())
    } else {
        socket
            .get_ref()
            .join_multicast_v6(&MDNS_IPV6_BROADCAST_ADDR, on.index)
    };
    let v4 = match on.ipv4 {
        Some((ipv4, _)) => socket
            .get_ref()
            .join_multicast_v4(&MDNS_IPV4_BROADCAST_ADDR, &ipv4),
        None => Err(std::io::ErrorKind::AddrNotAvailable.into()),
    };
    match (v6, v4) {
        (Err(v6), Err(v4)) => Err(std::io::Error::new(
            v6.kind(),
            format!("joining mDNS's groups: IPv6 {v6}, IPv4 {v4}"),
        )),
        _ => Ok(socket),
    }
}

/// rs-matter's own mDNS on `socket`, answering as `hostname` with the
/// addresses of `on`, and sending only to the families `on` has.
#[cfg(not(target_os = "macos"))]
pub async fn respond<C: Crypto>(
    socket: &async_io::Async<std::net::UdpSocket>,
    on: &Interface,
    hostname: &str,
    matter: &Matter<'_>,
    crypto: C,
) -> Result<(), Error> {
    use rs_matter::transport::network::mdns::builtin::{BuiltinMdns, Host};

    let ipv4 = on.ipv4.map(|(ip, _)| ip);
    let ipv6: Vec<std::net::Ipv6Addr> = on.ipv6.iter().map(|(ip, _)| *ip).collect();
    BuiltinMdns::new()
        .run(
            socket,
            socket,
            &Host {
                hostname,
                ip: ipv4.unwrap_or(std::net::Ipv4Addr::UNSPECIFIED),
                ipv6: &ipv6,
            },
            ipv4,
            (!ipv6.is_empty()).then_some(on.index),
            matter,
            crypto,
        )
        .await
}

#[cfg(target_os = "macos")]
fn embassy(duration: std::time::Duration) -> embassy_time::Duration {
    embassy_time::Duration::from_millis(u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn container_and_vpn_interfaces_are_left_out() {
        for made in [
            "docker0",
            "br-1a2b",
            "veth12",
            "utun3",
            "wg0",
            "tailscale0",
            "lo",
            "lo0",
        ] {
            assert!(!eligible(made), "{made}");
        }
        for kept in ["eth0", "en0", "enp3s0", "wlan0", "wlp2s0"] {
            assert!(eligible(kept), "{kept}");
        }
    }

    #[test]
    fn an_interface_holds_the_addresses_on_its_networks() {
        let interface = Interface {
            name: "en0".to_string(),
            index: 4,
            ipv4: Some((
                "192.168.1.20".parse().unwrap(),
                "255.255.255.0".parse().unwrap(),
            )),
            ipv6: vec![(
                "fd00:1::20".parse().unwrap(),
                "ffff:ffff:ffff:ffff::".parse().unwrap(),
            )],
        };
        let udp = |text: &str| Address::Udp(text.parse().unwrap());
        assert!(interface.holds(&udp("192.168.1.77:5540")));
        assert!(!interface.holds(&udp("10.0.0.7:5540")));
        assert!(interface.holds(&udp("[::ffff:192.168.1.77]:5540")));
        assert!(interface.holds(&udp("[fd00:1::7]:5540")));
        assert!(!interface.holds(&udp("[fd00:2::7]:5540")));
        assert!(interface.holds(&udp("[fe80::7%4]:5540")));
        assert!(!interface.holds(&udp("[fe80::7%9]:5540")));
    }
}
