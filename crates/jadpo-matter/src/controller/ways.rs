//! Which way a device is reached (area 11, "Both at once"; chunk MT14): by
//! the radio of Jadpo's own, on whose network it registered, or over IP,
//! where mDNS finds it.
//!
//! - **A session is opened** by the radio where the device is registered
//!   there, and over IP where it isn't. The other way is tried beside the
//!   first once that has failed or [`HEAD_START`] has passed, and the first
//!   session to open is the one kept. Whatever a network says of a device is
//!   only where to look, and its certificate says who it is, so someone who
//!   answers for another's costs a session that head start at most.
//! - **A device the radio couldn't reach** where IP could is looked for over
//!   IP first for a minute, which doubles each time it happens again
//!   ([`Ways`]). So is one that opened a session by the radio and then left
//!   [`UNHEARD`] requests in a row without an answer.
//! - **A session follows its way**: one by the radio isn't used while the
//!   radio is off its network. [`Node::moves`] opens another over IP for a
//!   device found there, and one by the radio again once the radio has
//!   lasted. One whose last request had no answer isn't used until the
//!   device is heard on it: the next request opens another.
//! - **A session is replaced, never changed under a request.** The new one
//!   opens first. The old takes no more requests, its subscription is opened
//!   on the new, and it is closed once those on it have ended. So a request
//!   goes on one session, sent again there alone until the device
//!   acknowledges it, which the device tells from a second; and one that has
//!   no answer is never sent again on another.
//!
//! A controller with no radio has none of this: rs-matter opens its
//! sessions, or [`Node::over_ip`] where `interface:` names an interface,
//! since rs-matter tries every address mDNS gives.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use rs_matter::sc::case::CaseInitiator;
use rs_matter::transport::session::{PeerMrpParams, Session, SessionState};
use rs_matter::transport::{CaseSetupTurn, network::MatterRemoteService};

use super::*;
use crate::mesh::by_radio;

/// How long the way tried first has before the other is tried beside it: a
/// command waits five seconds in all unless it says otherwise.
const HEAD_START: StdDuration = StdDuration::from_millis(1_500);

/// How long a device is looked for as its session is opened, as rs-matter
/// has it; and by [`Node::moves`], which shares rs-matter's one search at a
/// time with every command that waits for one.
const SEARCH: StdDuration = StdDuration::from_secs(5);
const SEARCH_ASIDE: StdDuration = StdDuration::from_millis(1_500);

/// How often what is registered on the radio's network is looked at.
const EVERY: StdDuration = StdDuration::from_millis(50);

/// How often [`Node::moves`] looks at the radio and the sessions, and how
/// long it leaves searches to others after one of its own that found
/// nothing.
const LOOKS: StdDuration = StdDuration::from_millis(500);
const RESTS: StdDuration = StdDuration::from_secs(3);

/// How long the radio is off its network before the devices reached by it
/// are looked for over IP, unasked.
const GONE: StdDuration = StdDuration::from_secs(2);

/// How long the radio has been on its network before a device reached over
/// IP goes back to it, which doubles each time it is lost before
/// [`LASTED`], up to the longest.
const SETTLED: StdDuration = StdDuration::from_secs(15);
const LONGEST_SETTLING: StdDuration = StdDuration::from_secs(15 * 60);

/// How long a way has worked for its earlier failures not to count.
const LASTED: StdDuration = StdDuration::from_secs(10 * 60);

/// How long a device the radio couldn't reach is reached over IP first.
const MISSED: StdDuration = StdDuration::from_secs(60);
const LONGEST_MISSED: StdDuration = StdDuration::from_secs(3_600);

/// How many requests in a row have no answer by the radio before the device
/// counts as one it couldn't reach. One alone may be a device that is slow.
const UNHEARD: u32 = 2;

/// How long a session that was replaced stays with no request on it, since
/// what reads a device asks several things in a row on one.
const LINGERS: StdDuration = StdDuration::from_secs(5);

/// How long a device that IP didn't find isn't looked for there, unasked.
const UNFOUND: StdDuration = StdDuration::from_secs(5);
const LONGEST_UNFOUND: StdDuration = StdDuration::from_secs(5 * 60);

/// A way to a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    Radio,
    Ip,
}

