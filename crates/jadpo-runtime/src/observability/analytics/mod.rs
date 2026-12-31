//! Analytics of the app itself (area 16, "Analytics"; chunks AN1 to AN5):
//! what each route, page, step and press was answered, for an app with
//! `analytics: true`.
//!
//! A request is answered first. [`note`] then keeps what it was, in memory,
//! as names the app declares ([`Event`]), and [`write_soon`] writes what a
//! second's requests left as one batch, once the answer has gone, through
//! [`Store`], the one way to where analytics are kept. When that is slow or
//! down, requests carry on, at most [`MOST_WAITING`] events wait, and what
//! was dropped is counted.
//!
//! What is never kept: a name, a contact detail, anything typed, a record's
//! id, an address on the network or a whole URL. A visit is a code made from
//! the address, the browser and a random key of the day's ([`code`]); the
//! address is in memory until the batch is written and nowhere else, and the
//! key is deleted once its day is over.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use jadpo_std::http::{Codec, RouteTable};

use crate::http::{Request, Response};
use crate::race::{First, race};
use crate::{Ctx, Executor, Host};

pub mod changes;
#[cfg(any(test, feature = "testing"))]
#[allow(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "what tests hold a store to, which stop at the first thing wrong"
)]
pub mod conformance;
pub mod experiments;
#[cfg(any(test, feature = "testing"))]
pub mod memory;
pub mod store;

pub use store::{
    Answer, Batch, Change, Day, InDatabase, Period, Question, Split, Store, Total, Unkept,
};

/// Turns analytics off for one deployment, with `false`.
pub const VARIABLE: &str = "JADPO_ANALYTICS";
/// How many days after its own an event is kept.
pub const DAYS_VARIABLE: &str = "JADPO_ANALYTICS_EVENT_DAYS";
/// The most [`DAYS_VARIABLE`] may say.
pub const MOST_EVENT_DAYS: i32 = 30;

/// The most events that wait to be written; more are dropped and counted.
pub const MOST_WAITING: usize = 2_000;
/// The most written at once.
const MOST_A_BATCH: usize = 500;
/// How long requests are gathered for before they are written, in
/// milliseconds.
const WAIT_MS: u64 = 1_000;
/// How long one batch may take to write.
const WRITE_WITHIN_MS: u64 = 10_000;
/// How long a write under way is waited for before another may begin: longer
/// than any may take, since an invocation cut short never says it ended.
const ABANDONED_MS: i64 = 60_000;
/// How long what a day is counted with is used before it is read again.
const DAY_READ_EVERY_MS: i64 = 60_000;
/// The longest a name the app declares is kept at.
const MOST_NAME: usize = 200;
/// The most routes of one request that are noted.
const MOST_CALLS: usize = 32;
/// The largest body read for which of its fields were filled in.
const MOST_BODY: usize = 64 * 1024;

pub(crate) const HOUR_MS: i64 = 3_600_000;
pub(crate) const DAY_MS: i64 = 24 * HOUR_MS;

/// How many places visits are told apart by, to keep a share of them.
pub const PLACES: i32 = 1024;

pub const ROUTE: &str = "route";
pub const PAGE: &str = "page";
pub const STEP: &str = "step";
pub const PRESS: &str = "press";
/// A version of an [`experiments`] flag a visit was given.
pub const EXPERIMENT: &str = "experiment";
/// The goal of one, reached.
pub const GOAL: &str = "goal";
/// The step someone reaches by finishing a form.
pub const FINISHED: &str = "finished";
/// The step where someone checks their answers.
pub const CHECK: &str = "check";

/// Whether the deployment `host` serves keeps analytics, when its app does.
pub fn wanted(host: &dyn Host) -> bool {
    crate::parts::ANALYTICS
        && host
            .variable(VARIABLE)
            .is_none_or(|said| !said.trim().eq_ignore_ascii_case("false"))
}

/// How many days after its own `host`'s deployment keeps an event.
pub fn event_days(host: &dyn Host) -> i32 {
    host.variable(DAYS_VARIABLE)
        .and_then(|said| said.trim().parse::<i32>().ok())
        .map_or(1, |days| days.clamp(1, MOST_EVENT_DAYS))
}

