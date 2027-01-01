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
//!    the old session and then, when that doesn't answer, on a new one. So
//!    is one whose session another has replaced, as when its device is
//!    reached another way ([`super::ways`]).
//! 4. A device that doesn't answer a new session is tried again after a
//!    wait, at a random point within one second, then two, and so on to a
//!    minute, and is unreachable once a try has failed and its longest
//!    time has passed since it was last heard.
//! 5. A device that is reset, or removed from the fabric by another app,
//!    says so with its basic information's `Leave` event, which is
//!    subscribed to as well. It has left once it then doesn't answer a new
//!    session. One that hasn't said so there and answers a new session
//!    with holding none of the fabric counts as not answering, since
//!    nothing signs that.
//!
//! What a device sends is bounded: a report is taken up to
//! [`answers::PIECES`] messages, [`answers::VALUES`] values and
//! [`REPORT_SECS`], one from each device at a time, and the runtime is told
//! no more often than the watch asks, with the latest of each attribute.
//!
//! Every task runs on the controller's own thread, polled together: they
//! share its one waker, as rs-matter's timer queue needs, which holds a
//! place for each waker it sees.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::pin::Pin;
use std::rc::Rc;
use std::time::Instant;

use rs_matter::im::{
    AttrPath, AttrResp, EventPath, EventResp, GenericPath, OpCode, PROTO_ID_INTERACTION_MODEL,
    ReportDataResp, StatusResp, SubscribeOutcome,
};
use rs_matter::utils::futures::{Either3, Either4, select4};

use super::answers::{Taken, TooLong};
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

/// How long the next piece of a report sent in pieces is waited for, and
/// how long the whole of it may take.
const PIECE_SECS: u64 = 10;
const REPORT_SECS: u64 = 60;

/// The most clusters of endpoints kept of one device: every one Jadpo
/// knows on twice the endpoints a record keeps. Any past them are left out.
pub(crate) const CLUSTERS: usize = 2 * device::MAX_ENDPOINTS * KNOWN_CLUSTERS.len();

/// The longest a device may go without a report, whatever it says: Matter
/// lets it choose an hour at most, where it was asked for no longer
/// (Matter Core 8.5, "Subscribe interaction").
const LONGEST_QUIET: StdDuration = StdDuration::from_secs(3_600);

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
    /// The endpoints that say where people are, each with the cluster it
    /// says it by, one [`super::positions::is_source`] takes: none where
    /// the app doesn't want it.
    pub positions: Vec<(u16, u32)>,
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

/// A report, its pieces put together: what it says of the clusters it was
/// asked for and of the device itself.
struct Gathered<'w> {
    /// The clusters asked for.
    wanted: &'w [u32],
    clusters: Vec<Reported>,
    /// Where each is in `clusters`, by its endpoint and id.
    places: BTreeMap<(u16, u32), usize>,
    /// The fabrics the device says it is leaving, by its own index of
    /// them.
    leaving: BTreeSet<u8>,
    /// Whether where people are is wanted, and the last each endpoint said
    /// of it.
    positions: bool,
    located: Vec<Reported>,
    taken: Taken,
}

impl<'w> Gathered<'w> {
    fn new(wanted: &'w [u32], positions: bool) -> Self {
        Gathered {
            wanted,
            clusters: Vec::new(),
            places: BTreeMap::new(),
            leaving: BTreeSet::new(),
            positions,
            located: Vec::new(),
            taken: Taken::default(),
        }
    }

