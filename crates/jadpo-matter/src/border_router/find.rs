//! Finding border routers over mDNS (RFC 6762): those that take a one-time
//! code now, which answer for `_meshcop-e._udp` for as long as they show
//! one ([`find`]), and every one on the network, which answers for
//! `_meshcop._udp` with the name of its Thread network ([`networks`]).
//!
//! On Linux this asks and listens on the socket [`crate::mdns`] opens on
//! each interface; a Mac's own responder, Bonjour, is asked there. Every
//! name and address is a stranger's: names are kept bounded and without
//! control characters, and an address is only somewhere to try, since
//! nothing is believed of a border router until its session is open.

use std::net::{IpAddr, SocketAddr, SocketAddrV6};
use std::time::Duration;

/// How long border routers are looked for when none answers.
const SEARCH: Duration = Duration::from_secs(10);

/// How long the rest have to answer once one has, when none is named.
const SETTLE: Duration = Duration::from_millis(1500);

/// How long every border router is looked for when none answers: each says
/// what it is all the time, so one that is there answers in a moment.
const LISTING: Duration = Duration::from_secs(3);

/// The most border routers kept, and the most addresses tried of each.
const ROUTERS: usize = 32;
const ADDRESSES: usize = 4;

/// The most characters of a name kept: the bytes a DNS label may have.
const NAME_MAX: usize = 63;

/// The most characters of a Thread network's name kept: Thread allows it
/// 16 bytes.
const NETWORK_MAX: usize = 16;

/// A border router that takes a one-time code now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The name it gives itself, without control characters.
    pub name: String,
    /// Where it takes the code, the likeliest first.
    pub addresses: Vec<SocketAddr>,
}

/// A border router on the network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BorderRouter {
    /// The name it gives itself, without control characters.
    pub name: String,
    /// The name of the Thread network it is on, without control
    /// characters, when it gives one.
    pub network: Option<String>,
}