/// The day `at` is in, UTC, as days since 1970.
pub fn day_of(at: i64) -> i32 {
    i32::try_from(at.div_euclid(DAY_MS)).unwrap_or(i32::MAX)
}

/// One thing that was answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub id: [u8; 16],
    /// When it was answered, in milliseconds since 1970.
    pub at: i64,
    /// [`ROUTE`], [`PAGE`], [`STEP`], [`PRESS`], [`EXPERIMENT`] or [`GOAL`].
    pub kind: &'static str,
    /// The route, `POST /orders`, or the page's, form's or flag's name.
    pub name: String,
    /// The stage or step reached, the button pressed or the version given;
    /// empty for none.
    pub step: String,
    pub status: u16,
    pub code: String,
    pub ms: u32,
    pub client: &'static str,
    pub signed_in: bool,
    /// Each flag read, with the value it gave: `new_basket=true`.
    pub flags: String,
    /// The fields that were filled in, by name.
    pub filled: String,
    /// Whose visit it is, until it is written; `None` for one that isn't
    /// followed.
    pub visitor: Option<Rc<Browser>>,
}

/// What a visit's code is made from. It is held only until the events it
/// came with are written, and is never written itself.
#[derive(PartialEq, Eq)]
pub struct Browser {
    address: String,
    browser: String,
}

impl Browser {
    pub fn new(address: impl Into<String>, browser: impl Into<String>) -> Browser {
        Browser {
            address: address.into(),
            browser: browser.into(),
        }
    }
}

impl std::fmt::Debug for Browser {
    /// Never who.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Browser")
    }
}

