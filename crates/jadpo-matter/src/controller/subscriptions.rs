//! What devices report (area 11, "What devices report" and
//! "Subscriptions"; chunk MT6).
//!
//! Each device the runtime has the controller watch
//! ([`super::Handle::watch`]) has a task of its own, which keeps one
//! subscription on it:
//!
//! 1. It opens the device's operational session, or takes the one there
//!    is, and subscribes on every endpoint to each cluster it was given,
//!    with the descriptor and basic information clusters. The device
//!    first reports the whole state, then says the longest it will go
//!    without a report, which may be longer than was asked.
//! 2. Later reports come on exchanges the device opens, which
//!    [`Node::listen`] answers and hands to the device's task. One that
//!    says nothing, sent so the subscription doesn't lapse, is only noted.
//! 3. A subscription lapses when its session is gone or no report comes in
//!    the longest time and a little more. It is opened again at once, on
//!    the old session and then, when that doesn't answer, on a new one.
//! 4. A device that doesn't answer a new session is tried again after a
//!    wait, at a random point within one second, then two, and so on to a
//!    minute, and is unreachable once a try has failed and its longest
//!    time has passed since it was last heard.
//! 5. A device that is reset, or removed from the fabric by another app,
//!    says so with its basic information's `Leave` event, which is
//!    subscribed to as well. It has left once it then doesn't answer a new
//!    session; so has one that answers that it holds none of the fabric's
//!    certificates.
//!
//! Every task runs on the controller's own thread, polled together: they
//! share its one waker, as rs-matter's timer queue needs, which holds a
//! place for each waker it sees.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::pin::Pin;
use std::rc::Rc;
use std::time::Instant;

use rs_matter::im::{
    AttrPath, EventPath, EventResp, GenericPath, OpCode, PROTO_ID_INTERACTION_MODEL,
    ReportDataResp, StatusResp, SubscribeOutcome,
};
use rs_matter::utils::futures::Either3;

use super::*;
use crate::device::Description;

/// How long after a device's longest time without a report its
/// subscription is taken to have lapsed: a report sent at the last moment
/// may be sent again before it arrives.
const LAPSE_MARGIN: StdDuration = StdDuration::from_secs(5);

/// The wait after a first failed try, which doubles with each after it.
const FIRST_WAIT: StdDuration = StdDuration::from_secs(1);

/// The longest wait between tries.
const LONGEST_WAIT: StdDuration = StdDuration::from_secs(60);

/// How many sessions are opened at once for subscriptions, so devices
/// that are off don't hold up finding one a call or a pairing waits for:
/// rs-matter looks for one device at a time.
const OPENING_AT_ONCE: usize = 2;

/// How many devices' reports are answered at once.
const LISTENING_AT_ONCE: usize = 4;

/// How long the rest of a report sent in pieces is waited for.
const PIECE_SECS: u64 = 10;

/// How long a device that says it is leaving is given to have left.
const LEAVING: StdDuration = StdDuration::from_secs(2);

/// How often a device's task looks whether its removal has ended.
const REMOVING_CHECK: StdDuration = StdDuration::from_millis(250);

/// How long a device is given to say which of its fabrics this one is.
const INDEX_SECS: u64 = 5;

/// The descriptor cluster and its attributes.
const DESCRIPTOR: u32 = 0x001D;
const DEVICE_TYPE_LIST: u32 = 0x0000;
const SERVER_LIST: u32 = 0x0001;
const PARTS_LIST: u32 = 0x0003;

/// The basic information cluster and its attributes.
const BASIC_INFORMATION: u32 = 0x0028;
const VENDOR_NAME: u32 = 0x0001;
const PRODUCT_NAME: u32 = 0x0003;
const SOFTWARE_VERSION: u32 = 0x000A;
const SERIAL_NUMBER: u32 = 0x000F;
const UNIQUE_ID: u32 = 0x0012;
/// Its event for a device leaving a fabric, and the field naming which.
const LEAVE: u32 = 0x02;
const LEAVE_FABRIC_INDEX: u8 = 0;