/// Something that isn't tried until a time, further off with each failure.
#[derive(Default)]
struct Held {
    until: Option<Instant>,
    failures: u32,
}

impl Held {
    fn failed(&mut self, now: Instant, first: StdDuration, longest: StdDuration) {
        let wait = first
            .saturating_mul(1u32.checked_shl(self.failures).unwrap_or(u32::MAX))
            .min(longest);
        self.failures = self.failures.saturating_add(1);
        self.until = now.checked_add(wait);
    }

    fn passed(&self, now: Instant) -> bool {
        self.until.is_none_or(|until| until <= now)
    }
}

/// What has come of the ways to one device.
#[derive(Default)]
struct Tried {
    by_radio: Held,
    /// Since when the radio has reached it, if it does.
    since: Option<Instant>,
    /// Requests by the radio in a row that had no answer.
    unheard: u32,
    over_ip: Held,
    /// When [`Node::moves`] last tried to move it.
    looked: Option<Instant>,
}

impl Tried {
    /// Notes that the radio reaches it no more: how often it didn't before
    /// no longer counts where it did for long.
    fn left(&mut self, now: Instant) {
        let lasted = |since: Instant| now.saturating_duration_since(since) >= LASTED;
        if self.since.take().is_some_and(lasted) {
            self.by_radio.failures = 0;
        }
        self.unheard = 0;
    }
}

/// What has come of the ways to every device, and of the radio itself.
pub(super) struct Ways {
    on: bool,
    /// Since when the radio is on its network, or off it.
    since: Instant,
    settles: StdDuration,
    devices: BTreeMap<u64, Tried>,
}

impl Ways {
    pub(super) fn new(now: Instant) -> Ways {
        Ways {
            on: false,
            since: now,
            settles: SETTLED,
            devices: BTreeMap::new(),
        }
    }

    /// Notes whether the radio is on its network `now`.
    fn radio(&mut self, on: bool, now: Instant) {
        if on == self.on {
            return;
        }
        if self.on {
            self.settles = if now.saturating_duration_since(self.since) < LASTED {
                self.settles.saturating_mul(2).min(LONGEST_SETTLING)
            } else {
                SETTLED
            };
            for tried in self.devices.values_mut() {
                tried.over_ip = Held::default();
            }
        }
        self.on = on;
        self.since = now;
    }

    /// Which way to try first for a device `registered` on the radio's
    /// network, or not.
    fn first(&self, node_id: u64, registered: bool, now: Instant) -> Way {
        let held = |tried: &Tried| !tried.by_radio.passed(now);
        if registered && !self.devices.get(&node_id).is_some_and(held) {
            Way::Radio
        } else {
            Way::Ip
        }
    }

    /// Notes that a session opened to the device by `way`; `missed` says
    /// that the radio was tried too, and didn't do it.
    fn opened(&mut self, node_id: u64, way: Way, missed: bool, now: Instant) {
        if missed {
            self.missed(node_id, now);
        }
        let tried = self.devices.entry(node_id).or_default();
        match way {
            Way::Radio => {
                tried.since.get_or_insert(now);
                tried.by_radio.until = None;
            }
            Way::Ip => {
                tried.left(now);
                tried.over_ip = Held::default();
            }
        }
    }

    /// Notes that the radio, on its network, didn't reach the device.
    fn missed(&mut self, node_id: u64, now: Instant) {
        let tried = self.devices.entry(node_id).or_default();
        tried.left(now);
        tried.by_radio.failed(now, MISSED, LONGEST_MISSED);
    }

    /// Notes that a request by the radio, on its network, had no answer.
    fn unheard(&mut self, node_id: u64, now: Instant) {
        let tried = self.devices.entry(node_id).or_default();
        tried.unheard += 1;
        if tried.unheard >= UNHEARD {
            self.missed(node_id, now);
        }
    }

    /// Notes that the device was heard on a session.
    fn heard(&mut self, node_id: u64) {
        if let Some(tried) = self.devices.get_mut(&node_id) {
            tried.unheard = 0;
        }
    }

    /// Notes that a device wasn't moved to `way`.
    fn unmoved(&mut self, node_id: u64, way: Way, now: Instant) {
        match way {
            // One lost meanwhile says nothing of the device.
            Way::Radio if !self.on => {}
            Way::Radio => self.missed(node_id, now),
            Way::Ip => {
                let tried = self.devices.entry(node_id).or_default();
                tried.over_ip.failed(now, UNFOUND, LONGEST_UNFOUND);
            }
        }
    }

