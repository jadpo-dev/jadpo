//! How the controller finds devices (area 11, "Where it runs"): mDNS, on
//! the network interface `interface:` names or on every interface but
//! loopback and those a container engine, a VPN or Jadpo itself made.
//!
//! - **On a Mac** it is the system's own responder, Bonjour, which holds
//!   port 5353 ([`bonjour`]), and beside it a question of Jadpo's own
//!   (`asking`), since a device that is gone, which Bonjour still lists,
//!   holds up the ones after it. The question goes out on the interfaces
//!   above alone. Bonjour browses every interface.
//! - **On Linux** it is rs-matter's own responder and querier, on port
//!   5353 beside any other mDNS on the machine: one on each interface,
//!   with a socket of its own, so an address that means something only
//!   there keeps its interface ([`Mdns::run`], chunk MT8).
//!
//! With `interface:` an address found that would be reached by another is
//! left out, as a device is paired and each time it is reached after
//! ([`Mdns::place`]): what an answer says of where a device is may be
//! anyone's.

pub(crate) mod answer;
#[cfg(target_os = "macos")]
mod asking;
#[cfg(target_os = "macos")]
pub mod bonjour;

use rs_matter::Matter;
use rs_matter::crypto::Crypto;
use rs_matter::error::Error;
use rs_matter::transport::network::Address;
#[cfg(not(target_os = "macos"))]
use rs_matter::transport::network::NetworkSend;

use crate::controller::embassy;
#[cfg(target_os = "macos")]
pub(crate) use asking::SETTLES;

/// The names of interfaces a container engine or VPN makes, and Jadpo as a
/// Thread border router (`jadpo-thread`'s `border`), which Jadpo leaves out
/// unless `interface:` names one.
const MADE: [&str; 28] = [
    "jadpo",
    "docker",
    "podman",
    "nerdctl",
    "br-",
    "lxc",
    "lxdbr",
    "incusbr",
    "cilium",
    "kube",
    "nodelocaldns",
    "vmnet",
    "vboxnet",
    "veth",
    "virbr",
    "vnet",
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

/// An interface mDNS runs on, and its addresses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    pub index: u32,
    pub ipv4: Option<(std::net::Ipv4Addr, std::net::Ipv4Addr)>,
    pub ipv6: Vec<(std::net::Ipv6Addr, std::net::Ipv6Addr)>,
}

impl Interface {
    /// mDNS's group in each family it has an address in, IPv4 first.
    #[cfg(any(not(target_os = "macos"), test))]
    pub(crate) fn groups(&self) -> Vec<std::net::SocketAddr> {
        use rs_matter::transport::network::mdns::{
            MDNS_IPV4_BROADCAST_ADDR, MDNS_IPV6_BROADCAST_ADDR, MDNS_PORT,
        };
        let v4 = self
            .ipv4
            .map(|_| std::net::SocketAddr::from((MDNS_IPV4_BROADCAST_ADDR, MDNS_PORT)));
        let v6 = (!self.ipv6.is_empty()).then(|| {
            std::net::SocketAddrV6::new(MDNS_IPV6_BROADCAST_ADDR, MDNS_PORT, 0, self.index).into()
        });
        v4.into_iter().chain(v6).collect()
    }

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

    fn is_loopback(&self) -> bool {
        self.ipv4.is_some_and(|(own, _)| own.is_loopback())
            || self.ipv6.iter().any(|(own, _)| own.is_loopback())
    }

    /// Where `addr` is for a connection that names this interface: on its
    /// networks, or, as a Thread device's behind a border router is, on one
    /// the machine's route to which leaves by it, as `leaves_by` says. Only
    /// an IPv6 address means the same on every network, so any other is on
    /// this one's or isn't tried. A loopback interface leads nowhere else,
    /// whatever the route to an address of the machine's own says.
    fn place(
        &self,
        addr: &Address,
        leaves_by: impl FnOnce(std::net::Ipv6Addr) -> std::io::Result<Option<u32>>,
    ) -> Place {
        if self.holds(addr) {
            return Place::Reached;
        }
        let Some(std::net::SocketAddr::V6(v6)) = addr.udp() else {
            return Place::Elsewhere;
        };
        let to = *v6.ip();
        if to.to_ipv4_mapped().is_some()
            || to.is_unicast_link_local()
            || to.is_multicast()
            || to.is_loopback()
            || to.is_unspecified()
            || self.is_loopback()
        {
            return Place::Elsewhere;
        }
        match leaves_by(to) {
            Ok(Some(index)) if index == self.index => Place::Reached,
            Ok(Some(_)) => Place::Elsewhere,
            Ok(None) => Place::Unrouted,
            Err(error) => {
                log::info!(
                    "matter: a device's address isn't tried, since the system didn't say whether {} leads there: {error}",
                    self.name
                );
                Place::Elsewhere
            }
        }
    }
}