/// A device to keep a subscription on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watch {
    pub node_id: u64,
    /// The clusters whose reports are wanted, by id: none keeps only what
    /// the device says of itself, and whether it answers.
    pub clusters: Vec<u32>,
    /// The least time between two reports, and the longest without one,
    /// which Matter counts in whole seconds: part of one counts as one.
    pub min_interval_ms: u64,
    pub max_interval_ms: u64,
}

/// One cluster of one endpoint, as a report gave it.
#[derive(Clone, Debug, PartialEq)]
pub struct Reported {
    pub endpoint: u16,
    pub cluster: u32,
    /// The cluster's data version, which the device changes with each
    /// change to its attributes.
    pub version: Option<u32>,
    /// The attributes the report gave, by id: every one the cluster has in
    /// a subscription's first report, those that changed in a later one.
    pub attributes: Vec<(u32, Tlv)>,
}

/// What the controller's thread is told to watch.
pub(super) enum Watching {
    Start(Watch),
    Stop(u64),
}

/// A report whole, its pieces put together.
#[derive(Default)]
struct Gathered {
    clusters: Vec<Reported>,
    /// The fabrics the device says it is leaving, by its own index of
    /// them.
    leaving: Vec<u8>,
}

impl Gathered {
    /// Adds what one message of the report gives. An attribute that
    /// doesn't read, or that the device answers with a status, is left
    /// out.
    fn add(&mut self, report: &ReportDataResp<'_>) {
        for event in report.event_reports.iter().flat_map(|events| events.iter()) {
            if let Ok(EventResp::Data(event)) = event
                && event.path.cluster == Some(BASIC_INFORMATION)
                && event.path.event == Some(LEAVE)
                && let Ok(Tlv::Struct(fields)) = Tlv::read(&event.data)
                && let Some((_, Tlv::Unsigned(index))) =
                    fields.iter().find(|(tag, _)| *tag == LEAVE_FABRIC_INDEX)
                && let Ok(index) = u8::try_from(*index)
            {
                self.leaving.push(index);
            }
        }
        let Some(reports) = report.attr_reports.as_ref() else {
            return;
        };
        for report in reports.iter() {
            let Ok(AttrResp::Data(data)) = report else {
                continue;
            };
            let (Some(endpoint), Some(cluster), Some(attribute)) =
                (data.path.endpoint, data.path.cluster, data.path.attr)
            else {
                continue;
            };
            let Ok(value) = Tlv::read(&data.data) else {
                continue;
            };
            let at = match self
                .clusters
                .iter()
                .position(|known| known.endpoint == endpoint && known.cluster == cluster)
            {
                Some(at) => at,
                None => {
                    self.clusters.push(Reported {
                        endpoint,
                        cluster,
                        version: None,
                        attributes: Vec::new(),
                    });
                    self.clusters.len() - 1
                }
            };
            let Some(reported) = self.clusters.get_mut(at) else {
                continue;
            };
            reported.version = data.data_ver.or(reported.version);
            kept(
                &mut reported.attributes,
                attribute,
                data.path.list_index.is_some(),
                value,
            );
        }
    }
}

/// What a device's descriptor and basic information clusters last said,
/// by endpoint and cluster, and what the runtime was last told it is.
#[derive(Default)]
struct Identity {
    said: BTreeMap<(u16, u32), BTreeMap<u32, Tlv>>,
    told: Option<Description>,
}

impl Identity {
    /// Takes what `gathered` says of the device itself out of it, over
    /// what was known; whether it said any.
    fn take(&mut self, gathered: &mut Gathered) -> bool {
        let mut said = false;
        gathered.clusters.retain(|reported| {
            let own = reported.cluster == DESCRIPTOR
                || (reported.cluster == BASIC_INFORMATION && reported.endpoint == ROOT);
            if own {
                said = true;
                let known = self
                    .said
                    .entry((reported.endpoint, reported.cluster))
                    .or_default();
                for (attribute, value) in &reported.attributes {
                    known.insert(*attribute, value.clone());
                }
            }
            !own
        });
        said
    }