    /// Which way a device reached by `way` is to be moved to `now`, if it
    /// is: over IP once the radio is gone, and back once it has settled,
    /// where the device is `registered` still.
    fn due(&self, node_id: u64, way: Way, registered: bool, now: Instant) -> Option<Way> {
        let stood = now.saturating_duration_since(self.since);
        let tried = self.devices.get(&node_id);
        let passed = |held: fn(&Tried) -> &Held| tried.is_none_or(|tried| held(tried).passed(now));
        match way {
            Way::Radio => {
                (!self.on && stood >= GONE && passed(|tried| &tried.over_ip)).then_some(Way::Ip)
            }
            Way::Ip => {
                (self.on && stood >= self.settles && registered && passed(|tried| &tried.by_radio))
                    .then_some(Way::Radio)
            }
        }
    }

    /// Forgets a device that is no longer the fabric's.
    pub(super) fn forget(&mut self, node_id: u64) {
        self.devices.remove(&node_id);
    }
}

/// The sessions that have been replaced, and when: each is closed once the
/// requests on it have ended.
pub(super) type Replaced = std::cell::RefCell<BTreeMap<u32, Instant>>;

/// The sessions whose last request had no answer.
pub(super) type Doubted = std::cell::RefCell<BTreeSet<u32>>;

/// What the first of `one` and `other` to do it gives, `other` begun once
/// `one` has failed or `start` has passed; else why neither did.
async fn either<T, E>(
    one: impl Future<Output = Result<T, E>>,
    other: impl Future<Output = Result<T, E>>,
    start: StdDuration,
) -> Result<T, (E, E)> {
    let (mut one, mut other) = (pin!(one), pin!(other));
    let mut failed = match select(&mut one, Timer::after(embassy(start))).await {
        Either::First(Ok(done)) => return Ok(done),
        Either::First(Err(error)) => (Some(error), None),
        Either::Second(()) => (None, None),
    };
    core::future::poll_fn(|cx| {
        use core::task::Poll;
        if failed.0.is_none()
            && let Poll::Ready(done) = one.as_mut().poll(cx)
        {
            match done {
                Ok(done) => return Poll::Ready(Ok(done)),
                Err(error) => failed.0 = Some(error),
            }
        }
        if failed.1.is_none()
            && let Poll::Ready(done) = other.as_mut().poll(cx)
        {
            match done {
                Ok(done) => return Poll::Ready(Ok(done)),
                Err(error) => failed.1 = Some(error),
            }
        }
        match (failed.0.take(), failed.1.take()) {
            (Some(one), Some(other)) => Poll::Ready(Err((one, other))),
            still => {
                failed = still;
                Poll::Pending
            }
        }
    })
    .await
}

/// Of why neither of two tries worked, what says more: that something answered, then
/// that nothing did at a place it was found, then that it wasn't found.
fn telling((one, other): (Error, Error)) -> Error {
    let says = |error: &Error| match error.code() {
        ErrorCode::NotFound => 0,
        _ if error.is_peer_unresponsive() => 1,
        _ => 2,
    };
    if says(&other) > says(&one) {
        other
    } else {
        one
    }
}

