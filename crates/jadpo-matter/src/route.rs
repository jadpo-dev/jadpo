//! The route check (area 11, "Through a border router on your
//! network"; chunk MT3): a Thread device behind a border router is reached
//! over IPv6 by the route the border router announces, and a machine that
//! doesn't take the route has none. Whether it has one is asked of the
//! system itself, by connecting a UDP socket, which sends nothing.

use rs_matter::transport::network::Address;

/// What a machine needs to take a border router's routes, as the log and
/// `jadpo matter devices show` name it.
#[cfg(target_os = "linux")]
pub const ADVICE: &str = "on Linux the machine takes a border router's routes with the interface's `accept_ra` at 1, or 2 when it forwards packets, and `accept_ra_rt_info_max_plen` at 64";

#[cfg(not(target_os = "linux"))]
pub const ADVICE: &str = "the machine takes a border router's routes from its router advertisements, so it must be on the same network as the border router";

/// Whether this machine has a route to `addr`.
pub fn routable(addr: &Address) -> bool {
    let Some(addr) = addr.udp() else {
        return false;
    };
    let addr = match addr {
        std::net::SocketAddr::V6(v6) => match v6.ip().to_ipv4_mapped() {
            Some(v4) => std::net::SocketAddr::from((v4, v6.port())),
            None => addr,
        },
        std::net::SocketAddr::V4(_) => addr,
    };
    let local: std::net::SocketAddr = match addr {
        std::net::SocketAddr::V4(_) => (std::net::Ipv4Addr::UNSPECIFIED, 0).into(),
        std::net::SocketAddr::V6(_) => (std::net::Ipv6Addr::UNSPECIFIED, 0).into(),
    };
    std::net::UdpSocket::bind(local)
        .and_then(|socket| socket.connect(addr))
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loopback_address_is_routable() {
        assert!(routable(&Address::Udp("127.0.0.1:5540".parse().unwrap())));
        assert!(routable(&Address::Udp(
            "[::ffff:127.0.0.1]:5540".parse().unwrap()
        )));
    }
}