/// The code of `visitor`'s visit on the day whose key is `key`: 16
/// hexadecimal digits that give neither back, and differ with the next day's
/// key.
pub fn code(key: &str, visitor: &Browser) -> String {
    let mut hasher = blake3::Hasher::new_derive_key("jadpo analytics visit 1");
    for part in [key, &visitor.address, &visitor.browser] {
        hasher.update(&(part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    let hash = hasher.finalize();
    hash.to_hex().chars().take(16).collect()
}

/// Where among [`PLACES`] the visit `visit` falls, or an event of none,
/// whose id is `id`: whole visits are kept or not.
pub fn place(visit: &str, id: &[u8; 16]) -> i32 {
    let hash = match visit {
        "" => blake3::hash(id),
        visit => blake3::hash(visit.as_bytes()),
    };
    let mut first = [0u8; 4];
    first.copy_from_slice(&hash.as_bytes()[..4]);
    i32::try_from(u32::from_le_bytes(first) % PLACES.unsigned_abs()).unwrap_or(0)
}

/// What a program holds of its analytics between requests.
#[derive(Debug, Default)]
pub struct Held {
    waiting: RefCell<VecDeque<Event>>,
    dropped: Cell<u64>,
    /// When the write under way began.
    writing: Cell<Option<i64>>,
    /// What today is counted with, and when it was read.
    day: RefCell<Option<(i32, Day, i64)>>,
    /// The last day whose key was read, and its key, which is never another.
    key: RefCell<Option<(i32, String)>>,
}

impl Held {
    /// Keeps `event` to be written, unless too many wait.
    pub fn keep(&self, event: Event) {
        let mut waiting = self.waiting.borrow_mut();
        if waiting.len() >= MOST_WAITING {
            self.dropped.set(self.dropped.get().saturating_add(1));
            return;
        }
        waiting.push_back(event);
    }

    /// How many wait, and how many were dropped since that was last written.
    pub fn waiting(&self) -> (usize, u64) {
        (self.waiting.borrow().len(), self.dropped.get())
    }

    /// Whether whoever asks is to write what waits: something does, and
    /// nobody else is writing it.
    fn begins(&self, now: i64) -> bool {
        if self.waiting.borrow().is_empty() {
            return false;
        }
        let under_way = self
            .writing
            .get()
            .is_some_and(|since| (0..ABANDONED_MS).contains(&now.saturating_sub(since)));
        if !under_way {
            self.writing.set(Some(now));
        }
        !under_way
    }

    /// The oldest events of one day that wait.
    fn take(&self) -> Vec<Event> {
        let mut waiting = self.waiting.borrow_mut();
        let Some(day) = waiting.front().map(|event| day_of(event.at)) else {
            return Vec::new();
        };
        let many = waiting
            .iter()
            .take(MOST_A_BATCH)
            .take_while(|event| day_of(event.at) == day)
            .count();
        waiting.drain(..many).collect()
    }

    fn put_back(&self, events: Vec<Event>) {
        let mut waiting = self.waiting.borrow_mut();
        for event in events.into_iter().rev() {
            if waiting.len() >= MOST_WAITING {
                self.dropped.set(self.dropped.get().saturating_add(1));
            } else {
                waiting.push_front(event);
            }
        }
    }

    /// Writes everything that waits to `store`, at `now`.
    pub async fn write(&self, store: &dyn Store, host: &dyn Host, now: i64) {
        loop {
            let events = self.take();
            let Some(first) = events.first() else { return };
            let day = day_of(first.at);
            let dropped = self.dropped.take();
            match self.wrote(store, host, now, day, &events, dropped).await {
                Ok(()) => {}
                // Nothing was kept, so they wait for the next batch.
                Err(Unkept::Not) => {
                    self.dropped.set(self.dropped.get().saturating_add(dropped));
                    self.put_back(events);
                    return;
                }
                // They may have been counted, and are never counted twice.
                Err(Unkept::Unknown) => {
                    let lost = dropped.saturating_add(events.len() as u64);
                    self.dropped.set(self.dropped.get().saturating_add(lost));
                    return;
                }
            }
        }
    }

    async fn wrote(
        &self,
        store: &dyn Store,
        host: &dyn Host,
        now: i64,
        day: i32,
        events: &[Event],
        dropped: u64,
    ) -> Result<(), Unkept> {
        let counted = self.day(store, host, now, day).await?;
        let batch = Batch::of(day, &counted, events, &host.release(), dropped);
        let kept = store.add(&batch).await?;
        // Past what a day may hold, fewer whole visits are kept from here.
        if kept > store::most_a_day(event_days(host))
            && let Some(share) = store::halved(counted.share)
        {
            self.day.replace(None);
            let _ = store.thin(day, counted.share, share).await;
        }
        Ok(())
    }

    /// What `day` is counted with, made when it is the first of it.
    async fn day(
        &self,
        store: &dyn Store,
        host: &dyn Host,
        now: i64,
        day: i32,
    ) -> Result<Day, Unkept> {
        if let Some((held, counted, read)) = &*self.day.borrow()
            && *held == day
            && (0..DAY_READ_EVERY_MS).contains(&now.saturating_sub(*read))
        {
            return Ok(counted.clone());
        }
        // Only its own day makes a key: one made late would be kept late.
        let key = match day == day_of(now) {
            true => fresh_key(host),
            false => None,
        };
        let counted = store.open(day, key).await.map_err(|_| Unkept::Not)?;
        if let Some(key) = counted.key.clone().filter(|_| day == day_of(now)) {
            self.key.replace(Some((day, key)));
        }
        self.day.replace(Some((day, counted.clone(), now)));
        Ok(counted)
    }

    /// The code of `visitor`'s visit on `day`, once that day's key is known.
    fn visit(&self, day: i32, visitor: &Browser) -> Option<String> {
        let held = self.key.borrow();
        let (_, key) = held.as_ref().filter(|(held, _)| *held == day)?;
        Some(code(key, visitor))
    }
}

/// Learns what today's visits are told apart by, unless it is known: what an
/// experiment gives its versions by. While it can't be read, everyone gets
/// everyone's value.
pub(crate) async fn know_visits(executor: &dyn Executor, host: &dyn Host, now: i64) {
    let Some(started) = executor.started() else {
        return;
    };
    let (held, day) = (started.analytics(), day_of(now));
    let known = held.key.borrow().as_ref().is_some_and(|(of, _)| *of == day);
    if known || !wanted(host) {
        return;
    }
    let app = executor.app();
    let store = app.table.analytics.as_deref();
    if let Some(database) = store.and_then(|name| host.database(name)) {
        let _ = held.day(&store::InDatabase(database), host, now, day).await;
    }
}

/// A day's key: 32 random bytes; `None` on a host that gives none, whose
/// visits then have no code.
fn fresh_key(host: &dyn Host) -> Option<String> {
    let mut bytes = [0u8; 32];
    host.random(&mut bytes)
        .then(|| jadpo_value::encoding::to_base64(&bytes))
}

/// Writes what waits once the answer has gone, a second's requests at a
/// time: one write at once, whoever's answer began it.
pub fn write_soon(program: &Rc<dyn Executor>, host: &Rc<dyn Host>) {
    if !crate::parts::ANALYTICS {
        return;
    }
    let Some(started) = program.started() else {
        return;
    };
    let Some(now) = host.now_ms() else { return };
    if !started.analytics().begins(now) {
        return;
    }
    let (program, runs) = (Rc::clone(program), Rc::clone(host));
    host.defer(Box::pin(async move {
        // Written at once when the server is stopping.
        race(runs.sleep(WAIT_MS), runs.stopping()).await;
        write_now(program.as_ref(), runs.as_ref()).await;
    }));
}

/// Writes what waits now: what [`write_soon`] does in its time.
pub async fn write_now(program: &dyn Executor, host: &dyn Host) {
    let Some(started) = program.started() else {
        return;
    };
    let held = started.analytics();
    let app = program.app();
    let store = app.table.analytics.as_deref();
    if let (Some(database), Some(now)) = (store.and_then(|name| host.database(name)), host.now_ms())
    {
        let store = store::InDatabase(database);
        let writing = held.write(&store, host, now);
        if let First::Right(()) = race(Box::pin(writing), host.sleep(WRITE_WITHIN_MS)).await {
            // What it held went with it.
            held.day.replace(None);
        }
    }
    held.writing.set(None);
}

/// What each hour's housekeeping does with the analytics in `database`
/// (chunks AN3 and AN5).
pub(crate) async fn hourly(
    host: &dyn Host,
    database: &dyn crate::Database,
    flags: Option<&crate::flags::Held>,
    now: i64,
) -> Result<store::Cleared, crate::StoreError> {
    let store = store::InDatabase(database);
    let cleared = changes::hourly(&store, host, now).await?;
    if let Some(flags) = flags {
        experiments::look(&store, flags, host, now).await?;
    }
    Ok(cleared)
}

/// The kind of client `request` came from: a kind, never which.
pub fn client(request: &Request) -> &'static str {
    let agent = request.header("user-agent").unwrap_or_default();
    let agent = agent.to_ascii_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| agent.contains(word));
    if says(&["bot", "crawl", "spider", "slurp", "preview", "lighthouse"]) {
        return "crawler";
    }
    if !agent.starts_with("mozilla/") && !agent.starts_with("opera/") {
        return "program";
    }
    if says(&["ipad", "tablet"]) || (says(&["android"]) && !says(&["mobile"])) {
        return "tablet";
    }
    match request.header("sec-ch-ua-mobile") == Some("?1") || says(&["mobi", "iphone"]) {
        true => "phone",
        false => "computer",
    }
}

/// Whose visit `request` is part of: `None` for a program or a crawler, and
/// for a browser that asks not to be followed.
fn visitor(ctx: &Ctx<'_>, request: &Request, client: &str) -> Option<Rc<Browser>> {
    let asks_not = |name| request.header(name).map(str::trim) == Some("1");
    if matches!(client, "crawler" | "program") || asks_not("sec-gpc") || asks_not("dnt") {
        return None;
    }
    let browser = request.header("user-agent").unwrap_or_default();
    Some(Rc::new(Browser::new(ctx.client()?, browser)))
}

/// The names of `route`'s fields that `request` fills in, never what with.
fn filled(ctx: &Ctx<'_>, table: &RouteTable, route: u32, request: &Request) -> String {
    let read = || {
        let input = table.routes.get(route as usize)?.input.as_ref()?;
        let codecs = ctx.executor()?.app().codecs;
        let Codec::Object { shape, .. } = codecs.codecs.get(input.codec.0 as usize)? else {
            return None;
        };
        Some((input.query, codecs.shapes.get(shape.0 as usize)?))
    };
    let Some((query, shape)) = read() else {
        return String::new();
    };
    let sent: Vec<String> = if query {
        let query = request.query.as_deref().unwrap_or_default();
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .filter(|(_, value)| !value.is_empty())
            .map(|(name, _)| name.to_string())
            .collect()
    } else if request.body.len() <= MOST_BODY {
        given(&request.body)
    } else {
        Vec::new()
    };
    if sent.is_empty() {
        return String::new();
    }
    // Only a name the app declares is ever kept.
    let mut named: Vec<&str> = (0..)
        .map_while(|slot| shape.field(slot))
        .map(|(name, _)| name)
        .filter(|field| sent.iter().any(|name| name == field))
        .collect();
    named.sort_unstable();
    cut(&named.join(","))
}

/// The members of the JSON object `body` is that hold something.
fn given(body: &[u8]) -> Vec<String> {
    /// Whether a value is something, without keeping it.
    struct Holds(bool);
    impl<'de> serde::Deserialize<'de> for Holds {
        fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Holds, D::Error> {
            let held = <Option<serde::de::IgnoredAny>>::deserialize(from)?;
            Ok(Holds(held.is_some()))
        }
    }
    serde_json::from_slice::<std::collections::BTreeMap<String, Holds>>(body)
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, held)| held.0)
        .map(|(name, _)| name)
        .collect()
}