impl<C: Crypto> Node<'_, C> {
    /// An exchange on the device's operational session, one opened the way
    /// it is to be reached where there is none to use.
    pub(super) async fn reach(&self, node_id: u64) -> Result<Exchange<'_>, Error> {
        if !self.mesh.is_there() && self.mdns.only.is_none() {
            return Exchange::initiate(self.matter, self.crypto, self.fab_idx, node_id).await;
        }
        let transport = self.matter.transport();
        loop {
            if let Some(session) = self.session(node_id) {
                return Exchange::initiate_for_session(transport, self.crypto, session);
            }
            // Those that want a session with one device share the opening.
            match transport.case_setups().enter(self.fab_idx, node_id) {
                CaseSetupTurn::Wait(opening) => opening.wait().await?,
                CaseSetupTurn::Establish(mut opening) => {
                    let session = if self.mesh.is_there() {
                        Box::pin(self.open_session(node_id)).await
                    } else {
                        Box::pin(self.over_ip(node_id, SEARCH)).await
                    };
                    let session = session.inspect_err(|error| opening.fail(error))?;
                    return Exchange::initiate_for_session(transport, self.crypto, session);
                }
            }
        }
    }

    /// The device's session a request goes on now, if it has one: the
    /// newest, but for one whose last request had no answer, and one by the
    /// radio while that is off its network.
    pub(super) fn session(&self, node_id: u64) -> Option<u32> {
        let on = self.mesh.is_on();
        let (replaced, doubted) = (self.replaced.borrow(), self.doubted.borrow());
        self.matter.with_state(|state| {
            state
                .sessions
                .iter()
                .filter(|known| self.is_with(known, node_id))
                .filter(|known| known.state() == SessionState::Active)
                .filter(|known| on || !by_radio(&known.get_peer_addr()))
                .map(Session::id)
                .filter(|id| !replaced.contains_key(id) && !doubted.contains(id))
                .max()
        })
    }

    /// Notes that a request on `session` had no answer.
    pub(super) fn unheard(&self, node_id: u64, session: u32) {
        if !self.mesh.is_there() {
            return;
        }
        self.doubted.borrow_mut().insert(session);
        let by_radio = self.matter.with_state(|state| {
            let known = state.sessions.iter().find(|known| known.id == session);
            known.is_some_and(|known| by_radio(&known.get_peer_addr()))
        });
        if by_radio && self.mesh.is_on() {
            self.ways.borrow_mut().unheard(node_id, Instant::now());
        }
    }

    /// Notes that the device was heard on `session`.
    pub(super) fn heard(&self, node_id: u64, session: u32) {
        self.doubted.borrow_mut().remove(&session);
        self.ways.borrow_mut().heard(node_id);
    }

    /// Whether `session` has been replaced by another with its device.
    pub(super) fn is_replaced(&self, session: u32) -> bool {
        self.replaced.borrow().contains_key(&session)
    }

    /// Whether `session` is an operational one with the device.
    fn is_with(&self, session: &Session, node_id: u64) -> bool {
        matches!(session.get_session_mode(), SessionMode::Case { .. })
            && session.get_local_fabric_idx() == self.fab_idx.get()
            && session.get_peer_node_id() == Some(node_id)
    }

    /// The device as its networks name it.
    fn service(&self, node_id: u64) -> Option<MatterRemoteService> {
        let fabric = self.matter.with_state(|state| {
            let fabric = state.fabrics.fabric(self.fab_idx).ok()?;
            Some(fabric.compressed_fabric_id())
        })?;
        Some(MatterRemoteService::Operational {
            compressed_fabric_id: fabric,
            node_id,
        })
    }

    /// Where the device is on the radio's network, if it is registered
    /// there now.
    pub(super) fn registered(&self, node_id: u64) -> Option<(Vec<Address>, PeerMrpParams)> {
        let mut name = rs_matter::utils::storage::String::<128>::new();
        self.service(node_id)?.instance_name(&mut name);
        self.mesh.registered(name.split('.').next()?)
    }

    /// Says which devices are on the radio's network to each who asks,
    /// beside whatever else is under way, until the controller stops.
    pub(super) async fn placings(&self) {
        while let Ok(answer) = self.lines.placings.recv().await {
            let _ = answer.try_send(self.on_radio());
        }
    }

    /// The devices registered on the radio's network or reached through it,
    /// and whether each is reached through it now: by the session a request
    /// would go on, or the way tried first where there is none.
    fn on_radio(&self) -> OnRadio {
        if !self.mesh.is_on() {
            return OnRadio::new();
        }
        let now = Instant::now();
        let mut found: BTreeSet<u64> = self.matter.with_state(|state| {
            let Ok(fabric) = state.fabrics.fabric(self.fab_idx) else {
                return BTreeSet::new();
            };
            self.mesh.nodes(fabric.compressed_fabric_id())
        });
        let registered = found.clone();
        let by_session: BTreeMap<u32, (u64, bool)> = self.matter.with_state(|state| {
            let with = |known: &Session| {
                let node_id = known.get_peer_node_id()?;
                self.is_with(known, node_id)
                    .then(|| (known.id, (node_id, by_radio(&known.get_peer_addr()))))
            };
            state.sessions.iter().filter_map(with).collect()
        });
        let through = by_session.values().filter(|(_, radio)| *radio);
        found.extend(through.map(|(node_id, _)| *node_id));
        let ways = self.ways.borrow();
        let reached = |node_id: u64| match self.session(node_id) {
            Some(session) => by_session.get(&session).is_some_and(|(_, radio)| *radio),
            None => ways.first(node_id, registered.contains(&node_id), now) == Way::Radio,
        };
        found
            .into_iter()
            .map(|node| (node, reached(node)))
            .collect()
    }

    /// Opens a session with the device, by the radio or over IP.
    async fn open_session(&self, node_id: u64) -> Result<u32, Error> {
        let registered = self.registered(node_id).is_some();
        let first = self
            .ways
            .borrow()
            .first(node_id, registered, Instant::now());
        let radio = async {
            let opened = self.by_radio(node_id, SEARCH).await?;
            Ok((opened, Way::Radio))
        };
        let ip = async {
            let opened = self.over_ip(node_id, SEARCH).await?;
            Ok((opened, Way::Ip))
        };
        // Nothing waits for a radio that doesn't have the device.
        let start = if registered {
            HEAD_START
        } else {
            StdDuration::ZERO
        };
        let opened = match first {
            Way::Radio => either(radio, ip, start).await,
            Way::Ip => either(ip, radio, start).await,
        };
        let (session, way) = opened.map_err(telling)?;
        let missed = first == Way::Radio && way == Way::Ip && self.mesh.is_on();
        self.opened(node_id, session, way, missed);
        Ok(session)
    }

    /// Notes that `session` is the device's from now on, in place of any
    /// other.
    fn opened(&self, node_id: u64, session: u32, way: Way, missed: bool) {
        let now = Instant::now();
        self.ways.borrow_mut().opened(node_id, way, missed, now);
        let others: Vec<u32> = self.matter.with_state(|state| {
            let all = state.sessions.iter();
            all.filter(|known| known.id != session && self.is_with(known, node_id))
                .map(Session::id)
                .collect()
        });
        if others.is_empty() {
            return;
        }
        let mut replaced = self.replaced.borrow_mut();
        for other in others {
            replaced.entry(other).or_insert(now);
        }
        drop(replaced);
        // A subscription on one looks whether it is.
        self.matter.transport().notify_session_removed();
    }

    /// A session with the device by the radio, once it is registered there,
    /// within `search`.
    async fn by_radio(&self, node_id: u64, search: StdDuration) -> Result<u32, Error> {
        let ends = Instant::now() + search;
        let (addresses, pace) = loop {
            if let Some(found) = self.registered(node_id) {
                break found;
            }
            if Instant::now() >= ends {
                return Err(ErrorCode::NotFound.into());
            }
            Timer::after(embassy(EVERY)).await;
        };
        self.handshake(node_id, &addresses, &pace).await
    }

    /// A session with the device where mDNS finds it, within `search`: but
    /// for where Jadpo itself says it is, as its Thread network's border
    /// router, which is by the radio again, and for where another interface
    /// than the one `interface:` names leads.
    async fn over_ip(&self, node_id: u64, search: StdDuration) -> Result<u32, Error> {
        let service = self.service(node_id).ok_or(ErrorCode::NoFabricId)?;
        let ends = Instant::now() + search;
        let (found, addresses) = loop {
            let left = ends.saturating_duration_since(Instant::now());
            let left = u32::try_from(left.as_millis()).unwrap_or(u32::MAX).max(1);
            let found = self
                .matter
                .transport()
                .resolve(service.clone(), left)
                .await?;
            let addresses = found.addrs.iter().copied().map(Address::Udp);
            let addresses: Vec<Address> = addresses
                .filter(|at| !self.mesh.is_own(at))
                .filter(|at| self.mdns.only.is_none() || self.mdns.place(at) == Place::Reached)
                .collect();
            // Bonjour answers for one interface at a time, so an answer that
            // is all another's may have one to try behind it: the next search
            // prefers a different one.
            if !addresses.is_empty() || self.mdns.only.is_none() || Instant::now() >= ends {
                break (found, addresses);
            }
            Timer::after(embassy(EVERY)).await;
        };
        self.handshake(node_id, &addresses, &found.peer_mrp_params())
            .await
    }

    /// Opens a session with the device at the first of `addresses` where it
    /// is. What refuses at one may be a stranger, so the rest are tried too.
    async fn handshake(
        &self,
        node_id: u64,
        addresses: &[Address],
        pace: &PeerMrpParams,
    ) -> Result<u32, Error> {
        let sessions = |way: Option<bool>| -> Vec<u32> {
            self.matter.with_state(|state| {
                let all = state.sessions.iter();
                all.filter(|known| self.is_with(known, node_id))
                    .filter(|known| {
                        way.is_none_or(|radio| by_radio(&known.get_peer_addr()) == radio)
                    })
                    .map(Session::id)
                    .collect()
            })
        };
        let mut last = Error::from(ErrorCode::NotFound);
        for address in addresses {
            let before = sessions(None);
            let exchange = self
                .matter
                .transport()
                .initiate_plaintext(self.crypto, *address)
                .await;
            let opened = match exchange {
                Ok(exchange) => {
                    CaseInitiator::perform(
                        self.matter,
                        exchange,
                        self.crypto,
                        self.fab_idx,
                        node_id,
                        Some(pace),
                    )
                    .await
                }
                Err(error) => Err(error),
            };
            match opened {
                // The newest there wasn't before, by this way.
                Ok(()) => {
                    let new = |id: &u32| !before.contains(id);
                    let opened = sessions(Some(by_radio(address))).into_iter().filter(new);
                    return opened.max().ok_or(ErrorCode::NoSession.into());
                }
                Err(error) => last = telling((last, error)),
            }
        }
        Err(last)
    }

    /// Keeps each device on the way it is to be reached by, and closes the
    /// sessions replaced, until dropped.
    pub(super) async fn moves(&self) {
        if !self.mesh.is_there() {
            return core::future::pending().await;
        }
        let looking = async {
            loop {
                self.ways
                    .borrow_mut()
                    .radio(self.mesh.is_on(), Instant::now());
                self.close_replaced();
                Timer::after(embassy(LOOKS)).await;
            }
        };
        let moving = async {
            loop {
                Timer::after(embassy(LOOKS)).await;
                if let Some((node_id, way)) = self.due()
                    && !self.move_to(node_id, way).await
                {
                    Timer::after(embassy(RESTS)).await;
                }
            }
        };
        let _: ((), ()) = futures_lite::future::zip(looking, moving).await;
    }

    /// The device to move now, and to which way: of several, the one that
    /// was last tried the longest ago.
    fn due(&self) -> Option<(u64, Way)> {
        let now = Instant::now();
        let replaced = self.replaced.borrow();
        // The newest session of each device.
        let mut sessions: BTreeMap<u64, (u32, Way)> = BTreeMap::new();
        self.matter.with_state(|state| {
            for known in state.sessions.iter() {
                let Some(node_id) = known.get_peer_node_id() else {
                    continue;
                };
                if !self.is_with(known, node_id)
                    || known.state() != SessionState::Active
                    || replaced.contains_key(&known.id)
                    || sessions.get(&node_id).is_some_and(|(id, _)| *id > known.id)
                {
                    continue;
                }
                let way = if by_radio(&known.get_peer_addr()) {
                    Way::Radio
                } else {
                    Way::Ip
                };
                sessions.insert(node_id, (known.id, way));
            }
        });
        let removing = self.removing.borrow();
        let mut ways = self.ways.borrow_mut();
        let looked = |ways: &Ways, node_id: u64| {
            let tried = ways.devices.get(&node_id);
            tried.and_then(|tried| tried.looked)
        };
        let next = sessions
            .into_iter()
            .filter(|(node_id, _)| !removing.contains(node_id))
            .filter_map(|(node_id, (_, way))| {
                let registered = way == Way::Ip && self.registered(node_id).is_some();
                Some((node_id, ways.due(node_id, way, registered, now)?))
            })
            .min_by_key(|(node_id, _)| looked(&ways, *node_id))?;
        ways.devices.entry(next.0).or_default().looked = Some(now);
        Some(next)
    }

    /// Opens a session with the device by `way`, in place of the one it
    /// has, which it keeps where this fails; whether it did.
    async fn move_to(&self, node_id: u64, way: Way) -> bool {
        let opening = async {
            match way {
                Way::Radio => self.by_radio(node_id, StdDuration::ZERO).await,
                Way::Ip => self.over_ip(node_id, SEARCH_ASIDE).await,
            }
        };
        let opened = select(pin!(opening), Timer::after(Duration::from_secs(STEP_SECS))).await;
        match opened {
            // A radio that came back in the meantime has its device still.
            Either::First(Ok(session)) if way == Way::Radio || !self.mesh.is_on() => {
                self.opened(node_id, session, way, false);
                log::debug!("matter: node {node_id:016X} is reached by {way:?} from now on");
                true
            }
            Either::First(Ok(session)) => {
                self.replaced.borrow_mut().insert(session, Instant::now());
                true
            }
            Either::First(Err(_)) | Either::Second(()) => {
                let now = Instant::now();
                self.ways.borrow_mut().unmoved(node_id, way, now);
                false
            }
        }
    }

    /// Closes the sessions replaced whose requests have ended, or have had
    /// the longest a step waits.
    fn close_replaced(&self) {
        self.doubted.borrow_mut().retain(|id| {
            let there = |known: &Session| known.id == *id;
            self.matter
                .with_state(|state| state.sessions.iter().any(there))
        });
        let mut replaced = self.replaced.borrow_mut();
        if replaced.is_empty() {
            return;
        }
        let mut closed = false;
        self.matter.with_state(|state| {
            replaced.retain(|id, since| {
                let Some(known) = state.sessions.iter().find(|known| known.id == *id) else {
                    return false;
                };
                let most = if known.has_exchanges() {
                    StdDuration::from_secs(STEP_SECS)
                } else {
                    LINGERS
                };
                if since.elapsed() < most {
                    return true;
                }
                state.sessions.remove(*id);
                closed = true;
                false
            });
        });
        if closed {
            self.matter.transport().notify_session_removed();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NODE: u64 = 7;

    fn secs(count: u64) -> StdDuration {
        StdDuration::from_secs(count)
    }

    /// One whose radio has been on its network since `now`.
    fn on(now: Instant) -> Ways {
        let mut ways = Ways::new(now);
        ways.radio(true, now);
        ways
    }

    #[test]
    fn the_radio_is_first_for_its_own_devices_and_ip_for_the_rest() {
        let now = Instant::now();
        let ways = on(now);
        assert_eq!(ways.first(NODE, true, now), Way::Radio);
        assert_eq!(ways.first(NODE, false, now), Way::Ip);
    }

    #[test]
    fn a_device_the_radio_missed_is_reached_over_ip_first_for_longer_each_time() {
        let mut now = Instant::now();
        let mut ways = on(now);
        for wait in [60, 120, 240, 480, 960, 1_920, 3_600, 3_600] {
            ways.opened(NODE, Way::Ip, true, now);
            assert_eq!(ways.first(NODE, true, now + secs(wait - 1)), Way::Ip);
            assert_eq!(ways.due(NODE, Way::Ip, true, now + secs(wait - 1)), None);
            now += secs(wait);
            assert_eq!(ways.first(NODE, true, now), Way::Radio);
            assert_eq!(ways.due(NODE, Way::Ip, true, now), Some(Way::Radio));
            // The radio does it, and not for long.
            ways.opened(NODE, Way::Radio, false, now);
            now += secs(30);
        }
        // Another device has none of that.
        assert_eq!(ways.first(NODE + 1, true, now), Way::Radio);
        // Once it has lasted, the count begins again.
        ways.opened(NODE, Way::Radio, false, now);
        now += LASTED;
        ways.opened(NODE, Way::Ip, true, now);
        assert_eq!(ways.first(NODE, true, now + secs(60)), Way::Radio);
    }

    #[test]
    fn requests_unanswered_in_a_row_count_as_a_miss() {
        let now = Instant::now();
        let mut ways = on(now);
        ways.opened(NODE, Way::Radio, false, now);
        ways.unheard(NODE, now);
        ways.heard(NODE);
        ways.unheard(NODE, now);
        assert_eq!(ways.first(NODE, true, now), Way::Radio);
        ways.unheard(NODE, now);
        assert_eq!(ways.first(NODE, true, now), Way::Ip);
    }

    #[test]
    fn a_device_leaves_a_radio_that_is_gone_and_returns_once_it_has_settled() {
        let start = Instant::now();
        let mut ways = on(start);
        ways.opened(NODE, Way::Radio, false, start);
        // It had lasted, so this loss is a first one.
        let mut now = start + LASTED;
        ways.radio(false, now);
        assert_eq!(ways.due(NODE, Way::Radio, false, now + secs(1)), None);
        now += GONE;
        assert_eq!(ways.due(NODE, Way::Radio, false, now), Some(Way::Ip));
        ways.opened(NODE, Way::Ip, false, now);
        assert_eq!(ways.due(NODE, Way::Ip, true, now), None);

        for wait in [15, 30, 60, 120, 240, 480, 900, 900] {
            now += secs(5);
            ways.radio(true, now);
            assert_eq!(ways.due(NODE, Way::Ip, true, now + secs(wait - 1)), None);
            assert_eq!(ways.due(NODE, Way::Ip, false, now + secs(wait)), None);
            assert_eq!(
                ways.due(NODE, Way::Ip, true, now + secs(wait)),
                Some(Way::Radio)
            );
            now += secs(5);
            ways.radio(false, now);
        }
    }

    #[test]
    fn a_device_not_found_over_ip_is_looked_for_ever_less_until_the_next_loss() {
        let mut now = Instant::now();
        let mut ways = on(now);
        ways.radio(false, now);
        now += GONE;
        for wait in [5, 10, 20, 40, 80, 160, 300, 300] {
            assert_eq!(ways.due(NODE, Way::Radio, false, now), Some(Way::Ip));
            ways.unmoved(NODE, Way::Ip, now);
            assert_eq!(
                ways.due(NODE, Way::Radio, false, now + secs(wait - 1)),
                None
            );
            now += secs(wait);
        }
        ways.unmoved(NODE, Way::Ip, now);
        ways.radio(true, now);
        ways.radio(false, now);
        now += GONE;
        assert_eq!(ways.due(NODE, Way::Radio, false, now), Some(Way::Ip));
        // And none of it is held against its radio.
        ways.unmoved(NODE, Way::Radio, now);
        assert_eq!(ways.first(NODE, true, now), Way::Radio);
    }

    /// Gives `result` after `ms`.
    async fn after(ms: u64, result: Result<u8, u8>) -> Result<u8, u8> {
        Timer::after(Duration::from_millis(ms)).await;
        result
    }

    #[test]
    fn the_other_way_begins_when_the_first_fails_or_is_slow() {
        let run = |one, other, start| {
            let begun = Instant::now();
            let done = futures_lite::future::block_on(either(one, other, start));
            (done, begun.elapsed())
        };
        let head = secs(5);
        // The first alone, where it is quick.
        let never = async { panic!("the other way was begun") };
        assert_eq!(
            futures_lite::future::block_on(either(after(0, Ok(1)), never, head)),
            Ok(1)
        );
        // At once, where the first fails.
        let (done, took) = run(after(0, Err(1)), after(0, Ok(2)), head);
        assert_eq!(done, Ok(2));
        assert!(took < head);
        // Beside it, where it is slow: whichever does it first.
        let short = StdDuration::from_millis(10);
        assert_eq!(run(after(10_000, Ok(1)), after(0, Ok(2)), short).0, Ok(2));
        assert_eq!(run(after(100, Ok(1)), after(10_000, Ok(2)), short).0, Ok(1));
        assert_eq!(run(after(100, Ok(1)), after(0, Err(2)), short).0, Ok(1));
        assert_eq!(
            run(after(50, Err(1)), after(0, Err(2)), short).0,
            Err((1, 2))
        );
    }

    #[test]
    fn the_error_told_is_the_one_that_says_the_most() {
        let code = |one: ErrorCode, other: ErrorCode| telling((one.into(), other.into())).code();
        let (nowhere, unanswered) = (ErrorCode::NotFound, ErrorCode::TxTimeout);
        let refused = ErrorCode::NoSharedTrustRoots;
        assert_eq!(code(nowhere, unanswered), unanswered);
        assert_eq!(code(unanswered, nowhere), unanswered);
        assert_eq!(code(unanswered, refused), refused);
        assert_eq!(code(refused, nowhere), refused);
        assert_eq!(code(nowhere, nowhere), nowhere);
    }
}