/// Where an address a device was found at is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// Reached, and by the interface `interface:` names when it names one.
    Reached,
    /// This machine has no route to it.
    Unrouted,
    /// Reached by another interface than the one named, so never tried.
    Elsewhere,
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
}

/// How often the machine's interfaces are read again, so one plugged in,
/// or given another address, is used from then on.
const READ_AGAIN: std::time::Duration = std::time::Duration::from_secs(15);

impl Mdns {
    /// mDNS on `interface`, or on each of the machine's eligible ones.
    pub fn open(interface: Option<&str>) -> Result<Mdns, String> {
        let found = interfaces(interface)?;
        Ok(Mdns {
            only: interface.and(found.into_iter().next()),
        })
    }

    /// mDNS on no interface yet, for a machine with none that reaches its
    /// devices through a radio of its own (chunk MT13).
    pub(crate) fn nowhere() -> Mdns {
        Mdns { only: None }
    }

    /// Runs as [`Mdns::run`] does, and while the machine has no interface
    /// takes each search under way, for the devices of `radio`.
    pub(crate) async fn run_beside<C: Crypto>(
        &self,
        radio: &crate::mesh::Carrier,
        matter: &Matter<'_>,
        crypto: C,
    ) -> Result<(), Error> {
        let named = self.only.as_ref().map(|only| only.name.as_str());
        if radio.is_there() && interfaces(named).is_err() {
            let responder = matter.transport().mdns_responder();
            let mut resolves = core::pin::pin!(async {
                loop {
                    responder.wait_resolve_request().await;
                }
            });
            let mut browses = core::pin::pin!(async {
                loop {
                    responder.wait_browse_request().await;
                }
            });
            let mut plugged = core::pin::pin!(async {
                while interfaces(named).is_err() {
                    embassy_time::Timer::after(embassy(READ_AGAIN)).await;
                }
            });
            let _: rs_matter::utils::futures::Either3<(), (), ()> =
                rs_matter::utils::futures::select3(&mut resolves, &mut browses, &mut plugged).await;
        }
        self.run(matter, crypto).await
    }

    /// Whether a device found at `addr` is to be tried there. The named
    /// interface's addresses are read each time, since they change under a
    /// controller that runs for long.
    pub(crate) fn place(&self, addr: &Address) -> Place {
        let place = match &self.only {
            None => Place::Reached,
            Some(only) => interfaces(Some(&only.name))
                .ok()
                .and_then(|now| now.into_iter().next())
                .as_ref()
                .unwrap_or(only)
                .place(addr, crate::route::leaves_by),
        };
        if place == Place::Reached && !crate::route::routable(addr) {
            return Place::Unrouted;
        }
        place
    }

    #[cfg(target_os = "macos")]
    pub async fn run<C: Crypto>(&self, matter: &Matter<'_>, _crypto: C) -> Result<(), Error> {
        bonjour::run(matter, self.only.as_ref().map(|only| only.name.as_str())).await
    }