    /// Adds what one message of the report gives. An attribute that
    /// doesn't read, or that the device answers with a status, is left
    /// out.
    fn add(&mut self, report: &ReportDataResp<'_>) -> Result<(), TooLong> {
        self.taken.piece()?;
        for event in report.event_reports.iter().flat_map(|events| events.iter()) {
            if let Ok(EventResp::Data(event)) = &event
                && event.path.cluster == Some(BASIC_INFORMATION)
                && event.path.event == Some(LEAVE)
                && let Ok(Tlv::Struct(fields)) = Tlv::read(&event.data)
                && let Some((_, Tlv::Unsigned(index))) =
                    fields.iter().find(|(tag, _)| *tag == LEAVE_FABRIC_INDEX)
                && let Ok(index) = u8::try_from(*index)
            {
                self.leaving.insert(index);
            }
            if self.positions
                && let Ok(EventResp::Data(event)) = &event
                && let (Some(endpoint), Some(cluster), Some(id)) =
                    (event.path.endpoint, event.path.cluster, event.path.event)
                && let Ok(data) = Tlv::read(&event.data)
            {
                self.taken.value(&data)?;
                if let Some(located) = positions::report(endpoint, cluster, id, &data) {
                    merge(&mut self.located, vec![located]);
                }
            }
        }
        for report in report
            .attr_reports
            .iter()
            .flat_map(|reports| reports.iter())
        {
            let Ok(AttrResp::Data(data)) = report else {
                continue;
            };
            let (Some(endpoint), Some(cluster), Some(attribute)) =
                (data.path.endpoint, data.path.cluster, data.path.attr)
            else {
                continue;
            };
            let own = match cluster {
                DESCRIPTOR => [DEVICE_TYPE_LIST, SERVER_LIST, PARTS_LIST].contains(&attribute),
                BASIC_INFORMATION => {
                    endpoint == ROOT
                        && [
                            VENDOR_NAME,
                            PRODUCT_NAME,
                            SOFTWARE_VERSION,
                            SERIAL_NUMBER,
                            UNIQUE_ID,
                        ]
                        .contains(&attribute)
                }
                _ => false,
            };
            if !own && !self.wanted.contains(&cluster) {
                continue;
            }
            let Ok(value) = Tlv::read(&data.data) else {
                continue;
            };
            self.taken.value(&value)?;
            let at = match self.places.get(&(endpoint, cluster)) {
                Some(at) => *at,
                None if self.clusters.len() >= CLUSTERS => continue,
                None => {
                    self.clusters.push(Reported {
                        endpoint,
                        cluster,
                        version: None,
                        attributes: Vec::new(),
                    });
                    self.places
                        .insert((endpoint, cluster), self.clusters.len() - 1);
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
        Ok(())
    }

    fn whole(self) -> Whole {
        let mut clusters = self.clusters;
        clusters.extend(self.located);
        Whole {
            clusters,
            leaving: self.leaving,
        }
    }
}

/// A report, all of it.
#[derive(Default)]
struct Whole {
    clusters: Vec<Reported>,
    leaving: BTreeSet<u8>,
}

/// What a report whose messages `each` hands over gives a device watched
/// for `wanted`, for [`crate::fuzzing`].
pub(crate) fn fuzzed(
    wanted: &[u32],
    each: impl FnOnce(&mut dyn FnMut(&ReportDataResp<'_>) -> Option<()>) -> Option<()>,
) -> Option<(Vec<Reported>, Vec<u8>, Option<Description>)> {
    let mut gathered = Gathered::new(wanted, true);
    each(&mut |report| gathered.add(report).ok())?;
    let mut whole = gathered.whole();
    let mut identity = Identity::default();
    identity.take(&mut whole.clusters);
    let leaving = whole.leaving.into_iter().collect();
    Some((whole.clusters, leaving, identity.news()))
}

/// Puts `news`, a later report's clusters, over `clusters`, an earlier
/// one's: each attribute as it was reported last.
pub(crate) fn merge(clusters: &mut Vec<Reported>, news: Vec<Reported>) {
    for reported in news {
        let Some(known) = clusters
            .iter_mut()
            .find(|known| (known.endpoint, known.cluster) == (reported.endpoint, reported.cluster))
        else {
            if clusters.len() < CLUSTERS {
                clusters.push(reported);
            }
            continue;
        };
        known.version = reported.version.or(known.version);
        for (attribute, value) in reported.attributes {
            kept(&mut known.attributes, attribute, false, value);
        }
    }
}

/// What a device's descriptor and basic information clusters last said,
/// by endpoint and cluster, on up to twice the endpoints a record keeps,
/// and what the runtime was last told it is.
#[derive(Default)]
struct Identity {
    said: BTreeMap<(u16, u32), BTreeMap<u32, Tlv>>,
    told: Option<Description>,
}

impl Identity {
    /// Takes what `gathered` says of the device itself out of it, over
    /// what was known; whether it said any.
    fn take(&mut self, clusters: &mut Vec<Reported>) -> bool {
        let mut said = false;
        clusters.retain(|reported| {
            let own = matches!(reported.cluster, DESCRIPTOR | BASIC_INFORMATION);
            let at = (reported.endpoint, reported.cluster);
            if own
                && (self.said.contains_key(&at)
                    || self.said.len() < 2 * (device::MAX_ENDPOINTS + 1))
            {
                said = true;
                let known = self.said.entry(at).or_default();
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
    /// The clusters it is watched for.
    clusters: Vec<u32>,
    /// Whether it is watched for where people are.
    positions: bool,
    /// The subscription the device's task follows.
    current: Cell<Option<u32>>,
    /// Whether its task is subscribing now, so a report may name a
    /// subscription it doesn't know of yet.
    subscribing: Cell<bool>,
    /// Which of its reports is being heard: the latest it began, so that a
    /// device has one in hand, and an earlier one it gave up is let go.
    turn: Cell<u64>,
    /// The report its task hasn't taken yet, with those before it, and its
    /// subscription.
    waiting: RefCell<Option<(u32, Whole)>>,
    wake: (async_channel::Sender<()>, async_channel::Receiver<()>),
}

impl Route {
    fn new(clusters: Vec<u32>, positions: bool) -> Route {
        Route {
            clusters,
            positions,
            current: Cell::new(None),
            subscribing: Cell::new(false),
            turn: Cell::new(0),
            waiting: RefCell::new(None),
            wake: async_channel::bounded(1),
        }
    }

    /// Begins to hear a report, in place of any before it: its turn.
    fn begin(&self) -> u64 {
        let turn = self.turn.get().wrapping_add(1);
        self.turn.set(turn);
        turn
    }

    /// Hands its task a report whole, over any of the same subscription's
    /// that it hasn't taken.
    fn hand(&self, id: u32, report: Whole) {
        let mut waiting = self.waiting.borrow_mut();
        match &mut *waiting {
            Some((known, before)) if *known == id => {
                merge(&mut before.clusters, report.clusters);
                before.leaving.extend(report.leaving);
            }
            other => *other = Some((id, report)),
        }
        let _ = self.wake.0.try_send(());
    }

    /// The next report, once there is one.
    async fn next(&self) -> (u32, Whole) {
        loop {
            if let Some(next) = self.waiting.borrow_mut().take() {
                return next;
            }
            // Never closed: the route holds both ends.
            let _ = self.wake.1.recv().await;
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
    first: Whole,
}

/// What a device reported that the runtime hasn't been told.
#[derive(Default)]
struct Untold {
    clusters: Vec<Reported>,
    description: Option<Description>,
    received_at_ms: i64,
}

/// When the runtime is told what a device reported: no sooner than `least`
/// after it was last told, whatever the device does. A report that comes
/// before is held, with those after it, the latest of each attribute kept.
struct Pace {
    least: StdDuration,
    due: Instant,
    untold: Untold,
}

impl Pace {
    /// One whose device it was told of `now`.
    fn new(least: StdDuration, now: Instant) -> Pace {
        Pace {
            least,
            due: now + least,
            untold: Untold::default(),
        }
    }

    fn add(&mut self, clusters: Vec<Reported>, description: Option<Description>, at_ms: i64) {
        merge(&mut self.untold.clusters, clusters);
        if description.is_some() {
            self.untold.description = description;
        }
        self.untold.received_at_ms = at_ms;
    }

    /// How long until it is told, when something is held.
    fn wait(&self, now: Instant) -> Option<StdDuration> {
        let held = !self.untold.clusters.is_empty() || self.untold.description.is_some();
        held.then(|| self.due.saturating_duration_since(now))
    }

    /// What it is told `now`.
    fn take(&mut self, now: Instant) -> Option<Untold> {
        if self.wait(now) != Some(StdDuration::ZERO) {
            return None;
        }
        self.due = now + self.least;
        Some(core::mem::take(&mut self.untold))
    }

    /// What is held yet, once the subscription has ended.
    fn rest(self) -> Option<Untold> {
        self.wait(self.due).map(|_| self.untold)
    }
}

/// Why a device couldn't be subscribed to.
enum Unsubscribed {
    /// It didn't answer on the session it had, which is now closed: a new
    /// one may do.
    OldSession,
    /// It answered, refusing the subscription.
    Refused(ErrorCode),
    /// It answered with a first report past the limits.
    TooLong,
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
                    self.ways.borrow_mut().forget(node_id);
                }
                if let Watching::Start(watch) = watching {
                    let route = Rc::new(Route::new(
                        watch.clusters.clone(),
                        !watch.positions.is_empty(),
                    ));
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
                    let mut clusters = core::mem::take(&mut subscribed.first.clusters);
                    identity.take(&mut clusters);
                    self.told(
                        &watch,
                        Untold {
                            clusters,
                            description: identity.news(),
                            received_at_ms: now_unix_ms(),
                        },
                    );
                    if index.is_none() {
                        index = self.index(node_id).await;
                    }
                    let followed = select(
                        pin!(self.follow(
                            (&watch, index),
                            &route,
                            &subscribed,
                            &mut identity,
                            &mut heard,
                        )),
                        pin!(self.ask_positions(&watch)),
                    )
                    .await;
                    if matches!(followed, Either::First(true)) {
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
                Err(Unsubscribed::OldSession) => continue,
                Err(Unsubscribed::Refused(code)) => {
                    log::info!(
                        "matter: node {node_id:016X} refused a subscription: rs-matter error {}",
                        code as u32
                    );
                    heard = Instant::now();
                    if told_unreachable {
                        told_unreachable = false;
                        self.answers(&watch);
                    }
                    // A device takes three paths from each app at the
                    // least, and refuses those it has no room for.
                    everything = matches!(code, ErrorCode::ResourceExhausted | ErrorCode::Failure)
                        && !everything;
                }
                Err(Unsubscribed::TooLong) => {
                    log::warn!(
                        "matter: node {node_id:016X}'s first report went on past {} messages or {} values, so it was dropped",
                        answers::PIECES,
                        answers::VALUES
                    );
                    heard = Instant::now();
                    if told_unreachable {
                        told_unreachable = false;
                        self.answers(&watch);
                    }
                }
                Err(Unsubscribed::Unanswered) if leaving => {
                    self.tell(Happening::Left { node_id });
                    return;
                }
                Err(Unsubscribed::Unanswered) => {
                    if !told_unreachable && heard.elapsed() >= longest {
                        told_unreachable = true;
                        self.tell(Happening::Unreachable { node_id });
                    }
                }
            }
            Timer::after(embassy(within(ceiling))).await;
            ceiling = (ceiling * 2).min(LONGEST_WAIT);
        }
    }

    /// Tells the runtime what the device reported: the clusters it watches
    /// the device for, and what the device now says of itself, when that is
    /// news.
    fn told(&self, watch: &Watch, untold: Untold) {
        self.tell(Happening::Reported {
            node_id: watch.node_id,
            received_at_ms: untold.received_at_ms,
            clusters: untold.clusters,
            description: untold.description,
        });
    }

    /// Tells the runtime that the device answers, and no more.
    fn answers(&self, watch: &Watch) {
        self.told(
            watch,
            Untold {
                received_at_ms: now_unix_ms(),
                ..Untold::default()
            },
        );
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
        let least = StdDuration::from_millis(watch.min_interval_ms);
        let mut pace = Pace::new(least, Instant::now());
        let leaving = loop {
            let left = (subscribed.longest + LAPSE_MARGIN).saturating_sub(heard.elapsed());
            let next = select4(
                pin!(route.next()),
                pin!(Timer::after(embassy(left))),
                pin!(self.closed(subscribed.session)),
                pin!(async {
                    match pace.wait(Instant::now()) {
                        Some(wait) => Timer::after(embassy(wait)).await,
                        None => core::future::pending().await,
                    }
                }),
            )
            .await;
            match next {
                Either4::First((id, mut report)) if id == subscribed.id => {
                    *heard = Instant::now();
                    self.lines.heard.now(watch.node_id);
                    let description = if identity.take(&mut report.clusters) {
                        identity.news()
                    } else {
                        None
                    };
                    pace.add(report.clusters, description, now_unix_ms());
                    if index.is_some_and(|index| report.leaving.contains(&index)) {
                        break true;
                    }
                }
                // One the device opened before this.
                Either4::First(_) => {}
                Either4::Second(()) | Either4::Third(()) => break false,
                Either4::Fourth(()) => {}
            }
            if let Some(untold) = pace.take(Instant::now()) {
                self.told(watch, untold);
            }
        };
        if let Some(untold) = pace.rest() {
            self.told(watch, untold);
        }
        leaving
    }

    /// Has the device say where people are, and go on saying it, for as
    /// long as it is watched for that. One that refuses is asked again only
    /// as often as one that doesn't.
    async fn ask_positions(&self, watch: &Watch) {
        if watch.positions.is_empty() {
            return core::future::pending().await;
        }
        let node_id = watch.node_id;
        loop {
            let mut wait = positions::AGAIN;
            for (endpoint, cluster) in &watch.positions {
                let Some(asking) = positions::asking(*endpoint, *cluster) else {
                    continue;
                };
                self.unless_removing(node_id).await;
                let asked = self
                    .bounded(STEP_SECS, async {
                        send(self.reach(node_id).await?, node_id, &asking).await
                    })
                    .await;
                match asked {
                    Ok(Answered::Done) => {}
                    Ok(Answered::Status(status)) => log::warn!(
                        "matter: node {node_id:016X} refused to say where people are: status {status:#04x}"
                    ),
                    _ => wait = positions::RETRY,
                }
            }
            Timer::after(embassy(wait)).await;
        }
    }

    /// The index of this fabric among those the device holds.
    async fn index(&self, node_id: u64) -> Option<u8> {
        self.bounded(INDEX_SECS, async {
            self.reach(node_id)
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

    /// Resolves once session `session` is gone, or another has replaced it.
    async fn closed(&self, session: u32) {
        loop {
            let removed = self.matter.transport().wait_session_removed();
            let open = self
                .matter
                .with_state(|state| state.sessions.iter().any(|known| known.id == session));
            if !open || self.is_replaced(session) {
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
        route.waiting.borrow_mut().take();
        let node_id = watch.node_id;
        let had = self.session(node_id);
        let place = if had.is_none() {
            let _ = opening.0.send(()).await;
            Some(Place(&opening.1))
        } else {
            None
        };
        let opened = select(
            pin!(self.reach(node_id)),
            Timer::after(Duration::from_secs(STEP_SECS)),
        )
        .await;
        drop(place);
        let exchange = match opened {
            Either::First(Ok(exchange)) => exchange,
            Either::First(Err(error)) => {
                // It says so before it has shown what it is, as anything on
                // the network may, so it is a device that doesn't answer.
                if error.code() == ErrorCode::NoSharedTrustRoots {
                    self.disowned(node_id);
                }
                return Err(Unsubscribed::Unanswered);
            }
            Either::Second(()) => return Err(Unsubscribed::Unanswered),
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
            Either::First(Ok(None)) => Err(Unsubscribed::TooLong),
            Either::First(Ok(Some((id, longest, first)))) => {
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
                self.unheard(node_id, session);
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
    /// has it, and refused when no task follows its subscription or it goes
    /// on past the limits, so the device ends it. Anything else a device
    /// sends unasked is dropped.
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
        self.heard(node_id, session);
        let route = routes.borrow().get(&node_id).cloned();
        let turn = route.as_ref().map(|route| route.begin());
        let clusters = route
            .as_ref()
            .map(|route| route.clusters.clone())
            .unwrap_or_default();
        // Its device began another report, or is watched afresh.
        let given_up = || {
            route.as_ref().is_some_and(|route| {
                Some(route.turn.get()) != turn
                    || !routes
                        .borrow()
                        .get(&node_id)
                        .is_some_and(|current| Rc::ptr_eq(current, route))
            })
        };
        let positions = route.as_ref().is_some_and(|route| route.positions);
        let mut gathered = Gathered::new(&clusters, positions);
        let ends = Instant::now() + StdDuration::from_secs(REPORT_SECS);
        loop {
            let (id, more, quiet, fits) = {
                let left = ends
                    .saturating_duration_since(Instant::now())
                    .min(StdDuration::from_secs(PIECE_SECS));
                let received = select3(
                    pin!(exchange.recv()),
                    Timer::after(embassy(left)),
                    core::future::poll_fn(|_| {
                        if given_up() {
                            core::task::Poll::Ready(())
                        } else {
                            core::task::Poll::Pending
                        }
                    }),
                )
                .await;
                let message = match received {
                    Either3::First(message) => message?,
                    Either3::Second(()) | Either3::Third(()) => return Ok(()),
                };
                let meta = message.meta();
                if meta.proto_id != PROTO_ID_INTERACTION_MODEL
                    || meta.proto_opcode != OpCode::ReportData as u8
                {
                    return Ok(());
                }
                let element = TLVElement::new(message.payload());
                let report = ReportDataResp::from_tlv(&element)?;
                (
                    report.subscription_id,
                    report.more_chunks.unwrap_or(false),
                    report.suppress_response.unwrap_or(false),
                    gathered.add(&report).is_ok(),
                )
            };
            let followed = route.as_ref().filter(|route| {
                id.is_some() && (route.subscribing.get() || route.current.get() == id)
            });
            let status = match (followed, id) {
                (Some(_), Some(_)) if !fits => {
                    log::warn!(
                        "matter: node {node_id:016X}'s report went on past {} messages or {} values, so it was dropped",
                        answers::PIECES,
                        answers::VALUES
                    );
                    IMStatusCode::ResourceExhausted
                }
                (Some(route), Some(id)) => {
                    if !more {
                        let whole =
                            core::mem::replace(&mut gathered, Gathered::new(&clusters, positions));
                        route.hand(id, whole.whole());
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
/// device goes without a report, and its first report; `None` when that
/// goes on past the limits.
async fn subscribe_on(
    exchange: Exchange<'_>,
    watch: &Watch,
    everything: bool,
) -> Result<Option<(u32, StdDuration, Whole)>, Error> {
    let paths = paths(&watch.clusters, everything);
    let urgent = |path| EventPath {
        is_urgent: Some(true),
        ..EventPath::from_gp(&path)
    };
    let mut events = vec![urgent(GenericPath::new(
        Some(ROOT),
        Some(BASIC_INFORMATION),
        Some(LEAVE),
    ))];
    for (endpoint, cluster) in &watch.positions {
        events.extend(
            positions::events()
                .filter(|(source, _)| source == cluster)
                .map(|(_, event)| {
                    urgent(GenericPath::new(
                        Some(*endpoint),
                        Some(*cluster),
                        Some(event),
                    ))
                }),
        );
    }
    let least = seconds(watch.min_interval_ms);
    let longest = seconds(watch.max_interval_ms).max(least).max(1);
    let mut chunk = exchange
        .subscribe_with(|request| {
            request
                .keep_subs(false)?
                .min_int_floor(least)?
                .max_int_ceil(longest)?
                .attr_requests_from(&paths)?
                .event_requests_from(&events)?
                .fabric_filtered(true)?
                .end()
        })
        .await?;
    // The events a first report gives are of the past.
    let mut gathered = Gathered::new(&watch.clusters, false);
    loop {
        if gathered.add(&chunk.response()?).is_err() {
            return Ok(None);
        }
        match chunk.complete().await? {
            SubscribeOutcome::NextChunk(next) => chunk = next,
            SubscribeOutcome::Established(agreed) => {
                return Ok(Some((
                    agreed.subscription_id,
                    quiet_for(agreed.max_int, longest),
                    gathered.whole(),
                )));
            }
        }
    }
}

/// How long a device that says `agreed` seconds, asked for `asked`, is
/// taken to go without a report.
fn quiet_for(agreed: u16, asked: u16) -> StdDuration {
    let seconds = |count: u16| StdDuration::from_secs(u64::from(count));
    seconds(agreed).min(seconds(asked).max(LONGEST_QUIET))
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
        let mut first = vec![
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
        ];
        assert!(identity.take(&mut first));
        assert_eq!(first.len(), 1, "the plug's switch is left");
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

        let mut switched = vec![reported(1, 0x0006, vec![(0, Tlv::Bool(false))])];
        assert!(!identity.take(&mut switched));

        let mut updated = vec![reported(
            0,
            BASIC_INFORMATION,
            vec![(SOFTWARE_VERSION, Tlv::Text("1.1".into()))],
        )];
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
        let mut said = vec![reported(0, DESCRIPTOR, vec![(PARTS_LIST, list(&[1, 2]))])];
        assert!(identity.take(&mut said));
        assert!(identity.description().is_none());
    }

    #[test]
    fn a_device_is_quiet_for_an_hour_at_most_whatever_it_says() {
        assert_eq!(quiet_for(300, 60), StdDuration::from_secs(300));
        assert_eq!(quiet_for(u16::MAX, 60), LONGEST_QUIET);
        assert_eq!(quiet_for(3_600, 3_600), LONGEST_QUIET);
    }

    #[test]
    fn what_a_device_says_of_itself_is_kept_for_so_many_endpoints() {
        let mut identity = Identity::default();
        for endpoint in 0..u16::MAX {
            identity.take(&mut vec![reported(
                endpoint,
                DESCRIPTOR,
                vec![(SERVER_LIST, list(&[0x1D]))],
            )]);
        }
        assert_eq!(identity.said.len(), 2 * (device::MAX_ENDPOINTS + 1));
    }

    #[test]
    fn the_runtime_is_told_no_sooner_than_the_least_time_after_the_last() {
        let start = Instant::now();
        let at = |ms: u64| start + StdDuration::from_millis(ms);
        let switched = |on| vec![reported(1, 0x0006, vec![(0, Tlv::Bool(on))])];
        let mut pace = Pace::new(StdDuration::from_secs(1), start);
        assert!(pace.wait(at(0)).is_none(), "nothing is held");
        // A device that reports a change every ten milliseconds.
        let mut told = Vec::new();
        for ms in (10..=3_000).step_by(10) {
            pace.add(switched(ms % 20 == 0), None, i64::try_from(ms).unwrap());
            if let Some(untold) = pace.take(at(ms)) {
                told.push((untold.received_at_ms, untold.clusters));
            }
        }
        assert_eq!(
            told,
            vec![
                (1_000, switched(true)),
                (2_000, switched(true)),
                (3_000, switched(true)),
            ]
        );
        // One after a quiet time is told at once, and one held as the
        // subscription ends is told then.
        pace.add(switched(false), None, 9_000);
        assert!(pace.take(at(9_000)).is_some());
        pace.add(switched(true), None, 9_010);
        assert_eq!(pace.wait(at(9_010)), Some(StdDuration::from_millis(990)));
        assert!(pace.take(at(9_010)).is_none());
        assert!(pace.rest().is_some());
    }

    #[test]
    fn a_later_report_goes_over_an_earlier_one_attribute_by_attribute() {
        let mut clusters = vec![reported(
            1,
            0x0201,
            vec![(0, Tlv::Signed(2100)), (0x50, list(&[1, 2]))],
        )];
        let mut news = reported(1, 0x0201, vec![(0x50, list(&[3])), (1, Tlv::Null)]);
        news.version = Some(2);
        let switched = reported(2, 0x0006, vec![(0, Tlv::Bool(true))]);
        merge(&mut clusters, vec![news.clone(), switched.clone()]);
        assert_eq!(
            clusters,
            vec![
                Reported {
                    version: Some(2),
                    ..reported(
                        1,
                        0x0201,
                        vec![(0, Tlv::Signed(2100)), (0x50, list(&[3])), (1, Tlv::Null)],
                    )
                },
                switched.clone(),
            ]
        );
        let once = clusters.clone();
        merge(&mut clusters, vec![news, switched]);
        assert_eq!(clusters, once, "the same again changes nothing");
    }
}