/// The border routers on the network, by name: those that answer within a
/// moment of the first, and within three seconds whatever happens.
pub fn networks() -> Result<Vec<BorderRouter>, String> {
    let mut found = system::networks(LISTING, SETTLE)?;
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

/// Keeps the border router `name`, on `network` if it says so, in `found`.
fn keep_on(found: &mut Vec<BorderRouter>, name: &str, network: Option<String>) {
    if let Some(one) = found.iter_mut().find(|one| one.name == name) {
        one.network = network.or(one.network.take());
    } else if found.len() < ROUTERS {
        found.push(BorderRouter {
            name: name.to_string(),
            network,
        });
    }
}

/// The border routers on the network that take a one-time code now, by
/// name. The search ends as soon as the one `named` answers, a moment
/// after the first does when none is named, and after ten seconds
/// whatever happens.
pub fn find(named: Option<&str>) -> Result<Vec<Found>, String> {
    let settle = if named.is_some() { SEARCH } else { SETTLE };
    let mut found = system::look(SEARCH, settle, |found| {
        named.is_some_and(|named| found.iter().any(|one| one.is(named)))
    })?;
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

impl Found {
    /// Whether `named` is its name; as DNS compares them, whatever the
    /// case.
    pub fn is(&self, named: &str) -> bool {
        self.name.eq_ignore_ascii_case(named.trim())
    }
}

/// Keeps an address of the border router `name` in `found`.
fn keep(found: &mut Vec<Found>, name: &str, address: SocketAddr) {
    let ip = address.ip();
    if address.port() == 0 || ip.is_unspecified() || ip.is_multicast() || ip.is_loopback() {
        return;
    }
    let at = match found.iter().position(|one| one.name == name) {
        Some(at) => at,
        None if found.len() < ROUTERS => {
            found.push(Found {
                name: name.to_string(),
                addresses: Vec::new(),
            });
            found.len() - 1
        }
        None => return,
    };
    if let Some(one) = found.get_mut(at)
        && !one.addresses.contains(&address)
        && one.addresses.len() < ADDRESSES
    {
        one.addresses.push(address);
    }
}

/// The most border routers kept, and the most addresses of each, for the
/// tests and the fuzz target.
#[doc(hidden)]
pub fn addresses_kept() -> (usize, usize) {
    (ROUTERS, ADDRESSES)
}

/// The likeliest first: IPv4, then IPv6 a router may carry, then an
/// address of one link alone.
fn likeliest(address: &SocketAddr) -> u8 {
    match address {
        SocketAddr::V4(_) => 0,
        SocketAddr::V6(v6) if !v6.ip().is_unicast_link_local() => 1,
        SocketAddr::V6(_) => 2,
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::time::Instant;

    use astro_dnssd::{BrowseError, Service, ServiceBrowserBuilder, ServiceEventType};

    use super::{BorderRouter, Duration, Found, NAME_MAX, NETWORK_MAX, keep, keep_on, likeliest};
    use crate::device::cleaned;

    /// How long Bonjour may take to look a border router's addresses up.
    const LOOKUP: Duration = Duration::from_secs(2);

    /// Browses for `service` with Bonjour, giving `take` each that comes
    /// and goes with its name, until it says that is enough, or `settle`
    /// after it first has any, or for `search`.
    fn browse(
        service: &str,
        search: Duration,
        settle: Duration,
        mut take: impl FnMut(Service, String) -> Has,
    ) -> Result<(), String> {
        let browser = ServiceBrowserBuilder::new(service)
            .browse()
            .map_err(|error| format!("Bonjour can't look for border routers: {error}"))?;
        let mut until = Instant::now() + search;
        let mut any = false;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            let service = match browser.recv_timeout(left) {
                Ok(service) => service,
                Err(BrowseError::Timeout) => return Ok(()),
                Err(error) => {
                    return Err(format!("Bonjour can't look for border routers: {error}"));
                }
            };
            let Some(name) = cleaned(&service.name, NAME_MAX) else {
                continue;
            };
            match take(service, name) {
                Has::Enough => return Ok(()),
                Has::Some if !any => {
                    any = true;
                    until = until.min(Instant::now() + settle);
                }
                Has::Some | Has::None => {}
            }
        }
    }

    /// What a search has so far.
    enum Has {
        None,
        Some,
        Enough,
    }

    /// Those that take a one-time code, until `enough` or as [`browse`]
    /// ends.
    pub fn look(
        search: Duration,
        settle: Duration,
        enough: impl Fn(&[Found]) -> bool,
    ) -> Result<Vec<Found>, String> {
        let mut found: Vec<Found> = Vec::new();
        browse("_meshcop-e._udp", search, settle, |service, name| {
            match service.event_type {
                ServiceEventType::Removed => found.retain(|one| one.name != name),
                ServiceEventType::Added if service.hostname.is_empty() => {}
                ServiceEventType::Added => {
                    let mut addresses = service.resolve_socket_addrs(LOOKUP).unwrap_or_default();
                    addresses.sort_by_key(likeliest);
                    for address in addresses {
                        keep(&mut found, &name, address);
                    }
                }
            }
            match &found[..] {
                [] => Has::None,
                found if enough(found) => Has::Enough,
                _ => Has::Some,
            }
        })?;
        Ok(found)
    }

    /// Every one, as [`browse`] ends.
    pub fn networks(search: Duration, settle: Duration) -> Result<Vec<BorderRouter>, String> {
        let mut found: Vec<BorderRouter> = Vec::new();
        browse("_meshcop._udp", search, settle, |service, name| {
            match service.event_type {
                ServiceEventType::Removed => found.retain(|one| one.name != name),
                ServiceEventType::Added => {
                    let said = service.txt_record.iter().flatten();
                    let network = said
                        .filter(|(key, _)| key.eq_ignore_ascii_case("nn"))
                        .find_map(|(_, value)| cleaned(value, NETWORK_MAX));
                    keep_on(&mut found, &name, network);
                }
            }
            match found[..] {
                [] => Has::None,
                _ => Has::Some,
            }
        })?;
        Ok(found)
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use std::net::UdpSocket;
    use std::time::Instant;

    use async_io::{Async, Timer};
    use rs_matter::transport::network::Address;

    use super::{BorderRouter, Duration, Found, Seen, keep, keep_on};
    use crate::mdns::{Interface, interfaces, socket};

    /// When the question is asked again, after the first time.
    const AGAIN: [Duration; 3] = [
        Duration::from_secs(1),
        Duration::from_secs(3),
        Duration::from_secs(6),
    ];

    /// The longest mDNS message (RFC 6762, section 17).
    const MESSAGE: usize = 9000;

    struct Open {
        on: Interface,
        socket: Async<UdpSocket>,
        seen: Seen,
    }

    /// Those that take a one-time code, until `enough` or as [`asked`]
    /// ends.
    pub fn look(
        search: Duration,
        settle: Duration,
        enough: impl Fn(&[Found]) -> bool,
    ) -> Result<Vec<Found>, String> {
        everywhere(Seen::default, search, settle, found, enough)
    }

    /// Every one, as [`asked`] ends.
    pub fn networks(search: Duration, settle: Duration) -> Result<Vec<BorderRouter>, String> {
        everywhere(Seen::of_networks, search, settle, on_networks, |_| false)
    }

    fn everywhere<T>(
        seen: fn() -> Seen,
        search: Duration,
        settle: Duration,
        found: fn(&[Open]) -> Vec<T>,
        enough: impl Fn(&[T]) -> bool,
    ) -> Result<Vec<T>, String> {
        let mut why = String::new();
        let mut open: Vec<Open> = Vec::new();
        for on in interfaces(None)? {
            match socket(&on) {
                Ok(socket) => open.push(Open {
                    on,
                    socket,
                    seen: seen(),
                }),
                Err(error) => why = format!("mDNS on {} can't start: {error}", on.name),
            }
        }
        if open.is_empty() {
            return Err(why);
        }
        futures_lite::future::block_on(asked(&mut open, search, settle, found, enough))
    }

    /// Asks on every interface until `enough` of what `found` gives, or
    /// `settle` after the first is found, or for `search`.
    async fn asked<T>(
        open: &mut [Open],
        search: Duration,
        settle: Duration,
        found: fn(&[Open]) -> Vec<T>,
        enough: impl Fn(&[T]) -> bool,
    ) -> Result<Vec<T>, String> {
        let began = Instant::now();
        let mut until = began + search;
        let mut asks = core::iter::once(Duration::ZERO).chain(AGAIN);
        let mut ask = asks.next();
        let mut buffer = vec![0; MESSAGE];
        loop {
            let now = Instant::now();
            if ask.is_some_and(|at| now >= began + at) {
                ask = asks.next();
                if !question(open).await {
                    return Err(
                        "no question could be sent on any of this machine's network interfaces"
                            .to_string(),
                    );
                }
            }
            if now >= until {
                return Ok(found(open));
            }
            let next = ask.map_or(until, |at| until.min(began + at));
            let heard =
                futures_lite::future::or(async { Some(hear(open, &mut buffer).await) }, async {
                    Timer::at(next).await;
                    None
                })
                .await;
            let Some((at, length)) = heard else {
                continue;
            };
            let Some(one) = open.get_mut(at) else {
                continue;
            };
            let before = one.seen.missing();
            one.seen.read(buffer.get(..length).unwrap_or_default());
            // A border router whose host or addresses the answer left out
            // is asked for them now rather than at the next turn.
            if one.seen.missing() > before {
                question(open).await;
            }
            let found = found(open);
            if enough(&found) {
                return Ok(found);
            }
            if !found.is_empty() {
                until = until.min(Instant::now() + settle);
            }
        }
    }

    /// Sends each interface's questions to mDNS's groups on it; whether any
    /// went.
    async fn question(open: &[Open]) -> bool {
        let mut sent = false;
        for one in open {
            let questions = one.seen.questions();
            for group in one.on.groups() {
                sent |= one.socket.send_to(&questions, group).await.is_ok();
            }
        }
        sent
    }

    /// The next message from a neighbour's own mDNS (RFC 6762, sections 6
    /// and 11): the interface's place and the message's length.
    async fn hear(open: &[Open], buffer: &mut [u8]) -> (usize, usize) {
        core::future::poll_fn(|cx| {
            for (at, one) in open.iter().enumerate() {
                loop {
                    match one.socket.get_ref().recv_from(buffer) {
                        Ok((length, from)) => {
                            if from.port() == 5353 && one.on.holds(&Address::Udp(from)) {
                                return core::task::Poll::Ready((at, length));
                            }
                        }
                        // Nothing waits; the socket wakes this when
                        // something does.
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            match one.socket.poll_readable(cx) {
                                core::task::Poll::Ready(Ok(())) => {}
                                _ => break,
                            }
                        }
                        Err(_) => break,
                    }
                }
            }
            core::task::Poll::Pending
        })
        .await
    }

    fn found(open: &[Open]) -> Vec<Found> {
        let mut found = Vec::new();
        for one in open {
            for (name, address) in one.seen.addresses(one.on.index) {
                keep(&mut found, &name, address);
            }
        }
        found
    }

    fn on_networks(open: &[Open]) -> Vec<BorderRouter> {
        let mut found = Vec::new();
        for one in open {
            for router in one.seen.border_routers() {
                keep_on(&mut found, &router.name, router.network);
            }
        }
        found
    }
}

/// A DNS name as a message writes it without compression, in lower case,
/// so names compare as DNS compares them.
type Name = Vec<u8>;

/// `_meshcop-e._udp.local`.
const SERVICE: &[u8] = b"\x0a_meshcop-e\x04_udp\x05local\x00";

/// `_meshcop._udp.local`.
const NETWORKS: &[u8] = b"\x08_meshcop\x04_udp\x05local\x00";

/// How many of a message's records are read.
const RECORDS: usize = 128;

/// The most questions asked at once.
const QUESTIONS: usize = 16;

const A: u16 = 1;
const PTR: u16 = 12;
const TXT: u16 = 16;
const AAAA: u16 = 28;
const SRV: u16 = 33;

/// What has been heard of the border routers on one interface: those that
/// take a one-time code, or with [`Seen::of_networks`] every one.
#[derive(Debug, Default)]
pub struct Seen {
    routers: Vec<Router>,
    networks: bool,
}

#[derive(Debug)]
struct Router {
    /// Its whole name, the service's after its own.
    name: Name,
    shown: String,
    /// The port it takes a code on, and its host.
    at: Option<(u16, Name)>,
    addresses: Vec<IpAddr>,
    /// What it says of its network, once it has: the name, if it gave one.
    network: Option<Option<String>>,
}

impl Seen {
    /// For every border router, and the network each is on.
    pub fn of_networks() -> Seen {
        Seen {
            networks: true,
            ..Seen::default()
        }
    }

    fn service(&self) -> &'static [u8] {
        if self.networks { NETWORKS } else { SERVICE }
    }

    /// Reads an mDNS message; one that isn't an answer says nothing.
    pub fn read(&mut self, message: &[u8]) {
        let _ = self.answer(message);
    }

    fn answer(&mut self, message: &[u8]) -> Option<()> {
        use domain::base::iana::Rtype;
        use domain::base::{Message, ParsedName};
        use domain::rdata::{A, Aaaa, Ptr, Srv, Txt};

        let message = Message::from_octets(message).ok()?;
        if !message.header().qr() {
            return None;
        }
        // The service's instances, then their hosts, then those hosts'
        // addresses, whatever order the message has them in.
        let instances = &[Rtype::SRV, Rtype::TXT];
        for wanted in [&[Rtype::PTR][..], instances, &[Rtype::A, Rtype::AAAA]] {
            for (record, _) in message.iter().filter_map(Result::ok).take(RECORDS) {
                // The top bit of the class says to forget what was heard
                // before (RFC 6762, section 10.2).
                if !wanted.contains(&record.rtype()) || record.class().to_int() & 0x7fff != 1 {
                    continue;
                }
                let owner = name(&record.owner());
                let gone = record.ttl().as_secs() == 0;
                if let Ok(Some(to)) = record.to_record::<Ptr<ParsedName<_>>>() {
                    if owner == self.service() {
                        self.router(to.data().ptrdname(), gone);
                    }
                } else if let Ok(Some(to)) = record.to_record::<Srv<ParsedName<_>>>() {
                    if let Some(router) = self.routers.iter_mut().find(|it| it.name == owner) {
                        let at = (to.data().port(), name(to.data().target()));
                        if router.at.as_ref() != Some(&at) {
                            router.addresses.clear();
                        }
                        router.at = (!gone).then_some(at);
                    }
                } else if let Ok(Some(to)) = record.to_record::<Txt<_>>() {
                    if let Some(router) = self.routers.iter_mut().find(|it| it.name == owner) {
                        router.network = (!gone).then(|| network(to.data().iter()));
                    }
                } else if let Ok(Some(to)) = record.to_record::<A>() {
                    self.address(&owner, IpAddr::V4(to.data().addr()), gone);
                } else if let Ok(Some(to)) = record.to_record::<Aaaa>() {
                    self.address(&owner, IpAddr::V6(to.data().addr()), gone);
                }
            }
        }
        Some(())
    }

    /// Keeps, or forgets, the border router `instance` names.
    fn router<Octets: AsRef<[u8]>>(
        &mut self,
        instance: &domain::base::ParsedName<Octets>,
        gone: bool,
    ) {
        let whole = name(instance);
        let label = instance.first().as_slice();
        if whole.get(label.len() + 1..) != Some(self.service()) {
            return;
        }
        if gone {
            self.routers.retain(|router| router.name != whole);
            return;
        }
        let known = self.routers.iter().any(|router| router.name == whole);
        if known || self.routers.len() >= ROUTERS {
            return;
        }
        let Some(shown) = crate::device::cleaned(&String::from_utf8_lossy(label), NAME_MAX) else {
            return;
        };
        self.routers.push(Router {
            name: whole,
            shown,
            at: None,
            addresses: Vec::new(),
            network: None,
        });
    }

    fn address(&mut self, host: &[u8], address: IpAddr, gone: bool) {
        for router in &mut self.routers {
            if router.at.as_ref().is_none_or(|(_, at)| at != host) {
                continue;
            }
            if gone {
                router.addresses.retain(|known| *known != address);
            } else if !router.addresses.contains(&address) && router.addresses.len() < 2 * ADDRESSES
            {
                router.addresses.push(address);
            }
        }
    }

    /// How many border routers' hosts or addresses, or networks, aren't
    /// known yet.
    pub fn missing(&self) -> usize {
        let lacks = |router: &&Router| match self.networks {
            true => router.network.is_none(),
            false => router.at.is_none() || router.addresses.is_empty(),
        };
        self.routers.iter().filter(lacks).count()
    }

    /// Each border router and its network, for [`Seen::of_networks`].
    pub fn border_routers(&self) -> Vec<BorderRouter> {
        let shown = |router: &Router| BorderRouter {
            name: router.shown.clone(),
            network: router.network.clone().flatten(),
        };
        self.routers.iter().map(shown).collect()
    }

    /// The message that asks for the service, and for what is missing.
    pub fn questions(&self) -> Vec<u8> {
        let mut asked: Vec<(&[u8], u16)> = vec![(self.service(), PTR)];
        for router in &self.routers {
            match &router.at {
                _ if self.networks => {
                    if router.network.is_none() {
                        asked.push((&router.name, TXT));
                    }
                }
                None => asked.push((&router.name, SRV)),
                Some((_, host)) if router.addresses.is_empty() => {
                    asked.extend([(host.as_slice(), A), (host.as_slice(), AAAA)]);
                }
                Some(_) => {}
            }
        }
        asked.truncate(QUESTIONS);
        let mut out = vec![0; 4];
        out.extend_from_slice(&super::wire::u16(asked.len()));
        out.extend_from_slice(&[0; 6]);
        for (name, kind) in asked {
            out.extend_from_slice(name);
            out.extend_from_slice(&kind.to_be_bytes());
            // Class `IN`, answered to the group.
            out.extend_from_slice(&[0, 1]);
        }
        out
    }

    /// Each border router's name and where it takes a code, the likeliest
    /// first; `interface` is the one a link-local address is on.
    pub fn addresses(&self, interface: u32) -> Vec<(String, SocketAddr)> {
        let mut out = Vec::new();
        for router in &self.routers {
            let Some((port, _)) = router.at else {
                continue;
            };
            let mut own: Vec<SocketAddr> = router
                .addresses
                .iter()
                .map(|address| match address {
                    IpAddr::V6(v6) if v6.is_unicast_link_local() => {
                        SocketAddrV6::new(*v6, port, 0, interface).into()
                    }
                    address => (*address, port).into(),
                })
                .collect();
            own.sort_by_key(likeliest);
            out.extend(
                own.into_iter()
                    .map(|address| (router.shown.clone(), address)),
            );
        }
        out
    }
}

/// The network's name in what a border router says of itself, `nn=<name>`
/// (RFC 6763, section 6; Thread names the key).
fn network<'a>(mut said: impl Iterator<Item = &'a [u8]>) -> Option<String> {
    said.find_map(|one| {
        let (key, value) = one.split_at_checked(3)?;
        key.eq_ignore_ascii_case(b"nn=")
            .then(|| crate::device::cleaned(&String::from_utf8_lossy(value), NETWORK_MAX))
            .flatten()
    })
}

fn name<Octets: AsRef<[u8]>>(name: &domain::base::ParsedName<Octets>) -> Name {
    let mut out = Name::new();
    for label in name.iter() {
        // A label is at most 63 bytes, and a name 255.
        out.push(u8::try_from(label.len()).unwrap_or(0));
        out.extend(label.as_slice().iter().map(u8::to_ascii_lowercase));
    }
    out
}
