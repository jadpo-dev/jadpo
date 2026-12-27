//! Finding devices through a Mac's own mDNS responder, Bonjour: what
//! rs-matter asks for, listed for and deposited as rs-matter's own glue
//! does, but for two things. The addresses behind a device's host name,
//! which the system may take seconds to look up, are looked up on threads
//! of their own ([`Lookups`]), so a name nothing answers for never holds
//! up the controller's; and a browse Bonjour refuses is tried again while
//! its answer is waited for, and never ends finding devices. And the
//! network is asked beside it ([`asking`]), since a browse gives nothing
//! for as long as a device that is gone comes first.

use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use astro_dnssd::{
    DNSServiceBuilder, RegisteredDnsService, Service, ServiceBrowser, ServiceBrowserBuilder,
};
use rs_matter::Matter;
use rs_matter::error::{Error, ErrorCode};
use rs_matter::transport::TransportHost;
use rs_matter::transport::network::MatterLocalService;
use rs_matter::transport::network::mdns::DottedName;
use rs_matter::utils::futures::{select, select3};
use rs_matter::utils::storage;

use super::answer::Answer;
use super::asking::{self, By, Choice, Given};

/// How often Bonjour is asked for what it has found, while it is looked
/// for.
const EVERY: Duration = Duration::from_millis(50);

/// How long until a browse Bonjour refused is tried again.
const AGAIN: Duration = Duration::from_secs(1);

/// How many host names are looked up at once, and how many wait: one past
/// those is left out, as a device that hasn't answered.
const LOOKUPS: usize = 4;
const LOOKUPS_WAITING: usize = 256;

/// The threads that look host names up.
struct Lookups {
    ask: async_channel::Sender<(u64, Service)>,
    found: async_channel::Receiver<(u64, Service, Vec<IpAddr>)>,
    /// The browse names are looked up for now: one asked for an earlier
    /// one is passed over.
    browse: Arc<AtomicU64>,
}

impl Lookups {
    fn start() -> std::io::Result<Lookups> {
        let (ask, asked) = async_channel::bounded::<(u64, Service)>(LOOKUPS_WAITING);
        let (tell, found) = async_channel::bounded(LOOKUPS_WAITING);
        let browse = Arc::new(AtomicU64::new(0));
        for _ in 0..LOOKUPS {
            let (asked, tell, browse) = (asked.clone(), tell.clone(), Arc::clone(&browse));
            // Each ends once `Lookups` is dropped, after the name it is
            // looking up.
            std::thread::Builder::new()
                .name("jadpo-matter-names".to_string())
                .spawn(move || {
                    while let Ok((of, service)) = asked.recv_blocking() {
                        if of != browse.load(Ordering::SeqCst) {
                            continue;
                        }
                        let ips: Vec<IpAddr> = (service.hostname.as_str(), service.port)
                            .to_socket_addrs()
                            .map(|addrs| addrs.map(|addr| addr.ip()).collect())
                            .unwrap_or_default();
                        if tell.send_blocking((of, service, ips)).is_err() {
                            return;
                        }
                    }
                })?;
        }
        Ok(Lookups { ask, found, browse })
    }

    /// Browses for `of`'s services while `wanted`, handing `found` each
    /// that `picks`, with its addresses.
    async fn browse(
        &self,
        of: &str,
        wanted: impl Fn() -> bool,
        picks: impl Fn(&Service) -> bool,
        found: impl Fn(&Service, &[IpAddr]),
    ) {
        let this = self.browse.fetch_add(1, Ordering::SeqCst) + 1;
        let mut browser: Option<ServiceBrowser> = None;
        let mut refused: Option<Instant> = None;
        while wanted() {
            if browser.is_none() && refused.is_none_or(|at| at.elapsed() >= AGAIN) {
                match ServiceBrowserBuilder::new(of).browse() {
                    Ok(begun) => browser = Some(begun),
                    Err(error) => {
                        log::warn!("matter: Bonjour can't look for `{of}`: {error}");
                        refused = Some(Instant::now());
                    }
                }
            }
            // One a turn, as Bonjour gives them, so nothing else the thread
            // runs waits on a network full of them.
            if let Some(browser) = &browser
                && let Ok(service) = browser.recv_timeout(Duration::ZERO)
                && !service.hostname.is_empty()
                && picks(&service)
            {
                let _ = self.ask.try_send((this, service));
            }
            while let Ok((of, service, ips)) = self.found.try_recv() {
                if of == this && !ips.is_empty() {
                    found(&service, &ips);
                }
            }
            embassy_time::Timer::after(super::embassy(EVERY)).await;
        }
    }
}