/// `name`, no longer than one is kept at.
fn cut(name: &str) -> String {
    name.chars().take(MOST_NAME).collect()
}

/// What one request did, while it is answered.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    calls: Vec<Answered>,
    /// The step of a form it was shown, or [`FINISHED`].
    step: Option<String>,
    /// Whose visit it is part of, and on which day.
    visitor: Option<Rc<Browser>>,
    day: i32,
    /// Each experiment that gave it a version: the flag and the version, each
    /// by its number.
    given: Vec<(u32, u32)>,
}

impl Seen {
    pub(crate) fn on(day: i32) -> Seen {
        Seen {
            day,
            ..Seen::default()
        }
    }
}

/// Notes whose visit `request` is part of, once its client is known.
pub(crate) fn follow(ctx: &mut Ctx<'_>, request: &Request) {
    if ctx.seen_mut().is_none() {
        return;
    }
    let visitor = visitor(ctx, request, client(request));
    if let Some(seen) = ctx.seen_mut() {
        seen.visitor = visitor;
    }
}

/// The code of the visit being answered, when it is one that is followed.
pub(crate) fn visit(ctx: &mut Ctx<'_>) -> Option<String> {
    let seen = ctx.seen_mut()?;
    let (day, visitor) = (seen.day, seen.visitor.clone()?);
    ctx.started().analytics().visit(day, &visitor)
}