    fn get(&self, endpoint: u16, cluster: u32, attribute: u32) -> Option<&Tlv> {
        self.said.get(&(endpoint, cluster))?.get(&attribute)
    }

    /// What the device is, when that isn't what the runtime was last told:
    /// another app may change what of these clusters no record keeps.
    fn news(&mut self) -> Option<Description> {
        let now = self.description();
        if now == self.told {
            return None;
        }
        self.told.clone_from(&now);
        now
    }

    /// The device as it says it is now, its feature maps left out, since
    /// they aren't subscribed to; `None` when it hasn't said what its
    /// endpoints are.
    fn description(&self) -> Option<Description> {
        let numbers = |value: &Tlv| -> Vec<u64> {
            match value {
                Tlv::List(items) => items
                    .iter()
                    .filter_map(|item| match item {
                        Tlv::Unsigned(number) => Some(*number),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            }
        };
        let text = |attribute: u32, max: usize| match self.get(ROOT, BASIC_INFORMATION, attribute) {
            Some(Tlv::Text(text)) => device::cleaned(text, max),
            _ => None,
        };
        let parts: Vec<u16> = numbers(self.get(ROOT, DESCRIPTOR, PARTS_LIST)?)
            .into_iter()
            .filter_map(|number| u16::try_from(number).ok())
            .filter(|number| *number != ROOT)
            .take(device::MAX_ENDPOINTS)
            .collect();
        let mut endpoints = Vec::new();
        for number in dedup(parts) {
            let types: Vec<u32> = match self.get(number, DESCRIPTOR, DEVICE_TYPE_LIST)? {
                Tlv::List(items) => items
                    .iter()
                    .filter_map(|item| match item.field(0) {
                        Some(Tlv::Unsigned(id)) => u32::try_from(*id).ok(),
                        _ => None,
                    })
                    .take(device::MAX_PER_ENDPOINT)
                    .collect(),
                _ => return None,
            };
            let clusters: Vec<u32> = numbers(self.get(number, DESCRIPTOR, SERVER_LIST)?)
                .into_iter()
                .filter_map(|id| u32::try_from(id).ok())
                .take(device::MAX_PER_ENDPOINT)
                .collect();
            endpoints.push(EndpointReport {
                number,
                device_types: dedup(types),
                clusters: dedup(clusters),
                features: Vec::new(),
            });
        }
        Some(Description {
            vendor_name: text(VENDOR_NAME, device::NAME_MAX),
            product_name: text(PRODUCT_NAME, device::NAME_MAX),
            serial_number: text(SERIAL_NUMBER, device::NAME_MAX),
            unique_id: text(UNIQUE_ID, device::NAME_MAX),
            software_version: text(SOFTWARE_VERSION, device::VERSION_MAX),
            endpoints,
        })
    }
}

/// Where a device's reports go: to its task, by the subscription they
/// name.
struct Route {
    /// The subscription the device's task follows.
    current: Cell<Option<u32>>,
    /// Whether its task is subscribing now, so a report may name a
    /// subscription it doesn't know of yet.
    subscribing: Cell<bool>,
    told: async_channel::Sender<(u32, Gathered)>,
    hears: async_channel::Receiver<(u32, Gathered)>,
}

impl Route {
    fn new() -> Route {
        let (told, hears) = async_channel::unbounded();
        Route {
            current: Cell::new(None),
            subscribing: Cell::new(false),
            told,
            hears,
        }
    }
}

/// The devices watched, by node id.
type Routes = RefCell<BTreeMap<u64, Rc<Route>>>;

/// A device's task.
type Task<'a> = Pin<Box<dyn Future<Output = ()> + 'a>>;

/// A place among the sessions being opened, given back when it is dropped.
struct Place<'a>(&'a async_channel::Receiver<()>);

impl Drop for Place<'_> {
    fn drop(&mut self) {
        let _ = self.0.try_recv();
    }
}

type Opening = (async_channel::Sender<()>, async_channel::Receiver<()>);

/// A subscription as the device agreed to it.
struct Subscribed {
    id: u32,
    session: u32,
    /// The longest it goes without a report, which the device chose.
    longest: StdDuration,
    first: Gathered,
}