/// Answers for `matter`'s own services and finds the devices it asks for;
/// ends only when Bonjour won't take a service or the threads that look
/// names up don't start. The network is asked on the interface `only`
/// names, else on every eligible one. The virtual devices of the tests
/// answer through it too.
pub async fn run(matter: &Matter<'_>, only: Option<&str>) -> Result<(), Error> {
    let lookups = Lookups::start().map_err(|_| ErrorCode::StdIoError)?;
    let devices = Lookups::start().map_err(|_| ErrorCode::StdIoError)?;
    let mut services = HashMap::new();
    let mut respond = core::pin::pin!(respond(matter, &mut services));
    let mut resolve = core::pin::pin!(resolve(matter, &lookups, only));
    let mut browse = core::pin::pin!(browse(matter, &devices, only));
    match select3(&mut respond, &mut resolve, &mut browse).await {
        rs_matter::utils::futures::Either3::First(ended) => ended,
        _ => Ok(()),
    }
}

/// Finds each device asked for by its instance's name, a paired one's or
/// that of one found to pair: by asking the network for it, and in what
/// Bonjour lists.
async fn resolve(node: &dyn TransportHost, lookups: &Lookups, only: Option<&str>) {
    let responder = node.transport().mdns_responder();
    let mut given = Given::default();
    loop {
        let service = responder.wait_resolve_request().await;
        let mut name: storage::String<128> = storage::String::new();
        service.instance_name(&mut name);
        let label = name.split('.').next().unwrap_or("").to_string();
        let choice = RefCell::new(Choice::new(Instant::now(), given.last(&name)));
        let gave = RefCell::new(None);
        // What there is to give is given as often as Bonjour is asked.
        let wanted = || {
            if let Some((by, answer)) = choice.borrow().due(Instant::now()) {
                answer.give(|answer| node.transport().try_deposit_mdns_resolve(answer, &[]));
                *gave.borrow_mut() = Some((*by, answer.clone()));
                return false;
            }
            node.transport().mdns_resolve_in_flight()
        };
        let question = asking::question(&name, asking::ALL);
        let mut asked = core::pin::pin!(asking::ask(&question, only, |from, answer| {
            if service.matches_instance(&DottedName(&answer.name)) {
                choice.borrow_mut().hear(By::Responder(from), answer);
            }
        }));
        let mut listed = core::pin::pin!(lookups.browse(
            service.service_type(),
            wanted,
            |found| found.name == label,
            |found, ips| {
                let answer = answer(&name, found, ips);
                choice.borrow_mut().hear(By::Bonjour, answer);
            },
        ));
        select(&mut listed, &mut asked).await;
        if let Some((by, answer)) = gave.take() {
            given.gave(&name, by, answer);
        }
    }
}