/// Flag number `flag`, an experiment, gave this request its version `given`.
pub(crate) fn gave(ctx: &mut Ctx<'_>, flag: u32, version: u32) {
    if let Some(seen) = ctx.seen_mut() {
        seen.given.push((flag, version));
    }
}

/// One of the app's routes, answered: on its own, or for a page.
#[derive(Debug)]
struct Answered {
    route: u32,
    status: u16,
    code: Option<String>,
    ms: u32,
    filled: String,
}

/// What someone reached or did on a page.
pub(crate) struct Reached {
    pub kind: &'static str,
    pub name: String,
    pub step: String,
}

/// How long since `began` on `host`'s clock that only goes forward.
pub(crate) fn since(host: &dyn Host, began: Option<u64>) -> u32 {
    let passed = began
        .zip(host.monotonic_ms())
        .map_or(0, |(began, now)| now.saturating_sub(began));
    u32::try_from(passed).unwrap_or(u32::MAX)
}

/// A route about to be called, and when.
#[derive(Clone, Copy)]
pub(crate) struct Calling {
    route: u32,
    began: Option<u64>,
}

pub(crate) fn calling(ctx: &mut Ctx<'_>, route: Option<u32>) -> Option<Calling> {
    if !crate::parts::ANALYTICS {
        return None;
    }
    ctx.seen_mut()?;
    Some(Calling {
        route: route?,
        began: ctx.host().monotonic_ms(),
    })
}