/// Why a device couldn't be subscribed to.
enum Unsubscribed {
    /// It no longer holds the fabric.
    Left,
    /// It didn't answer on the session it had, which is now closed: a new
    /// one may do.
    OldSession,
    /// It answered, refusing the subscription.
    Refused(ErrorCode),
    /// It didn't answer.
    Unanswered,
}

/// The wait before the next try: at a random point within `ceiling`.
fn within(ceiling: StdDuration) -> StdDuration {
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_err() {
        return ceiling;
    }
    let most = u64::try_from(ceiling.as_millis()).unwrap_or(u64::MAX);
    StdDuration::from_millis(u64::from_le_bytes(bytes) % most.saturating_add(1))
}

/// `ms` in whole seconds, as a subscription asks for its times.
fn seconds(ms: u64) -> u16 {
    u16::try_from(ms.div_ceil(1000)).unwrap_or(u16::MAX)
}

/// What a subscription asks for: `clusters` on every endpoint, with the
/// device's own two; or, for a device with no room for that many paths,
/// everything it has, in one.
fn paths(clusters: &[u32], everything: bool) -> Vec<AttrPath> {
    if everything {
        return vec![AttrPath::from_gp(&GenericPath::new(None, None, None))];
    }
    clusters
        .iter()
        .copied()
        .chain([DESCRIPTOR, BASIC_INFORMATION])
        .map(|cluster| AttrPath::from_gp(&GenericPath::new(None, Some(cluster), None)))
        .collect()
}