/// Finds the devices ready to be paired. The network is asked for those of
/// the kind wanted and Bonjour browses for every one of them; the deposit
/// applies the filter asked for.
async fn browse(node: &dyn TransportHost, lookups: &Lookups, only: Option<&str>) {
    let responder = node.transport().mdns_responder();
    loop {
        let query = responder.wait_browse_request().await;
        let mut of: storage::String<64> = storage::String::new();
        query.service_type(&mut of, true);
        let deposit = |answer: &Answer| {
            answer.give(|answer| node.transport().try_deposit_mdns_browse(answer));
        };
        let question = asking::question(&of, asking::INSTANCES);
        let mut asked = core::pin::pin!(asking::ask(&question, only, |_, answer| deposit(&answer)));
        let mut listed = core::pin::pin!(lookups.browse(
            query.base_service_type(),
            || node.transport().mdns_browse_in_flight(),
            |_| true,
            |found, ips| deposit(&answer(&found.name, found, ips)),
        ));
        select(&mut listed, &mut asked).await;
    }
}

/// What Bonjour found, at `ips`, as the instance `name`.
fn answer(name: &str, found: &Service, ips: &[IpAddr]) -> Answer {
    Answer {
        name: name.to_string(),
        port: found.port,
        addrs: ips.to_vec(),
        texts: found
            .txt_record
            .iter()
            .flatten()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
        scope: scope(found, ips),
    }
}

/// The interface a link-local address of `found` is on, `0` when it has
/// none.
fn scope(found: &Service, ips: &[IpAddr]) -> u32 {
    let link_local = ips
        .iter()
        .any(|ip| matches!(ip, IpAddr::V6(v6) if v6.is_unicast_link_local()));
    found.interface_index.filter(|_| link_local).unwrap_or(0)
}

/// Keeps Bonjour answering for the services the controller has.
async fn respond(
    node: &dyn TransportHost,
    registered: &mut HashMap<MatterLocalService, RegisteredDnsService>,
) -> Result<(), Error> {
    loop {
        node.transport().wait_mdns().await;
        let mut services = HashSet::new();
        node.mdns_services(&mut |service| {
            services.insert(service);
            Ok(())
        })?;
        registered.retain(|service, _| services.contains(service));
        for service in services {
            if let Entry::Vacant(place) = registered.entry(service) {
                let made = register(node, place.key())?;
                place.insert(made);
            }
        }
    }
}

fn register(
    node: &dyn TransportHost,
    service: &MatterLocalService,
) -> Result<RegisteredDnsService, Error> {
    let mut buf = [0u8; 512];
    let (service, _) = service.service(node, &mut buf)?;
    let mut of = format!("{}.{}", service.service, service.protocol);
    for subtype in service.service_subtypes.clone() {
        of.push(',');
        of.push_str(subtype);
    }
    let mut builder = DNSServiceBuilder::new(&of, service.port).with_name(service.name);
    for (key, value) in service.txt_kvs.clone() {
        builder = builder.with_key_value(key.to_string(), value.to_string());
    }
    builder.register().map_err(|error| {
        log::warn!("matter: Bonjour won't answer for the controller: {error}");
        ErrorCode::MdnsError.into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name no one answers for takes the system seconds to give up on,
    /// which the threads wait out and no one else does.
    #[test]
    fn looking_up_a_name_no_one_answers_for_holds_nothing_up() {
        let lookups = Lookups::start().expect("the threads start");
        let service = |name: &str| Service {
            name: name.to_string(),
            regtype: "_matter._tcp".to_string(),
            interface_index: None,
            domain: "local".to_string(),
            event_type: astro_dnssd::ServiceEventType::Added,
            hostname: name.to_string(),
            port: 5540,
            txt_record: None,
        };
        let began = Instant::now();
        for _ in 0..LOOKUPS - 1 {
            let unanswered = service("no-such-matter-device.local.");
            assert!(lookups.ask.try_send((0, unanswered)).is_ok());
        }
        assert!(lookups.ask.try_send((0, service("localhost"))).is_ok());
        assert!(began.elapsed() < Duration::from_millis(500));
        let (_, found, ips) = lookups.found.recv_blocking().expect("a name found");
        assert_eq!(found.name, "localhost");
        assert!(ips.iter().all(IpAddr::is_loopback) && !ips.is_empty());
    }
}