    /// rs-matter's mDNS on each interface, each question asked on all of
    /// them ([`Asking`]) and each answer taken where it came. It starts
    /// over when the machine's interfaces change; one that can't be used is
    /// left out, and it ends when none can.
    #[cfg(not(target_os = "macos"))]
    pub async fn run<C: Crypto>(&self, matter: &Matter<'_>, crypto: C) -> Result<(), Error> {
        use rs_matter::error::ErrorCode;

        let mut suffix = [0u8; 4];
        let _ = getrandom::fill(&mut suffix);
        let hostname = format!("JADPO{:08X}", u32::from_le_bytes(suffix));
        let named = self.only.as_ref().map(|only| only.name.as_str());
        loop {
            let found = interfaces(named).map_err(|why| {
                log::warn!("matter: mDNS can't start: {why}");
                ErrorCode::StdIoError
            })?;
            let open: Vec<Open> = found
                .iter()
                .filter_map(|on| match socket(on) {
                    Ok(socket) => Some(Open {
                        on: on.clone(),
                        socket,
                    }),
                    Err(error) => {
                        log::warn!("matter: mDNS on {} can't start: {error}", on.name);
                        None
                    }
                })
                .collect();
            let mut running: Vec<_> = (0..open.len())
                .filter_map(|at| {
                    let own = open.get(at)?;
                    let asking = Asking { open: &open, own };
                    Some(Box::pin(answer(
                        asking,
                        &own.socket,
                        &own.on,
                        &hostname,
                        matter,
                        &crypto,
                    )))
                })
                .collect();
            if running.is_empty() {
                return Err(ErrorCode::StdIoError.into());
            }
            // Resolves once the last has ended.
            let mut all = core::pin::pin!(core::future::poll_fn(|cx| {
                running.retain_mut(|one| one.as_mut().poll(cx).is_pending());
                match running.len() {
                    0 => core::task::Poll::Ready(()),
                    _ => core::task::Poll::Pending,
                }
            }));
            loop {
                let mut read = core::pin::pin!(async {
                    async_io::Timer::after(READ_AGAIN).await;
                });
                match rs_matter::utils::futures::select(&mut all, &mut read).await {
                    rs_matter::utils::futures::Either::First(()) => {
                        return Err(ErrorCode::StdIoError.into());
                    }
                    rs_matter::utils::futures::Either::Second(()) => {}
                }
                // An interface list that can't be read, or is empty for a
                // moment, changes nothing yet.
                if interfaces(named).is_ok_and(|now| now != found) {
                    break;
                }
            }
        }
    }
}

/// An interface's mDNS socket.
#[cfg(not(target_os = "macos"))]
struct Open {
    on: Interface,
    socket: async_io::Async<std::net::UdpSocket>,
}

/// The way out of one interface's mDNS. rs-matter hands each question to
/// one responder of the several running, so a question goes out on every
/// interface; what it says of itself goes out on its own.
#[cfg(not(target_os = "macos"))]
struct Asking<'a> {
    open: &'a [Open],
    own: &'a Open,
}

#[cfg(not(target_os = "macos"))]
impl NetworkSend for Asking<'_> {
    async fn send_to(&mut self, data: &[u8], addr: Address) -> Result<(), Error> {
        if !question(data) {
            return NetworkSend::send_to(&mut &self.own.socket, data, addr).await;
        }
        // rs-matter asks once in each family the interface has: the first
        // time does for all.
        if addr.udp() != self.own.on.groups().first().copied() {
            return Ok(());
        }
        let mut sent = Err(rs_matter::error::ErrorCode::NoNetworkInterface.into());
        for open in self.open {
            for group in open.on.groups() {
                match NetworkSend::send_to(&mut &open.socket, data, Address::Udp(group)).await {
                    Ok(()) => sent = Ok(()),
                    Err(error) => log::info!(
                        "matter: an mDNS question on {} didn't go: {:?}",
                        open.on.name,
                        error.code()
                    ),
                }
            }
        }
        sent
    }
}

/// Whether an mDNS message asks something, by its header's QR bit.
#[cfg(any(not(target_os = "macos"), test))]
fn question(message: &[u8]) -> bool {
    message.get(2).is_some_and(|flags| flags & 0x80 == 0)
}

/// The socket rs-matter's own mDNS runs on, on Linux: port 5353 beside any
/// other mDNS on the machine, in the multicast groups of either family the
/// interface `on` has, since a machine may have only one. It sends to the
/// groups on `on` and hears them from there alone, whatever other sockets
/// of the machine have joined. The virtual devices of the tests open theirs
/// here too, so they meet the controller on the interface they chose (chunk
/// MT3).
#[cfg(not(target_os = "macos"))]
pub fn socket(on: &Interface) -> std::io::Result<async_io::Async<std::net::UdpSocket>> {
    use rs_matter::transport::network::mdns::{
        MDNS_IPV4_BROADCAST_ADDR, MDNS_IPV6_BROADCAST_ADDR, MDNS_SOCKET_DEFAULT_BIND_ADDR,
    };
    use socket2::{Domain, Protocol, Socket, Type};

    let socket = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
    // `new_nonblocking` below takes it as it is, and a read that waited
    // would stop its whole thread.
    socket.set_nonblocking(true)?;
    socket.set_reuse_address(true)?;
    socket.set_only_v6(false)?;
    // Left at the system's default where it refuses: the machine's own
    // choice of interface, as before there were several.
    #[cfg(target_os = "linux")]
    let _ = (
        socket.set_multicast_all_v4(false),
        socket.set_multicast_all_v6(false),
    );
    if let Some((ipv4, _)) = on.ipv4 {
        let _ = socket.set_multicast_if_v4(&ipv4);
    }
    let _ = socket.set_multicast_if_v6(on.index);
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
    answer(socket, socket, on, hostname, matter, crypto).await
}