/// The route `calling` says was answered with `response`.
pub(crate) fn called(
    ctx: &mut Ctx<'_>,
    table: &RouteTable,
    request: &Request,
    calling: Option<Calling>,
    response: &Response,
) {
    let Some(Calling { route, began }) = calling.filter(|_| crate::parts::ANALYTICS) else {
        return;
    };
    let answered = Answered {
        route,
        status: response.status,
        code: response.code.clone(),
        ms: since(ctx.host(), began),
        filled: filled(ctx, table, route, request),
    };
    if let Some(seen) = ctx.seen_mut()
        && seen.calls.len() < MOST_CALLS
    {
        seen.calls.push(answered);
    }
}

/// The form being drawn shows `step`.
pub(crate) fn reached(ctx: &mut Ctx<'_>, step: &str) {
    if let Some(seen) = ctx.seen_mut() {
        seen.step = Some(step.to_string());
    }
}

/// Keeps what `request` was answered, once it has been: each route it
/// called, and the page or step its reader reached.
#[inline(never)]
pub(crate) fn note(
    ctx: &mut Ctx<'_>,
    table: &RouteTable,
    request: &Request,
    response: &Response,
    now: i64,
    ms: u32,
) {
    if !crate::parts::ANALYTICS {
        return;
    }
    let Some(seen) = ctx.take_seen() else { return };
    // A page's own look at whether it is right is nobody's visit.
    if request.header(crate::http::browser::CHECKS).is_some() {
        return;
    }
    let reached = crate::http::reports::reached(ctx, table, request, seen.step.as_deref());
    if seen.calls.is_empty() && reached.is_none() && seen.given.is_empty() {
        return;
    }
    let client = client(request);
    let visitor = seen.visitor;
    let flags = cut(&ctx.flags_read());
    let signed_in = ctx.caller().is_some();
    let started = ctx.started();
    let host = ctx.host();
    let keep = |event: Event| {
        let mut id = [0u8; 16];
        if host.random(&mut id) {
            started.analytics().keep(Event { id, ..event });
        }
    };
    let event = |kind, name: &str, step: &str| Event {
        id: [0; 16],
        at: now,
        kind,
        name: cut(name),
        step: cut(step),
        status: response.status,
        code: cut(response.code.as_deref().unwrap_or_default()),
        ms,
        client,
        signed_in,
        flags: flags.clone(),
        filled: String::new(),
        visitor: visitor.clone(),
    };
    let trying = match visitor {
        Some(_) => started.flags().trying(),
        None => Vec::new(),
    };
    for (flag, version) in seen.given {
        if let Some(flag) = started.flags().flag(flag)
            && let Some(version) = flag.values.get(version as usize)
        {
            // A version is seen whatever was answered with it.
            keep(Event {
                status: 200,
                code: String::new(),
                ..event(EXPERIMENT, &flag.name, version)
            });
        }
    }
    for call in seen.calls {
        let Some(route) = table.routes.get(call.route as usize) else {
            continue;
        };
        if call.status < 400
            && let jadpo_std::http::Run::Action(action) = route.run
        {
            for (_, flag) in &trying {
                let goal = flag.experiment.as_ref().and_then(|held| held.goal);
                if goal == Some(action) {
                    let status = call.status;
                    keep(Event {
                        status,
                        code: String::new(),
                        ..event(GOAL, &flag.name, "")
                    });
                }
            }
        }
        keep(Event {
            status: call.status,
            code: cut(call.code.as_deref().unwrap_or_default()),
            ms: call.ms,
            filled: call.filled,
            ..event(ROUTE, &route.label(), "")
        });
    }
    if let Some(Reached { kind, name, step }) = reached {
        keep(event(kind, &name, &step));
    }
}

#[cfg(test)]
mod tests;