impl<C: Crypto> Node<'_, C> {
    /// Keeps a subscription on each device it is told to watch, until the
    /// controller stops.
    pub(super) async fn subscriptions(&self) -> Result<(), Error> {
        let routes = Routes::default();
        let opening: Opening = async_channel::bounded(OPENING_AT_ONCE);
        let tasks: RefCell<Vec<(u64, Task<'_>)>> = RefCell::new(Vec::new());
        let taking = async {
            while let Ok(watching) = self.lines.watches.recv().await {
                let node_id = match &watching {
                    Watching::Start(watch) => watch.node_id,
                    Watching::Stop(node_id) => *node_id,
                };
                tasks.borrow_mut().retain(|(known, _)| *known != node_id);
                routes.borrow_mut().remove(&node_id);
                if let Watching::Stop(node_id) = watching {
                    self.lines.heard.forget(node_id);
                }
                if let Watching::Start(watch) = watching {
                    let route = Rc::new(Route::new());
                    routes.borrow_mut().insert(node_id, Rc::clone(&route));
                    let task: Task<'_> = Box::pin(self.watch(watch, route, &opening));
                    tasks.borrow_mut().push((node_id, task));
                }
            }
        };
        // After `taking`, so a task is first run as soon as it is there.
        let running = core::future::poll_fn(|cx| {
            tasks
                .borrow_mut()
                .retain_mut(|(_, task)| task.as_mut().poll(cx).is_pending());
            core::task::Poll::<()>::Pending
        });
        let listening = async {
            let mut listeners: Vec<Task<'_>> = (0..LISTENING_AT_ONCE)
                .map(|_| -> Task<'_> { Box::pin(self.listen(&routes)) })
                .collect();
            core::future::poll_fn(|cx| {
                listeners.retain_mut(|listener| listener.as_mut().poll(cx).is_pending());
                core::task::Poll::<()>::Pending
            })
            .await
        };
        let _ = select3(pin!(taking), pin!(running), pin!(listening)).await;
        Ok(())
    }

    /// One device's subscription, opened again each time it lapses, until
    /// the device leaves the fabric or is no longer watched.
    async fn watch(&self, watch: Watch, route: Rc<Route>, opening: &Opening) {
        let node_id = watch.node_id;
        let mut heard = Instant::now();
        let mut longest = StdDuration::from_millis(watch.max_interval_ms);
        let mut ceiling = FIRST_WAIT;
        let mut told_unreachable = false;
        let mut everything = false;
        let mut leaving = false;
        // Which of the device's fabrics is this one, the same for as long
        // as it is there.
        let mut index = None;
        loop {
            self.unless_removing(node_id).await;
            match self.subscribe(&watch, &route, opening, everything).await {
                Ok(mut subscribed) => {
                    heard = Instant::now();
                    self.lines.heard.now(node_id);
                    longest = subscribed.longest;
                    told_unreachable = false;
                    let began = heard;
                    let mut identity = Identity::default();
                    let mut first = core::mem::take(&mut subscribed.first);
                    identity.take(&mut first);
                    let description = identity.news();
                    self.told(&watch, first, description).await;
                    if index.is_none() {
                        index = self.index(node_id).await;
                    }
                    if self
                        .follow(
                            (&watch, index),
                            &route,
                            &subscribed,
                            &mut identity,
                            &mut heard,
                        )
                        .await
                    {
                        // A new session says whether it has.
                        leaving = true;
                        self.close(node_id).await;
                        Timer::after(embassy(LEAVING)).await;
                        continue;
                    }
                    if began.elapsed() > LONGEST_WAIT {
                        leaving = false;
                    }
                    // Opened again at once, unless it hardly lasted.
                    if began.elapsed() > LAPSE_MARGIN {
                        ceiling = FIRST_WAIT;
                        continue;
                    }
                }
                Err(Unsubscribed::Left) => {
                    self.tell(Happening::Left { node_id }).await;
                    return;
                }
                Err(Unsubscribed::OldSession) => continue,
                Err(Unsubscribed::Refused(code)) => {
                    log::info!(
                        "matter: node {node_id:016X} refused a subscription: rs-matter error {}",
                        code as u32
                    );
                    heard = Instant::now();
                    if told_unreachable {
                        told_unreachable = false;
                        self.told(&watch, Gathered::default(), None).await;
                    }
                    // A device takes three paths from each app at the
                    // least, and refuses those it has no room for.
                    everything = matches!(code, ErrorCode::ResourceExhausted | ErrorCode::Failure)
                        && !everything;
                }
                Err(Unsubscribed::Unanswered) if leaving => {
                    self.tell(Happening::Left { node_id }).await;
                    return;
                }
                Err(Unsubscribed::Unanswered) => {
                    if !told_unreachable && heard.elapsed() >= longest {
                        told_unreachable = true;
                        self.tell(Happening::Unreachable { node_id }).await;
                    }
                }
            }
            Timer::after(embassy(within(ceiling))).await;
            ceiling = (ceiling * 2).min(LONGEST_WAIT);
        }
    }

    /// Tells the runtime what a report said: the clusters it watches the
    /// device for, and what the device now says of itself, when that is
    /// news.
    async fn told(&self, watch: &Watch, mut gathered: Gathered, description: Option<Description>) {
        gathered
            .clusters
            .retain(|reported| watch.clusters.contains(&reported.cluster));
        self.tell(Happening::Reported {
            node_id: watch.node_id,
            received_at_ms: now_unix_ms(),
            clusters: gathered.clusters,
            description,
        })
        .await;
    }

    /// Hears `subscribed`'s reports until it lapses, or until the device
    /// says it is leaving the fabric it holds at `index`, which is `true`;
    /// `heard` is when the device was last heard. It may report its
    /// leaving another app's fabric too, so one whose index isn't known is
    /// never taken to have left by that. A first report's events are of
    /// the past, a fabric this one replaced among them, so only a later
    /// one's count.
    async fn follow(
        &self,
        (watch, index): (&Watch, Option<u8>),
        route: &Route,
        subscribed: &Subscribed,
        identity: &mut Identity,
        heard: &mut Instant,
    ) -> bool {
        loop {
            let left = (subscribed.longest + LAPSE_MARGIN).saturating_sub(heard.elapsed());
            let next = select3(
                pin!(route.hears.recv()),
                pin!(Timer::after(embassy(left))),
                pin!(self.closed(subscribed.session)),
            )
            .await;
            match next {
                Either3::First(Ok((id, mut gathered))) if id == subscribed.id => {
                    *heard = Instant::now();
                    self.lines.heard.now(watch.node_id);
                    let leaving = index.is_some_and(|index| gathered.leaving.contains(&index));
                    let description = if identity.take(&mut gathered) {
                        identity.news()
                    } else {
                        None
                    };
                    gathered
                        .clusters
                        .retain(|reported| watch.clusters.contains(&reported.cluster));
                    if !gathered.clusters.is_empty() || description.is_some() {
                        self.told(watch, gathered, description).await;
                    }
                    if leaving {
                        return true;
                    }
                }
                // One the device opened before this.
                Either3::First(Ok(_)) => {}
                Either3::First(Err(_)) | Either3::Second(()) | Either3::Third(()) => {
                    return false;
                }
            }
        }
    }

    /// The index of this fabric among those the device holds.
    async fn index(&self, node_id: u64) -> Option<u8> {
        self.bounded(INDEX_SECS, async {
            Exchange::initiate(self.matter, self.crypto, self.fab_idx, node_id)
                .await?
                .operational_credentials()
                .current_fabric_index_read(ROOT)
                .await
        })
        .await
        .ok()
    }

    /// Waits while the device is being removed by this app, whose removal
    /// needs its session to hear the answer.
    async fn unless_removing(&self, node_id: u64) {
        while self.removing.borrow().contains(&node_id) {
            Timer::after(embassy(REMOVING_CHECK)).await;
        }
    }

    /// Closes the device's sessions, so the next exchange opens a new one.
    async fn close(&self, node_id: u64) {
        self.unless_removing(node_id).await;
        self.matter.with_state(|state| {
            state.sessions.remove_case_for_peer(self.fab_idx, node_id);
        });
    }

    /// Resolves once session `session` is gone.
    async fn closed(&self, session: u32) {
        loop {
            let removed = self.matter.transport().wait_session_removed();
            let open = self
                .matter
                .with_state(|state| state.sessions.iter().any(|known| known.id == session));
            if !open {
                return;
            }
            removed.await;
        }
    }

    /// Subscribes to the device, in place of any subscription this app
    /// had on it, and reads its first report.
    async fn subscribe(
        &self,
        watch: &Watch,
        route: &Route,
        opening: &Opening,
        everything: bool,
    ) -> Result<Subscribed, Unsubscribed> {
        route.current.set(None);
        while route.hears.try_recv().is_ok() {}
        let node_id = watch.node_id;
        let had = self.matter.with_state(|state| {
            state
                .sessions
                .get_for_node(self.fab_idx, node_id)
                .map(|session| session.id)
        });
        let place = if had.is_none() {
            let _ = opening.0.send(()).await;
            Some(Place(&opening.1))
        } else {
            None
        };
        let opened = select(
            pin!(Exchange::initiate(
                self.matter,
                self.crypto,
                self.fab_idx,
                node_id
            )),
            Timer::after(Duration::from_secs(STEP_SECS)),
        )
        .await;
        drop(place);
        let exchange = match opened {
            Either::First(Ok(exchange)) => exchange,
            Either::First(Err(error)) if error.code() == ErrorCode::NoSharedTrustRoots => {
                return Err(Unsubscribed::Left);
            }
            Either::First(Err(_)) | Either::Second(()) => return Err(Unsubscribed::Unanswered),
        };
        let session = exchange.id().session_id();
        route.subscribing.set(true);
        let asked = select(
            pin!(subscribe_on(exchange, watch, everything)),
            Timer::after(Duration::from_secs(STEP_SECS)),
        )
        .await;
        route.subscribing.set(false);
        match asked {
            Either::First(Ok((id, longest, first))) => {
                route.current.set(Some(id));
                Ok(Subscribed {
                    id,
                    session,
                    longest,
                    first,
                })
            }
            Either::First(Err(error))
                if answered_status(&error).is_some() || error.code() == ErrorCode::Failure =>
            {
                Err(Unsubscribed::Refused(error.code()))
            }
            Either::First(Err(_)) | Either::Second(()) => {
                // The session doesn't carry an answer: the next is new.
                self.close(node_id).await;
                if had.is_some() {
                    Err(Unsubscribed::OldSession)
                } else {
                    Err(Unsubscribed::Unanswered)
                }
            }
        }
    }

    /// Answers the reports devices send on their subscriptions, one at a
    /// time, handing each to its device's task.
    async fn listen(&self, routes: &Routes) {
        loop {
            let heard = match Exchange::accept(self.matter.transport()).await {
                Ok(exchange) => self.hear(exchange, routes).await,
                Err(error) => Err(error),
            };
            if let Err(error) = heard {
                log::info!(
                    "matter: a device's report didn't read: rs-matter error {}",
                    error.code() as u32
                );
            }
        }
    }

    /// One report, every piece of it: acknowledged once its device's task
    /// has it, and refused when no task follows its subscription, so the
    /// device ends it. Anything else a device sends unasked is dropped.
    async fn hear(&self, mut exchange: Exchange<'_>, routes: &Routes) -> Result<(), Error> {
        let session = exchange.id().session_id();
        let node_id = self.matter.with_state(|state| {
            state
                .sessions
                .iter()
                .find(|known| known.id == session)
                .filter(|known| {
                    matches!(known.get_session_mode(), SessionMode::Case { .. })
                        && known.get_local_fabric_idx() == self.fab_idx.get()
                })
                .and_then(|known| known.get_peer_node_id())
        });
        let Some(node_id) = node_id else {
            return Ok(());
        };
        let mut gathered = Gathered::default();
        loop {
            let (id, more, quiet) = {
                let received = select(
                    pin!(exchange.recv()),
                    Timer::after(Duration::from_secs(PIECE_SECS)),
                )
                .await;
                let message = match received {
                    Either::First(message) => message?,
                    Either::Second(()) => return Ok(()),
                };
                let meta = message.meta();
                if meta.proto_id != PROTO_ID_INTERACTION_MODEL
                    || meta.proto_opcode != OpCode::ReportData as u8
                {
                    return Ok(());
                }
                let element = TLVElement::new(message.payload());
                let report = ReportDataResp::from_tlv(&element)?;
                gathered.add(&report);
                (
                    report.subscription_id,
                    report.more_chunks.unwrap_or(false),
                    report.suppress_response.unwrap_or(false),
                )
            };
            let route = routes.borrow().get(&node_id).cloned();
            let followed = route.filter(|route| {
                id.is_some() && (route.subscribing.get() || route.current.get() == id)
            });
            let status = match (&followed, id) {
                (Some(route), Some(id)) => {
                    if !more {
                        let whole = core::mem::take(&mut gathered);
                        let _ = route.told.try_send((id, whole));
                    }
                    IMStatusCode::Success
                }
                _ => IMStatusCode::InvalidSubscription,
            };
            if quiet && !more {
                return exchange.acknowledge().await;
            }
            exchange
                .send_with(|_, wb| {
                    StatusResp::write(wb, status)?;
                    Ok(Some(OpCode::StatusResponse.into()))
                })
                .await?;
            if !more || status != IMStatusCode::Success {
                return Ok(());
            }
        }
    }
}

/// Subscribes over `exchange`: the subscription's id, the longest the
/// device goes without a report, and its first report.
async fn subscribe_on(
    exchange: Exchange<'_>,
    watch: &Watch,
    everything: bool,
) -> Result<(u32, StdDuration, Gathered), Error> {
    let paths = paths(&watch.clusters, everything);
    let leave = [EventPath {
        is_urgent: Some(true),
        ..EventPath::from_gp(&GenericPath::new(
            Some(ROOT),
            Some(BASIC_INFORMATION),
            Some(LEAVE),
        ))
    }];
    let least = seconds(watch.min_interval_ms);
    let longest = seconds(watch.max_interval_ms).max(least).max(1);
    let mut chunk = exchange
        .subscribe_with(|request| {
            request
                .keep_subs(false)?
                .min_int_floor(least)?
                .max_int_ceil(longest)?
                .attr_requests_from(&paths)?
                .event_requests_from(&leave)?
                .fabric_filtered(true)?
                .end()
        })
        .await?;
    let mut gathered = Gathered::default();
    loop {
        gathered.add(&chunk.response()?);
        match chunk.complete().await? {
            SubscribeOutcome::NextChunk(next) => chunk = next,
            SubscribeOutcome::Established(agreed) => {
                return Ok((
                    agreed.subscription_id,
                    StdDuration::from_secs(u64::from(agreed.max_int)),
                    gathered,
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_falls_within_its_ceiling() {
        for _ in 0..200 {
            assert!(within(FIRST_WAIT) <= FIRST_WAIT);
        }
    }

    #[test]
    fn a_time_under_a_second_is_asked_for_as_one() {
        assert_eq!(seconds(0), 0);
        assert_eq!(seconds(1), 1);
        assert_eq!(seconds(1_000), 1);
        assert_eq!(seconds(1_500), 2);
        assert_eq!(seconds(3_600_000), 3_600);
    }

    fn reported(endpoint: u16, cluster: u32, attributes: Vec<(u32, Tlv)>) -> Reported {
        Reported {
            endpoint,
            cluster,
            version: Some(1),
            attributes,
        }
    }

    fn list(numbers: &[u64]) -> Tlv {
        Tlv::List(numbers.iter().map(|id| Tlv::Unsigned(*id)).collect())
    }

    #[test]
    fn a_devices_own_clusters_say_what_it_is_and_a_later_report_changes_part_of_it() {
        let mut identity = Identity::default();
        let mut first = Gathered {
            clusters: vec![
                reported(0, DESCRIPTOR, vec![(PARTS_LIST, list(&[1]))]),
                reported(
                    0,
                    BASIC_INFORMATION,
                    vec![
                        (VENDOR_NAME, Tlv::Text("Example".into())),
                        (SOFTWARE_VERSION, Tlv::Text("1.0".into())),
                    ],
                ),
                reported(
                    1,
                    DESCRIPTOR,
                    vec![
                        (
                            DEVICE_TYPE_LIST,
                            Tlv::List(vec![Tlv::Struct(vec![
                                (0, Tlv::Unsigned(0x010A)),
                                (1, Tlv::Unsigned(3)),
                            ])]),
                        ),
                        (SERVER_LIST, list(&[0x1D, 0x06])),
                    ],
                ),
                reported(1, 0x0006, vec![(0, Tlv::Bool(true))]),
            ],
            leaving: Vec::new(),
        };
        assert!(identity.take(&mut first));
        assert_eq!(first.clusters.len(), 1, "the plug's switch is left");
        let before = identity.description().expect("it said what it is");
        assert_eq!(before.software_version.as_deref(), Some("1.0"));
        assert_eq!(
            before.endpoints,
            vec![EndpointReport {
                number: 1,
                device_types: vec![0x010A],
                clusters: vec![0x1D, 0x06],
                features: vec![],
            }]
        );

        let mut switched = Gathered {
            clusters: vec![reported(1, 0x0006, vec![(0, Tlv::Bool(false))])],
            leaving: Vec::new(),
        };
        assert!(!identity.take(&mut switched));

        let mut updated = Gathered {
            clusters: vec![reported(
                0,
                BASIC_INFORMATION,
                vec![(SOFTWARE_VERSION, Tlv::Text("1.1".into()))],
            )],
            leaving: Vec::new(),
        };
        assert!(identity.take(&mut updated));
        let after = identity.description().expect("it said what it is");
        assert_eq!(after.software_version.as_deref(), Some("1.1"));
        assert_eq!(after.vendor_name, before.vendor_name);
        assert_eq!(after.endpoints, before.endpoints);
        assert_eq!(identity.news(), Some(after));
        assert_eq!(identity.news(), None, "told once");
    }

    #[test]
    fn a_device_that_hasnt_said_its_endpoints_isnt_described() {
        let mut identity = Identity::default();
        let mut gathered = Gathered {
            clusters: vec![reported(0, DESCRIPTOR, vec![(PARTS_LIST, list(&[1, 2]))])],
            leaving: Vec::new(),
        };
        assert!(identity.take(&mut gathered));
        assert!(identity.description().is_none());
    }
}