/// rs-matter's mDNS for `on`, out through `send` and in from `socket`.
#[cfg(not(target_os = "macos"))]
async fn answer<S: rs_matter::transport::network::NetworkSend, C: Crypto>(
    send: S,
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
            send,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn container_and_vpn_interfaces_are_left_out() {
        for made in [
            "docker0",
            "podman1",
            "lxdbr0",
            "cilium_host",
            "br-1a2b",
            "veth12",
            "utun3",
            "wg0",
            "tailscale0",
            "jadpo0",
            "lo",
            "lo0",
        ] {
            assert!(!eligible(made), "{made}");
        }
        for kept in ["eth0", "en0", "enp3s0", "wlan0", "wlp2s0", "br0", "bond0"] {
            assert!(eligible(kept), "{kept}");
        }
    }

    #[test]
    fn a_question_is_told_from_an_answer() {
        assert!(question(&[0, 0, 0x00, 0]));
        assert!(!question(&[0, 0, 0x84, 0]));
        assert!(!question(&[0, 0]));
    }

    #[test]
    fn an_interface_is_asked_in_each_family_it_has() {
        let mut interface = Interface {
            name: "eth0".to_string(),
            index: 7,
            ipv4: Some((
                "192.0.2.20".parse().unwrap(),
                "255.255.255.0".parse().unwrap(),
            )),
            ipv6: Vec::new(),
        };
        assert_eq!(
            interface.groups(),
            ["224.0.0.251:5353".parse::<std::net::SocketAddr>().unwrap()]
        );
        interface.ipv6 = vec![(
            "fe80::20".parse().unwrap(),
            "ffff:ffff:ffff:ffff::".parse().unwrap(),
        )];
        interface.ipv4 = None;
        assert_eq!(
            interface.groups(),
            ["[ff02::fb%7]:5353".parse::<std::net::SocketAddr>().unwrap()]
        );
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

    /// A Thread device's address, behind a border router, is on none of the
    /// machine's own networks.
    #[test]
    fn an_address_off_the_interfaces_networks_is_tried_when_its_route_leaves_by_it() {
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
        let place = |text: &str, route: std::io::Result<Option<u32>>| {
            interface.place(&Address::Udp(text.parse().unwrap()), |_| route)
        };
        let thread = "[fd00:2::7]:5540";
        assert_eq!(place(thread, Ok(Some(4))), Place::Reached);
        assert_eq!(place(thread, Ok(Some(9))), Place::Elsewhere);
        assert_eq!(place(thread, Ok(None)), Place::Unrouted);
        let refused = Err(std::io::ErrorKind::PermissionDenied.into());
        assert_eq!(place(thread, refused), Place::Elsewhere);
        // These are on the interface's own networks or aren't tried,
        // whatever a route says.
        for (on, off) in [
            ("192.168.1.77:5540", "10.0.0.7:5540"),
            ("[::ffff:192.168.1.77]:5540", "[::ffff:10.0.0.7]:5540"),
            ("[fe80::7%4]:5540", "[fe80::7%9]:5540"),
        ] {
            assert_eq!(place(on, Ok(Some(9))), Place::Reached, "{on}");
            assert_eq!(place(off, Ok(Some(4))), Place::Elsewhere, "{off}");
        }
        let loopback = Interface {
            ipv6: vec![(std::net::Ipv6Addr::LOCALHOST, u128::MAX.into())],
            ..interface.clone()
        };
        let own = Address::Udp(thread.parse().unwrap());
        assert_eq!(loopback.place(&own, |_| Ok(Some(4))), Place::Elsewhere);
        for never in ["[::1]:5540", "[::]:5540", "[ff05::1]:5540"] {
            assert_eq!(place(never, Ok(Some(4))), Place::Elsewhere, "{never}");
        }
    }
}
