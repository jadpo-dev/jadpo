//! The runtime's HTTP component (area 7; docs/compiler-runtime.md §2.6):
//! a request in, a response out, the same for every host and executor. It
//! routes by the route table, decodes the placeholders and the one input
//! with the route's codecs, runs the action (through the executor, inside
//! the runtime's action boundary) or the query (through the store's entry
//! point), and answers with the output, or with the failure envelope and
//! the status its kind sets (area 4), always with a `request_id` in the
//! body and `x-request-id`. Compiled code reads and writes a route with
//! its typed entry ([`Entry`], chunk 8.1p) where the interpreter walks its
//! codecs; everything around them is the same code ([`read_request`]).
//!
//! The runtime answers `HEAD` (as `GET`, without the body) and `OPTIONS`
//! (with `Allow`) itself, and every route has the default rate limits,
//! which the host counts ([`crate::Host::rate_limit`]). A deployable, and
//! `jadpo dev`, hand each request to [`serve_request`], which makes its
//! context and request id and answers it; a route test's goes through
//! [`route_test`]. Its request guarantees (chunk 4.2):
//!
//! - a body over 1 MB is refused with 413 `request_too_large`, but for an
//!   upload's ([`uploads`]);
//! - every route has a deadline: when it passes, whatever is running is
//!   dropped, its transaction with it, so nothing commits, and the answer
//!   is 504 `deadline_exceeded`. Work that never waits checks it as it runs
//!   ([`crate::Ctx::out_of_time`]), and a body that finishes past it is
//!   answered the same way (chunk 4.9). An action's commit happens after
//!   its body, outside the deadline ([`crate::Ctx::hold`]), so a request
//!   that committed is never answered 504; a concurrent change found as it
//!   commits runs the action again;
//! - a header the runtime can't read as printable ASCII is 400, a body is
//!   read only as JSON, and a query string or body a route doesn't read is
//!   422 `invalid_input` (chunk 4.9);
//! - `GET /health/live` and `GET /health/ready` ([`health`]);
//! - `GET /privacy/erasure-log`, for a backup service's own key, once
//!   `erasure_log: { reader: }` names it ([`erasure_log`]);
//! - `Idempotency-Key` on every route but a `GET` ([`idempotency`]).
//!
//! Sign-in (chunk 4.3, [`identity`]): a route that needs a signed-in
//! caller authenticates the request before its input is read, and what it
//! runs gets the caller; a signed-in caller's requests count against its
//! own rate limit and keep their idempotency keys apart. Policy (chunk
//! 4.4) is compiled into the statements what a route runs sends, and an
//! action's gate is checked by the action boundary. Whoever signed in, or
//! no one, a request is never the system (chunk 6.1a): the caller only the
//! runner gives a schedule's run or a subscriber's delivery, which
//! `Access.system` grants.

#[cfg(feature = "testing")]
pub mod account_chooser;
pub mod address;
#[cfg(test)]
mod blank_body;
mod board;
pub(crate) mod browser;
mod cards;
mod chart;
mod client_metadata;
mod component;
pub(crate) mod confirmation;
pub mod cors;
mod counts;
mod data;
mod done;
pub mod downloads;
mod erasure_log;
pub mod external_token;
mod fields;
mod forms;
mod frame;
mod front;
pub mod grants;
#[cfg(test)]
mod guarantees;
mod health;
mod html;
pub mod idempotency;
pub mod identity;
mod inside;
#[cfg(test)]
mod int_forms;
mod kept;
mod language;
mod leaving;
mod listing;
#[cfg(feature = "testing")]
pub mod local_issuer;
mod look;
pub mod magic_links;
mod map;
mod mcp;
mod moves;
pub mod oauth_provider;
mod opens;
mod pages;
mod parts;
pub(crate) mod passkeys;
mod photo;
mod price;
pub mod privacy;
pub mod privacy_steps;
pub(crate) mod provider_sign_in;
pub(crate) mod reports;
mod script;
pub mod sent_files;
pub(crate) mod sign_in_events;
pub(crate) mod sign_in_links;
mod sign_in_page;
pub mod signed;
#[cfg(not(target_arch = "wasm32"))]
mod squeezed;
mod table;
pub mod test_passkeys;
#[cfg(feature = "testing")]
pub mod test_providers;
mod timeline;
mod trie;
pub(crate) mod unsubscribe;
pub mod uploads;

use std::cell::Cell;
use std::collections::BTreeMap;

pub use jadpo_std::http::BODY_LIMIT;
use jadpo_std::http::{
    ADDRESS_LIMIT, ArgRoot, CALLER_LIMIT, Codec, CodecId, PICTURE_LIMIT, RateLimit, RouteLimit,
    RoutePlan, RouteRateLimit, RouteTable, Run, Segment,
};
use jadpo_std::types::FailurePlan;
use jadpo_std::{HttpMethod, Idempotency, RateLimitKey};
use jadpo_value::Value;
use jadpo_value::json::reading::{At, InputReader, Reading, TextReader, Writer};
use jadpo_value::json::{Codecs, Doc, Members, Path, Problem, write_string};

use crate::Database as _;
use crate::race::{First, race};
use crate::ratelimit::Allowed;
use crate::socket::{Socket, Socketed};
use crate::{Clock, Ctx, Env, Executor, Failure, Fault, Frame, Host, Outcome, StoreOp, Stored};
pub use fields::FIELDS;
use idempotency::{Claim, Guard};
pub use look::FONT;
pub use map::{MAP, MapLibrary};
pub use script::SCRIPT;
pub use trie::{Found, Methods, Routes};

/// A request, as a host hands it over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    /// The path as sent, percent-encoded, without the query string.
    pub path: String,
    /// The query string, without its `?`.
    pub query: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The address of the connection the request came on, which the host
    /// gives; the address it counts as is chosen from it and the headers
    /// by [`address::ClientAddress`] (area 10, "Client addresses").
    pub address: Option<String>,
    /// The host stopped reading the body once it passed [`BODY_LIMIT`]:
    /// `body` holds what it read, and the request is refused with 413.
    pub too_large: bool,
    /// The body, unread, handed over a piece at a time, for an upload
    /// (area 16, "Uploading"), which `body` never holds.
    pub stream: Option<BodyStream>,
    /// Whether the host can hold a socket this request opens, or that it
    /// is a socket's message (area 7, "WebSockets"; chunk WS1): a host's
    /// or the runtime's to say, never the wire's.
    pub socket: crate::socket::Socket,
}

/// What a host streams an upload's body from.
pub trait BodySource {
    /// The next piece of the body; `None` at its end, `Some(Err(()))`
    /// when the client went away or stopped sending.
    fn next(&self) -> crate::LocalFuture<'_, Option<Result<Vec<u8>, ()>>>;
}

/// A request's body, unread, read a piece at a time as an upload takes it.
#[derive(Clone)]
pub struct BodyStream(std::rc::Rc<dyn BodySource>);

impl BodyStream {
    pub fn new(source: std::rc::Rc<dyn BodySource>) -> BodyStream {
        BodyStream(source)
    }

    /// The next piece of the body.
    pub fn next(&self) -> crate::LocalFuture<'_, Option<Result<Vec<u8>, ()>>> {
        self.0.next()
    }
}

impl std::fmt::Debug for BodyStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BodyStream")
    }
}

impl PartialEq for BodyStream {
    fn eq(&self, other: &BodyStream) -> bool {
        std::rc::Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for BodyStream {}

impl Request {
    /// The first header called `name`, compared without case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// A response, as a host sends it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The failure code it answers with, for the host's log line; never
    /// sent beyond the body.
    pub code: Option<String>,
    /// The route it answered by: `POST /todos`, shared with the trie,
    /// which made it once (chunk 8.1k).
    pub route: Option<std::sync::Arc<str>>,
    /// The fault behind a 500, for the host's log and a route test's
    /// report; never sent.
    pub fault: Option<Box<crate::Fault>>,
    /// Set while the component answers when the request has been counted
    /// against a rate limit; never sent.
    pub counted: bool,
    /// The address the request counted as (area 10, "Client addresses"),
    /// for the host's log line; never sent.
    pub client: Option<String>,
    /// The work what it ran left for after it is sent: what its action
    /// emitted once it committed (chunk 6.1a). The host hands it to the
    /// runner ([`crate::runner::after_response`]); never sent.
    pub deferred: Vec<crate::runner::Deferred>,
    /// The calls what it ran made outside the process, as the capability
    /// seam logged them, without their values (chunk 7.0c): what `jadpo
    /// calls` lists by request (chunk 7.2); never sent.
    pub calls: Vec<crate::capability::Logged>,
    /// The steps its action reached, when it keeps a record of several
    /// changing calls: what `jadpo dev` shows under its line (chunk
    /// 7.5f); never sent.
    pub steps: Vec<crate::steps::RunSteps>,
    /// What answering it did, a span for each action, read, write and
    /// outside call (chunk 10.3c): what [`crate::serve::Serving`] hands its
    /// observer; never sent.
    pub spans: crate::spans::Spans,
    /// Why a sign-in was refused, for the host's log line (area 8,
    /// "Events"; chunk 7.3b4); never sent.
    pub refused: Option<crate::ctx::SignInRefused>,
    /// A model's answer to send after the head, event by event, in place
    /// of `body` (area 7, "Streaming a model's answer"; chunk 5.5v6).
    pub stream: Option<crate::stream::EventStream>,
    /// The trace it was answered in, and the caller's span it continued
    /// (chunk O1): what its telemetry is sent as; never sent.
    pub trace: Option<crate::outbox::Trace>,
    /// What its root span keeps from outside (chunk O2): the trusted
    /// caller's span it is a child of, or the trace context its caller
    /// named, which it links to, and its external IDs and a provider's
    /// request ID on a webhook; `None` when it brought none. Never sent.
    pub outside: Option<Box<crate::telemetry::incoming::Outward>>,
    /// What its code recorded through `telemetry.` (chunk O1); never sent.
    pub recorded: crate::telemetry::Recorded,
    /// A socket it opened, or closes (area 7, "WebSockets"; chunk WS1),
    /// for its host; never sent.
    pub socket: Option<Box<crate::socket::Socketed>>,
}

impl Response {
    /// The path it took, when it took a route (area 16, "Path IDs"; chunk
    /// E1): what its root span and its failure's and fault's events carry;
    /// never sent. Kept with what its root span keeps from outside, so a
    /// response, which the stack holds a copy of at every level of
    /// answering, grows by nothing.
    pub fn path(&self) -> Option<&crate::path_ids::PathId> {
        self.outside.as_ref()?.path.as_ref()
    }

    /// The first header called `name`, compared without case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// What the component needs from a prepared program besides its executor:
/// the route table, the codecs with their validators and shapes compiled,
/// and the failure plans a missing record's failure is raised from.
#[derive(Clone, Copy, Debug)]
pub struct App<'a> {
    pub table: &'a RouteTable,
    /// The trie of the table's routes, health's paths and the program's
    /// webhooks, built once as the plan is loaded (chunk 8.1k).
    pub routes: &'a Routes,
    pub codecs: Codecs<'a>,
    pub failures: &'a [FailurePlan],
    /// The codecs a JSON-held column a route's query reads is read with
    /// (chunk 5.5w2b): the plan's JSON table's.
    pub json: crate::JsonCodecs<'a>,
    /// Each route's typed entry, by its number, where compiled code gives
    /// one (chunk 8.1p); the interpreter gives none, and reads and writes
    /// every route by the codec walk.
    pub entries: Option<Entries>,
    /// What an app of its own is answered from, on each platform whose pages
    /// differ from the web's.
    pub apps: &'a [AppRoutes],
}

/// A program's routes with its pages as one platform has them (area 22, "On
/// phones and the web"; chunk PG22).
#[derive(Debug)]
pub struct AppRoutes {
    /// As it is written: `ios`.
    pub(crate) platform: String,
    pub(crate) table: RouteTable,
    pub(crate) routes: Routes,
}

impl<'a> App<'a> {
    /// What answers `request`: the pages of the platform it says it is on,
    /// when they differ there.
    fn answering(&self, request: &Request) -> App<'a> {
        let own = match self.apps {
            [] => None,
            _ if !crate::parts::PAGES => None,
            apps => data::asked(request)
                .ok()
                .flatten()
                .and_then(|platform| apps.iter().find(|held| held.platform == platform.name())),
        };
        own.map_or(*self, |own| App {
            table: &own.table,
            routes: &own.routes,
            ..*self
        })
    }

    /// Route `number`'s typed entry, where the program gives one.
    pub fn entry(&self, number: u32) -> Option<&'static Entry> {
        self.entries.and_then(|entries| entries(number))
    }
}

/// A route's typed entry (chunk 8.1p; docs/compiler-runtime.md §2.5, "A
/// typed per-route entry"): compiled code's readers of its placeholders
/// and its input and its output's writer, each generated from its type's
/// plan, which the component reads and writes the route with in place of
/// the codec walk. Everything around them is the component's own.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// Each placeholder's reader, in the path's order.
    pub params: &'static [TextReader],
    /// The input's reader; `None` when it is read by the codec walk.
    pub input: Option<InputReader>,
    /// The output's writer; `None` when it is written by the codec walk.
    pub output: Option<Writer>,
}

/// A program's routes' entries, by route number.
pub type Entries = fn(u32) -> Option<&'static Entry>;

/// The failures the runtime answers with itself (area 7, "How failures
/// reach the client").
pub(crate) const INVALID_REQUEST: (u16, &str, &str) =
    (400, "invalid_request", "Request could not be read.");
const INVALID_INPUT: (u16, &str, &str) = (422, "invalid_input", "Request input is invalid.");
const HEADER_UNREADABLE: (u16, &str, &str) = (
    400,
    "invalid_request",
    "A header's value isn't printable ASCII.",
);
pub(crate) const BODY_NOT_JSON: (u16, &str, &str) = (
    400,
    "invalid_request",
    "A request body is JSON, sent with `Content-Type: application/json`.",
);
const ROUTE_NOT_FOUND: (u16, &str, &str) =
    (404, "route_not_found", "No route matches this request.");
pub(crate) const METHOD_NOT_ALLOWED: (u16, &str, &str) = (
    405,
    "method_not_allowed",
    "This path doesn't answer this method.",
);
const RATE_LIMITED: (u16, &str, &str) = (429, "rate_limited", "Too many requests.");
/// A request made conditional on an entity tag or a date, neither of which
/// Jadpo sends (area 7, "Conditional headers"; chunk Q16).
const PRECONDITION_FAILED: (u16, &str, &str) = (
    412,
    "precondition_failed",
    "This server sends no entity tags or dates, so the request's condition can't hold.",
);
pub(crate) const REQUEST_TOO_LARGE: (u16, &str, &str) =
    (413, "request_too_large", "The request body is over 1 MB.");
const DEADLINE_EXCEEDED: (u16, &str, &str) = (
    504,
    "deadline_exceeded",
    "The request ran out of time, and nothing it did was kept.",
);
const KEY_REQUIRED: (u16, &str, &str) = (
    400,
    "invalid_request",
    "This request needs an Idempotency-Key header.",
);
/// A socket's message with no `id` where its API requires idempotency
/// (area 7, "The messages").
const ID_REQUIRED: (u16, &str, &str) = (
    400,
    "invalid_request",
    "This message needs an `id`, since its API requires idempotency.",
);
const KEY_INVALID: (u16, &str, &str) = (
    400,
    "invalid_request",
    "An Idempotency-Key is 1 to 255 printable ASCII characters.",
);
const KEY_REUSED: (u16, &str, &str) = (
    422,
    "idempotency_key_reused",
    "This Idempotency-Key was already used with a different request.",
);
const KEY_IN_FLIGHT: (u16, &str, &str) = (
    409,
    "conflict",
    "A request with this Idempotency-Key is still running.",
);
pub(crate) const UNAVAILABLE: (u16, &str, &str) = (
    503,
    "unavailable",
    "A dependency is temporarily unavailable.",
);
pub(crate) const INTERNAL_FAULT: (u16, &str, &str) = (
    500,
    "internal_fault",
    "The server failed to answer the request.",
);

/// The message a failure without one of its own gets, by kind (area 4).
fn kind_message(kind: Option<&str>) -> &'static str {
    match kind {
        Some("invalid_value") | Some("rejected") => "The request was refused.",
        Some("not_found") | Some("not_visible") => "Not found.",
        Some("not_permitted") => "Not permitted.",
        Some("unauthenticated") => "Sign in first.",
        Some("conflict") => "The request conflicts with the current state.",
        Some("rate_limited") => "Too many requests.",
        Some("unavailable") => "A dependency is temporarily unavailable.",
        Some("timed_out") => "A dependency or deadline ran out of time.",
        _ => "The server failed to answer the request.",
    }
}

/// A new request id: `req_` and 16 hexadecimal digits, from the host's
/// randomness, or from the invocation's seed in a test, so a test's ids
/// reproduce.
pub fn request_id(ctx: &Ctx<'_>, sequence: u64) -> String {
    new_request_id(ctx.host(), ctx.env().seed, sequence)
}

/// [`request_id`], from `host`'s randomness or `seed`.
fn new_request_id(host: &dyn Host, seed: Option<u64>, sequence: u64) -> String {
    let mut bytes = [0u8; 8];
    let n = if host.random(&mut bytes) {
        u64::from_be_bytes(bytes)
    } else {
        let mut z = seed
            .unwrap_or(0)
            .wrapping_add(sequence.wrapping_mul(0x9E37_79B9_7F4A_7C15))
            .wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    format!("req_{n:016x}")
}

/// What a host answers itself, before the HTTP component runs, while it
/// can't serve: 503 `unavailable` with a new request id, from `host`'s
/// randomness. A Workers isolate whose start failed, or that couldn't
/// check its stores' migrations yet, answers it (chunk 8.2d).
pub fn unavailable(host: &dyn Host) -> Response {
    unserved(host, UNAVAILABLE)
}

/// What a host that can hold no more sockets answers an upgrade the
/// runtime let through (area 7, "Where it runs"; chunk WS3): 503
/// `unavailable` with `Retry-After`, as an upgrade to a full server is, for
/// a Durable Object holding as many as Cloudflare lets it.
pub fn sockets_full(host: &dyn Host) -> Response {
    let mut response = unserved(host, SOCKETS_FULL);
    response
        .headers
        .push(("retry-after".to_string(), SOCKETS_RETRY_S.to_string()));
    response
}

/// What a host answers itself for a request whose body it couldn't read:
/// 400 `invalid_request` with a new request id (chunk 8.2d).
pub fn unreadable(host: &dyn Host) -> Response {
    unserved(host, INVALID_REQUEST)
}

fn unserved(host: &dyn Host, failure: (u16, &str, &str)) -> Response {
    let id = new_request_id(host, None, 0);
    let mut response = runtime_failure(failure, &id, None);
    response.headers.push(("x-request-id".to_string(), id));
    response
}

/// What the HTTP component keeps between the requests one worker answers
/// (natively a worker thread, on Workers an isolate): how many it has
/// answered, which numbers request ids on a host with no randomness, and
/// its last readiness check, reused for a second.
#[derive(Debug, Default)]
pub struct Worker {
    answered: Cell<u64>,
    ready: health::Readiness,
    /// Whether the deployment records its failing requests (area 17,
    /// "Replaying a production request"; chunk E1b), read from its
    /// environment once: `None` until then.
    records: Cell<Option<bool>>,
    /// Whether the deployment keeps its app's analytics (area 16; chunk
    /// AN1), read as `records` is.
    analytics: Cell<Option<bool>>,
}

impl Worker {
    /// The worker's start asked each of `stores` something from `at` on, on
    /// the host's monotonic clock, and each answered: a readiness check
    /// within a second of it doesn't ask them again.
    pub fn stores_answered(&self, at: Option<u64>, stores: Vec<&'static str>) {
        if let Some(at) = at {
            self.ready.started(at, stores);
        }
    }

    /// Whether the deployment `host` serves keeps `app`'s analytics.
    fn analytics(&self, app: &App<'_>, host: &dyn Host) -> bool {
        app.table.analytics.is_some()
            && self.analytics.get().unwrap_or_else(|| {
                let wanted = crate::analytics::wanted(host);
                self.analytics.set(Some(wanted));
                wanted
            })
    }

    /// Whether the deployment `host` serves records its failing requests,
    /// read from its environment the first time it is asked.
    fn records(&self, host: &dyn Host) -> bool {
        match self.records.get() {
            Some(records) => records,
            None => {
                let records = crate::recording::wanted(host);
                self.records.set(Some(records));
                records
            }
        }
    }
}

/// Answers `request` as a deployable does: in a context of its own on
/// `host`, under the host's clock and no seed, with a new request id,
/// running what a route runs with `executor`. `jadpo dev` and every
/// deployable call this, so everything around a request but reading and
/// writing its bytes is the runtime's. The response carries its request id
/// in `x-request-id`, and the fault behind a 500 for the host's log.
///
/// A host without a clock is refused: every request, health's included, is
/// a 500 whose fault says so, and nothing runs, rather than answering as
/// though it were 1970 (chunk 5.8a). A deployable checks [`Host::now_ms`]
/// before it listens, so this is the last line, not the first.
///
/// Its future is boxed as it is made ([`crate::boxed`]), so whoever awaits
/// it, a host's connection or a test, keeps none of it in its own frame.
pub fn serve_request<'a>(
    app: &'a App<'_>,
    executor: &'a dyn Executor,
    host: &'a dyn Host,
    worker: &'a Worker,
    request: &'a Request,
) -> crate::LocalFuture<'a, Response> {
    Box::pin(served(app, executor, host, worker, request, None))
}

/// An open socket's `opened:` or `closed:`, `request`, served as
/// [`serve_request`] serves a request, but answered as `caller`, whom the
/// socket's upgrade signed in, rather than one signed in now (area 7,
/// "When a socket opens and closes").
pub fn serve_hook<'a>(
    app: &'a App<'_>,
    executor: &'a dyn Executor,
    host: &'a dyn Host,
    worker: &'a Worker,
    request: &'a Request,
    caller: Option<crate::Caller>,
) -> crate::LocalFuture<'a, Response> {
    Box::pin(served(app, executor, host, worker, request, caller))
}

/// Readies `ctx` to answer `request`, a socket's `opened:` or `closed:`:
/// answered as `caller`, whom the socket's upgrade signed in, and its
/// failures logged with the socket's id. Nothing for any other request.
fn hooked(ctx: &mut Ctx<'_>, request: &Request, caller: Option<crate::Caller>) {
    if !request.socket.hook() {
        return;
    }
    if let Some(caller) = caller {
        ctx.admit(caller);
    }
    ctx.set_socket_id(crate::socket::hook_id(request));
}

/// A route test's socket's `opened:` or `closed:`, `request`, answered as
/// `caller` on the test's own `ctx`, which is left as it was.
async fn test_hook(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    caller: Option<crate::Caller>,
) -> Response {
    hooked(ctx, request, caller);
    let id = request_id(ctx, u64::from(ctx.actions()));
    let response = handle(app, executor, ctx, request, &id).await;
    let _ = ctx.take_admitted();
    ctx.set_socket_id(None);
    response
}

/// [`serve_request`]'s answer.
async fn served(
    app: &App<'_>,
    executor: &dyn Executor,
    host: &dyn Host,
    worker: &Worker,
    request: &Request,
    admitted: Option<crate::Caller>,
) -> Response {
    let app = &app.answering(request);
    let answered = worker.answered.get().wrapping_add(1);
    worker.answered.set(answered);
    let Some(now) = host.now_ms() else {
        let id = new_request_id(host, None, answered);
        let mut response = runtime_failure(INTERNAL_FAULT, &id, None);
        response.fault = Some(Box::new(crate::Fault {
            kind: crate::FaultKind::Defect("the host has no clock".into()),
            frames: Vec::new(),
        }));
        response.headers.push(("x-request-id".to_string(), id));
        if request.method == "HEAD" {
            response.body.clear();
        }
        return response;
    };
    let local = magic_links::from_this_machine(host, request);
    let request = local.as_ref().unwrap_or(request);
    let env = Env {
        seed: None,
        clock: Clock::fixed(now),
    };
    let mut ctx = Ctx::of(executor, host, env);
    hooked(&mut ctx, request, admitted);
    // What replaying it needs, kept when the deployment records its
    // failing requests (chunk E1b).
    if worker.records(host) {
        crate::recording::start(&mut ctx);
    }
    let began = worker.analytics(app, host).then(|| {
        ctx.watch_for_analytics(crate::analytics::day_of(now));
        host.monotonic_ms()
    });
    let id = request_id(&ctx, answered);
    let mut response =
        crate::boxed(|| answer_request(app, executor, &mut ctx, request, &id, Some(&worker.ready)))
            .await;
    if local.is_some() {
        magic_links::named_locally(&mut response);
    }
    crate::stream::abandon_left(&mut ctx).await;
    if let Some(began) = began {
        let ms = crate::analytics::since(host, began);
        crate::analytics::note(&mut ctx, app.table, request, &response, now, ms);
    }
    response.deferred = ctx.take_deferred();
    response.calls = ctx.take_calls();
    response.steps = ctx.take_steps(0);
    response.spans = ctx.take_spans();
    response.recorded = ctx.take_recorded();
    if ctx.recorded_run().is_some() {
        crate::recording::finish(&ctx, app, host, &id, &response);
    }
    if ctx.watching() && host.keeps_timelines() {
        hand_on_timeline(&ctx, app, host, &id, response.path());
    }
    response
}

/// Whether the caller of a socket opened with `request`, its messages'
/// request, is still signed in (area 7, "Staying signed in"): its
/// credential looked up as a request's is, once a minute for a socket
/// that sends nothing. `None` while it is, and when it can't be told, a
/// store that can't be reached or a deadline passed, which the next check
/// tries again; the close otherwise. Its route is found by the socket's
/// path, so a version of the program `jadpo dev` loaded since checks it
/// as its messages are answered.
pub fn socket_check<'a>(
    app: &'a App<'_>,
    executor: &'a dyn Executor,
    host: &'a dyn Host,
    request: &'a Request,
) -> crate::LocalFuture<'a, Option<crate::socket::Close>> {
    Box::pin(socket_checked(app, executor, host, request))
}

async fn socket_checked(
    app: &App<'_>,
    executor: &dyn Executor,
    host: &dyn Host,
    request: &Request,
) -> Option<crate::socket::Close> {
    let local = magic_links::from_this_machine(host, request);
    let request = local.as_ref().unwrap_or(request);
    let Found::Route {
        route: Some(number),
        ..
    } = app.routes.find("GET", &request.path)
    else {
        return Some(crate::socket::Close::GOING_AWAY);
    };
    let route = app.table.routes.get(number as usize)?;
    if !route.socket {
        return Some(crate::socket::Close::GOING_AWAY);
    }
    let subscribes = executor
        .plan()
        .events
        .is_some_and(|events| events.channels.subscription(&route.key).is_some());
    if !route.authentication.needs_caller() && !subscribes {
        return None;
    }
    let now = host.now_ms()?;
    let env = Env {
        seed: None,
        clock: Clock::fixed(now),
    };
    let mut ctx = Ctx::of(executor, host, env);
    let client = ctx.started().client().of(request);
    ctx.set_client(client);
    let mut deadline = host.sleep(u64::from(route.deadline_ms));
    let caller = if route.authentication.needs_caller() {
        let checked =
            crate::boxed(|| identity::authenticate(app, executor, &mut ctx, request, route));
        match race(checked, &mut deadline).await {
            First::Left(Ok(admitted)) => Some(admitted.caller),
            First::Right(()) => return None,
            First::Left(Err(refused)) => {
                return crate::socket::Close::for_refusal(refused.failure.0, refused.failure.1);
            }
        }
    } else {
        None
    };
    // And whether it may still hear its channel (area 7, "Staying signed
    // in"; chunk WS2).
    let heard =
        crate::boxed(|| may_hear(app, executor, &mut ctx, request, number, caller.as_ref()));
    let heard = race(heard, &mut deadline).await;
    ctx.set_caller(None);
    match heard {
        First::Left(Ok(Hearing::Refused)) => Some(crate::socket::Close::NOT_PERMITTED),
        First::Left(Ok(_) | Err(())) | First::Right(()) => None,
    }
}

/// Hands what answering request `id` did in full to `host`, which keeps
/// timelines (area 17; chunk E0), with the path it took (chunk E1). Out
/// of line, so answering a request keeps no room for it on the stack.
#[cold]
#[inline(never)]
fn hand_on_timeline(
    ctx: &Ctx<'_>,
    app: &App<'_>,
    host: &dyn Host,
    id: &str,
    path: Option<&crate::path_ids::PathId>,
) {
    if let Some(mut timeline) = ctx.timeline() {
        timeline.path = path.cloned();
        if crate::parts::PAGES {
            timeline.page = reports::shown(ctx, app).map(Box::new);
        }
        host.timeline_kept(id, timeline);
    }
}

/// Answers `request` with `app`'s routes, running what a route runs with
/// `executor` against `ctx`, whose stack is empty: what a route test's
/// request goes through, in the test's own context, made from `executor`
/// ([`Ctx::of`]), which reaches what the program started with.
pub async fn handle(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
) -> Response {
    let app = &app.answering(request);
    let response = answer_request(app, executor, ctx, request, request_id, None).await;
    crate::stream::abandon_left(ctx).await;
    response
}

async fn answer_request(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    ready: Option<&health::Readiness>,
) -> Response {
    // A request is never the system, whatever context it is answered in.
    ctx.background_mut().set_system(None);
    // Its client's address, chosen as the program started choosing it.
    let client = ctx.started().client().of(request);
    ctx.set_client(client);
    crate::analytics::follow(ctx, request);
    // The cookie binding a `same_browser:` magic link to this browser, for
    // `magic_links.redeem` in the application's own route (chunk 7.3b3).
    ctx.set_sign_in_cookie(
        app.table
            .identity
            .as_ref()
            .filter(|_| crate::parts::MAGIC_LINKS)
            .filter(|plan| plan.magic_links.as_ref().is_some_and(|m| m.same_browser))
            .and_then(magic_links::binding_cookie)
            .and_then(|cookie| magic_links::cookie_value(request, &cookie))
            .map(str::to_string),
    );
    // The cookie binding an OAuth client's request to this browser, for
    // `oauth.request`, `.approve` and `.deny` in the app's consent route
    // (area 8, "Acting as an OAuth provider").
    ctx.set_oauth_cookie(
        app.table
            .identity
            .as_ref()
            .filter(|_| crate::parts::OAUTH_PROVIDER)
            .and_then(oauth_provider::binding_cookie)
            .and_then(|cookie| magic_links::cookie_value(request, &cookie))
            .map(str::to_string),
    );
    // Its trace is its own, which what it emits carries to each subscriber
    // (area 12, question 17): the trace context a `traceparent` names is
    // linked from it, and continued only once the caller signs in as a
    // service `telemetry: { trusted_apps: }` lists (area 16, "Trace
    // context and request IDs from outside"; chunk O2). Its external IDs
    // are kept on its root span.
    let trace = trace_started(ctx, request);
    // Which origins its answer is for (area 7, "Calls from another
    // origin"; chunk F1), found before the route runs.
    let scope = cors::scope(app, ctx.started().origins(), request);
    let mut response =
        crate::boxed(|| respond(app, executor, ctx, request, request_id, ready)).await;
    trace_answered(ctx, &mut response, trace);
    path_answered(ctx, &mut response);
    if crate::parts::PAGES && ctx.trail().is_some() {
        reports::keep(ctx, app, request, &mut response);
        reports::settle(ctx, app, request, &mut response);
        // Only for a report about to be written, and never on the answer.
        if reports::recovers(ctx) {
            crate::boxed(|| reports::recover(ctx, app)).await;
        }
    }
    response.client = ctx.client().map(str::to_string);
    response.refused = ctx.take_sign_in_refused();
    if scope != cors::Scope::None {
        cors::finish(app, ctx.started().origins(), request, scope, &mut response);
    }
    response
        .headers
        .push(("x-request-id".to_string(), request_id.to_string()));
    #[cfg(not(target_arch = "wasm32"))]
    squeezed::sent(ctx, app.table, request, &mut response);
    if request.method == "HEAD" {
        response.body.clear();
        response.stream = None;
    }
    response
}

// Each of these runs outside the request's own futures, so what it holds
// never adds to the stack the request's deepest work runs on: a test
// Worker's is 1 MB.

/// The request's own trace, started as it arrives, with what it brought
/// from outside kept on `ctx`, boxed and only when it brought something
/// (chunk O2).
#[inline(never)]
fn trace_started(ctx: &mut Ctx<'_>, request: &Request) -> crate::outbox::Trace {
    let outside = crate::telemetry::incoming::Outside::of(request);
    if outside.is_empty() {
        ctx.take_outside();
    } else {
        *ctx.outside_mut() = outside;
    }
    let trace = ctx.new_trace();
    ctx.set_trace(Some(trace));
    trace
}

/// What `response` is sent to telemetry as: its trace, the trusted
/// caller's span it continued or the trace it links to, and the
/// attributes from outside its root span keeps.
#[inline(never)]
fn trace_answered(ctx: &mut Ctx<'_>, response: &mut Response, trace: crate::outbox::Trace) {
    let outside = ctx.take_outside();
    response.trace = Some(outside.continued.unwrap_or(trace));
    response.outside = outside.outward();
}

/// Starts recording the path of the request route `number`, `route`,
/// answers (chunk E1): out of line, so answering a request keeps no room
/// for it on the stack.
#[inline(never)]
fn record_route_path(ctx: &mut Ctx<'_>, app: &App<'_>, number: u32, route: &RoutePlan) {
    let root = match route.run {
        Run::Action(callable) => Some(callable),
        _ => None,
    };
    ctx.record_path(number, app.routes.path_places(), &route.key, root);
    ctx.request_found();
}

/// Starts recording the path of a request webhook `at` of `webhooks`
/// answers (area 16, "Path IDs"; chunk E1c): its place after the routes,
/// for what it answers without the app's code, out of line as a route's
/// is. A reply's action takes its own place as it starts
/// (`crate::webhooks::replies`).
#[inline(never)]
fn record_webhook_path(
    ctx: &mut Ctx<'_>,
    app: &App<'_>,
    webhooks: &[jadpo_std::provider::WebhookPlan],
    at: usize,
) {
    let routes = u32::try_from(app.table.routes.len()).unwrap_or(u32::MAX);
    let (Some(place), Some(webhook)) = (
        jadpo_std::path_ids::webhook_place(webhooks, at, None),
        webhooks.get(at),
    ) else {
        return;
    };
    let key = jadpo_std::path_ids::webhook_key(&webhook.segments);
    ctx.record_path(
        routes.saturating_add(place),
        app.routes.path_places(),
        &key,
        None,
    );
}

/// Writes the path of the request being answered, once its action has
/// ended (chunk E1), out of line.
#[inline(never)]
fn path_written(executor: &dyn Executor, ctx: &mut Ctx<'_>) {
    ctx.finish_path(executor.path_shapes());
}

/// The path `response`'s request took (area 16, "Path IDs"; chunk E1),
/// kept for a test's record. Its route's action wrote it as it ended
/// ([`path_written`]), so what is left to write here entered no frame and
/// needs no shapes; answering a request holds nothing more across its
/// waits for it, which a WebAssembly module's stack has little room for.
#[inline(never)]
fn path_answered(ctx: &mut Ctx<'_>, response: &mut Response) {
    if let Some(path) = ctx.finish_path(&[]) {
        response.outside.get_or_insert_with(Box::default).path = Some(*path);
    }
    if let Some(route) = &response.route {
        ctx.keep_request_path(route, response.status, response.code.as_deref());
    }
}

/// Continues the trace context the request named when `caller` is one
/// `trusted_apps:` lists.
#[inline(never)]
fn continue_trusted(executor: &dyn Executor, ctx: &mut Ctx<'_>, caller: &crate::Caller) {
    ctx.continue_trusted(executor.plan().telemetry, caller);
}

async fn respond(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    ready: Option<&health::Readiness>,
) -> Response {
    // A standby serves nothing but its health checks while another server
    // holds the app's Matter fabric (area 11, "Where it runs"; chunk MT1).
    if crate::fabric::standby(executor, ctx.host())
        && !matches!(
            app.routes.find(&request.method, &request.path),
            Found::Health { .. }
        )
    {
        return runtime_failure(UNAVAILABLE, request_id, None);
    }
    // A file's signed link (area 16, "Downloading"), or an upload's
    // address ("Uploading"), when the path's store is one that keeps
    // files; `/files/...` is any other route's otherwise.
    if crate::parts::FILES
        && let Some((store, link)) = downloads::path(request)
        && let Some(response) =
            crate::boxed(|| downloads::answer(ctx, request, request_id, store, link)).await
    {
        return response;
    }
    if crate::parts::FILES
        && let Some(address) = uploads::path(request)
        && let Some(response) =
            crate::boxed(|| uploads::answer(ctx, request, request_id, address)).await
    {
        return response;
    }
    // What the path is, found once in the trie (chunk 8.1k).
    let found = app.routes.find(&request.method, &request.path);
    if let Found::Health { ready: readiness } = found {
        let mut response =
            health::answer(app.table, ctx, request, request_id, readiness, ready).await;
        response.route = Some(app.routes.health_label(readiness));
        return response;
    }
    // What its pages are drawn with (area 22).
    if crate::parts::PAGES {
        if let Some(font) = look::font(request, executor.plan().font) {
            return font;
        }
        if let Some(picture) = front::file(request, &app.table.pictures) {
            return picture;
        }
        let own = executor.plan().script;
        if let Some(script) = script::file(request, app.table, own) {
            return script;
        }
        // What a page says went wrong in its browser (chunk PG16).
        if browser::is_report(request, app) {
            return crate::boxed(|| browser::answer(app, own, ctx, request, request_id)).await;
        }
        if let Some(held) = map::file(request, app.table, executor.plan().map) {
            return held;
        }
        // A button that is on every page belongs to none of them.
        if counts::is_press(request, app.table) {
            let pressed =
                crate::boxed(|| counts::press(app, executor, ctx, request, request_id)).await;
            return data::onward(app, executor, request, pressed);
        }
        if language::is_pick(request, app.table) {
            let picked = language::pick(app, ctx, request, request_id);
            return data::onward(app, executor, request, picked);
        }
        if let Some(path) = pages::is_photo(request) {
            return crate::boxed(|| {
                pages::shared_photo(app, executor, ctx, request, request_id, path)
            })
            .await;
        }
    }
    // A webhook's route is the runtime's own (area 11, "Receiving from
    // outside"; chunk 7.7), counted against its address before anything
    // in it is read, whatever credential it carries.
    if crate::parts::RECEIVING
        && let Found::Webhook(at) = found
        && let Some(response) =
            crate::boxed(|| webhook(app, executor, ctx, request, request_id, at)).await
    {
        return response;
    }
    // The erasure log, for a backup service's own key (area 15, "What a
    // backup service reads"; chunk O5), counted against its address before
    // the key is read, as a webhook's credential is.
    if crate::parts::ERASURE && found == Found::ErasureLog {
        return crate::boxed(|| erasures_logged(app, ctx, request, request_id)).await;
    }
    // A page is what its route answers this request, drawn, and what is
    // sent to it goes to one of its buttons' routes (area 22).
    if crate::parts::PAGES {
        if matches!(
            found,
            Found::Page(_) | Found::Form(_) | Found::SignIn { .. }
        ) {
            ctx.counts_once();
            if data::asked(request).is_err() {
                return runtime_failure(data::NOT_ACCEPTABLE, request_id, None);
            }
        }
        if let Found::Page(number) = found {
            if ready.is_some() {
                reports::start(ctx, app, request, reports::Drawn::Page(number));
            }
            let answered =
                crate::boxed(|| pages::answer(app, executor, ctx, request, request_id, number))
                    .await;
            return data::onward(app, executor, request, answered);
        }
        if let Found::Form(number) = found {
            if ready.is_some() {
                reports::start(ctx, app, request, reports::Drawn::Form(number));
            }
            let answered =
                crate::boxed(|| forms::answer(app, executor, ctx, request, request_id, number))
                    .await;
            return data::onward(app, executor, request, answered);
        }
        if let Found::SignIn { link } = found {
            return crate::boxed(|| {
                sign_in_page::answer(app, executor, ctx, request, request_id, link)
            })
            .await;
        }
    }
    limited_request(app, executor, ctx, request, request_id, found).await
}

/// What webhook `at` answers, counted against its address before anything
/// in it is read; `None` when the program receives none. A future of its
/// own, so a build without receiving carries none of it
/// ([`jadpo_std::parts`]), as [`erasures_logged`] is.
async fn webhook(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    at: u32,
) -> Option<Response> {
    let started = ctx.started();
    let webhooks = executor.plan().webhooks(&started);
    let webhooks = webhooks.as_ref()?;
    let plan = webhooks.plan.get(at as usize)?;
    if let Some(response) = by_address(ctx, request_id).await {
        return Some(response);
    }
    // Its path names the webhook from here on, as a route's names its
    // route once found (chunk E1c).
    record_webhook_path(ctx, app, webhooks.plan, at as usize);
    if !headers_readable(request) {
        return Some(runtime_failure(HEADER_UNREADABLE, request_id, None));
    }
    let mut response = crate::boxed(|| {
        crate::webhooks::answer(
            app,
            executor,
            webhooks,
            (at as usize, plan),
            ctx,
            request,
            request_id,
        )
    })
    .await;
    response.route = app.routes.webhook_label(at);
    Some(response)
}

/// What the erasure log answers its reader, counted against its address
/// before the key is read.
async fn erasures_logged(
    app: &App<'_>,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
) -> Response {
    if let Some(response) = by_address(ctx, request_id).await {
        return response;
    }
    if !headers_readable(request) {
        return runtime_failure(HEADER_UNREADABLE, request_id, None);
    }
    // Boxed, so what it holds never adds to the stack a request's deepest
    // work runs on.
    let mut response = crate::boxed(|| erasure_log::answer(ctx, request, request_id)).await;
    response.route = app.routes.erasure_log_label();
    response
}

/// What one of the app's routes answered a page, given again where a
/// browser's report is replayed (chunk PG17).
#[cfg(feature = "testing")]
#[derive(Clone, Debug, Default)]
pub struct StoodIn {
    pub status: u16,
    pub code: Option<String>,
    pub body: Vec<u8>,
    /// Which of the page's people its reader is.
    pub people: Vec<u32>,
}

/// Answers `request` with the route `found`, counting it against its
/// limits.
async fn limited_request(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    found: Found,
) -> Response {
    let seen = match found {
        Found::Route { route, .. } => crate::analytics::calling(ctx, route),
        _ => None,
    };
    // Which route a page's request calls, for its report (chunk PG12).
    let called = match found {
        Found::Route { route, .. } if crate::parts::PAGES && ctx.trail().is_some() => route,
        _ => None,
    };
    if called.is_some() {
        reports::calling(ctx);
    }
    #[cfg(feature = "testing")]
    if let Some(number) = called
        && let Some(stood) = ctx.host().stands_in(number)
    {
        ctx.set_page_people(stood.people);
        let response = Response {
            status: stood.status,
            code: stood.code,
            body: stood.body,
            ..Response::default()
        };
        reports::called(ctx, app, number, &response);
        crate::analytics::called(ctx, app.table, request, seen, &response);
        return response;
    }
    // A request with a credential counts against its caller once signed
    // in, or against its address if it isn't; every other request against
    // its address, here. A route with a limit of its own (`rate_limit:`,
    // area 16) counts that in place of the defaults; one by address counts
    // whatever credential comes, before anything is read. One with none
    // (`rate_limit: none`) counts nothing here, though a credential it
    // refuses still counts against its address.
    let deferred = identity::carries_credential(app.table, request);
    let own = own_limit(app, &found);
    let limited = match own {
        Some(RouteLimit::Own(own)) if !deferred || own.by == RateLimitKey::Ip => {
            own_by_address(ctx, own, request_id).await
        }
        None if !deferred => once_by_address(ctx, request_id).await,
        _ => None,
    };
    if let Some(response) = limited {
        if let Some(number) = called {
            reports::called(ctx, app, number, &response);
        }
        crate::analytics::called(ctx, app.table, request, seen, &response);
        return response;
    }
    let mut response =
        crate::boxed(|| route_request(app, executor, ctx, request, request_id, found)).await;
    if deferred
        && !response.counted
        && let Some(limited) = once_by_address(ctx, request_id).await
    {
        response = limited;
    }
    response.counted = false;
    if let Some(number) = called {
        reports::called(ctx, app, number, &response);
    }
    crate::analytics::called(ctx, app.table, request, seen, &response);
    response
}

/// 429 when `request`'s address has used its allowance, as the host
/// counts it: an IPv6 client by its /64 ([`address::counted_as`]), on
/// every route this guards, the magic-link and passkey routes among them.
async fn by_address(ctx: &Ctx<'_>, request_id: &str) -> Option<Response> {
    let key = format!("address {}", client_address(ctx));
    counted(ctx, &key, ADDRESS_LIMIT, request_id).await
}

/// [`by_address`], for a route a page may be calling.
async fn once_by_address(ctx: &mut Ctx<'_>, request_id: &str) -> Option<Response> {
    let key = format!("address {}", client_address(ctx));
    counted_once(ctx, key, ADDRESS_LIMIT, request_id).await
}

/// One more request for `key` against a default limit, unless a route called
/// for the same page has counted it.
async fn counted_once(
    ctx: &mut Ctx<'_>,
    key: String,
    limit: RateLimit,
    request_id: &str,
) -> Option<Response> {
    if ctx.has_counted(&key) {
        return None;
    }
    let limited = counted(ctx, &key, limit, request_id).await;
    if limited.is_none() {
        ctx.set_counted(key);
    }
    limited
}

/// 429 when `request`'s address has loaded its allowance of pictures.
async fn pictures_by_address(ctx: &Ctx<'_>, request_id: &str) -> Option<Response> {
    let key = format!("pictures address {}", client_address(ctx));
    counted(ctx, &key, PICTURE_LIMIT, request_id).await
}

fn client_address(ctx: &Ctx<'_>) -> String {
    ctx.client()
        .map_or_else(|| "unknown".to_string(), address::counted_as)
}

/// The limit the found route writes with `rate_limit:`, its own or its
/// API's (area 16, "Rate limits"), which it counts in place of the
/// defaults, or its `rate_limit: none`.
fn own_limit<'a>(app: &App<'a>, found: &Found) -> Option<&'a RouteLimit> {
    let Found::Route {
        route: Some(number),
        ..
    } = found
    else {
        return None;
    };
    app.table.routes.get(*number as usize)?.rate_limit.as_ref()
}

/// 429 when `request`'s address has used `own`'s allowance.
async fn own_by_address(ctx: &Ctx<'_>, own: &RouteRateLimit, request_id: &str) -> Option<Response> {
    let key = format!("{} address {}", own.counted, client_address(ctx));
    counted(ctx, &key, own.limit, request_id).await
}

/// One more request for `key`, as the host counts it against `limit`: the
/// 429 if it is over.
async fn counted(ctx: &Ctx<'_>, key: &str, limit: RateLimit, request_id: &str) -> Option<Response> {
    match ctx.host().rate_limit(key, limit, ctx.now()).await {
        Allowed::Yes => None,
        Allowed::No { retry_after } => Some(rate_limited(request_id, retry_after, limit)),
    }
}

/// A refused request: its wait, and the limit in the headers of the IETF
/// draft (area 7, "Rate-limited requests").
fn rate_limited(request_id: &str, retry_after: u64, limit: RateLimit) -> Response {
    let mut response = runtime_failure(RATE_LIMITED, request_id, None);
    response
        .headers
        .push(("retry-after".to_string(), retry_after.to_string()));
    limit_headers(&mut response, retry_after, limit);
    response.counted = true;
    response
}

/// The headers of the IETF draft for a refusal over `limit`: what the
/// limit is, and none left for `wait` seconds.
pub(crate) fn limit_headers(response: &mut Response, wait: u64, limit: RateLimit) {
    response.headers.extend([
        (
            "ratelimit-policy".to_string(),
            format!(
                "\"default\";q={};w={}",
                limit.requests,
                limit.window_ms / 1000
            ),
        ),
        ("ratelimit".to_string(), format!("\"default\";r=0;t={wait}")),
    ]);
}

async fn route_request(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    found: Found,
) -> Response {
    if found == Found::Unreadable {
        return runtime_failure(INVALID_REQUEST, request_id, None);
    }
    if !headers_readable(request) {
        return runtime_failure(HEADER_UNREADABLE, request_id, None);
    }
    if request.too_large || request.body.len() > BODY_LIMIT {
        return runtime_failure(REQUEST_TOO_LARGE, request_id, None);
    }
    // A fixed segment beats a placeholder: of the routes for this method,
    // the one with fixed text earliest (the trie's walk).
    let Found::Route { route, allow } = found else {
        // Browsers ask every site for this when its pages name no icon. An
        // app with none has said nothing wrong, so its reader's console
        // stays empty.
        if request.path == "/favicon.ico" && !app.table.pages.is_empty() {
            return Response {
                status: 204,
                headers: vec![(
                    "cache-control".to_string(),
                    "public, max-age=86400".to_string(),
                )],
                ..Response::default()
            };
        }
        if let Some(links) = app.table.android.as_ref().filter(|_| {
            request.path == jadpo_std::pages::ASSET_LINKS
                && matches!(request.method.as_str(), "GET" | "HEAD")
        }) {
            return Response {
                status: 200,
                headers: [
                    ("content-type", "application/json"),
                    ("cache-control", "public, max-age=3600"),
                    ("x-content-type-options", "nosniff"),
                ]
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .into(),
                body: links.vouches().into_bytes(),
                ..Response::default()
            };
        }
        return runtime_failure(ROUTE_NOT_FOUND, request_id, None);
    };
    if request.method == "OPTIONS" {
        return Response {
            status: 204,
            headers: vec![("allow".to_string(), allow.allow())],
            ..Response::default()
        };
    }
    let Some((number, route)) =
        route.and_then(|number| Some((number, app.table.routes.get(number as usize)?)))
    else {
        let mut response = runtime_failure(METHOD_NOT_ALLOWED, request_id, None);
        response.headers.push(("allow".to_string(), allow.allow()));
        return response;
    };
    // A condition on an entity tag or a date can't hold, since Jadpo sends
    // neither, so the request is refused before anything runs, whatever
    // its method: a client that believes its write is guarded never has
    // it go ahead unguarded (area 7, "Conditional headers"; chunk Q16).
    if request.header("if-match").is_some() || request.header("if-unmodified-since").is_some() {
        let mut response = runtime_failure(PRECONDITION_FAILED, request_id, None);
        response.route = app.routes.label(number);
        return response;
    }
    // The path it takes is recorded from here (area 16, "Path IDs";
    // chunk E1).
    record_route_path(ctx, app, number, route);
    // An API's MCP endpoint and its metadata (area 7, "Actions as tools
    // for agents"), which sign in and count their requests themselves.
    match route.run {
        Run::Mcp(at) if crate::parts::MCP => {
            let mut response =
                crate::boxed(|| mcp::answer(app, executor, ctx, request, request_id, at)).await;
            response.route = app.routes.label(number);
            return response;
        }
        Run::McpMetadata(at) if crate::parts::MCP => {
            let mut response = mcp::metadata(app, ctx, request_id, at);
            response.route = app.routes.label(number);
            return response;
        }
        _ => {}
    }
    // A socket's `GET` that doesn't ask to upgrade rightly, or that the
    // host can't hold, is answered before anyone signs in (area 7,
    // "Opening the socket").
    if route.socket
        && !request.socket.on_socket()
        && let Some(mut refused) = socket_refused(request, request_id)
    {
        refused.route = app.routes.label(number);
        return refused;
    }
    // Work that never waits checks the deadline as it runs.
    ctx.set_deadline(Some(u64::from(route.deadline_ms)));
    // A `HEAD` serves nothing, so it keeps none of the events what it runs
    // emits (area 7, "A `GET` that runs an action"; chunk Q16).
    ctx.set_serves_nothing(request.method == "HEAD");
    let mut response =
        crate::boxed(|| run_route(app, executor, ctx, request, request_id, (number, route))).await;
    ctx.set_serves_nothing(false);
    ctx.set_deadline(None);
    response.route = app.routes.label(number);
    response
}

/// Whether every header's value is printable ASCII, spaces and tabs
/// included: a value a host couldn't read as such reaches the runtime as
/// it came, and is refused rather than dropped, so a credential or an
/// `Idempotency-Key` is never silently left out.
fn headers_readable(request: &Request) -> bool {
    request.headers.iter().all(|(_, value)| {
        value
            .bytes()
            .all(|byte| byte == b'\t' || (b' '..=b'~').contains(&byte))
    })
}

/// Whether the request says its body is JSON: `application/json`, or
/// another `application/…+json` type, with any parameters. Only such a
/// body is read, so a form a browser posts across sites never reaches an
/// action.
fn json_content(request: &Request) -> bool {
    request.header("content-type").is_some_and(|value| {
        let essence = value
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        essence == "application/json"
            || (essence.starts_with("application/") && essence.ends_with("+json"))
    })
}

/// A path's segments, percent-decoded; `None` when one isn't valid UTF-8.
#[cfg(test)]
fn split_path(path: &str) -> Option<Vec<String>> {
    path.split('/')
        .filter(|segment| !segment.is_empty())
        .map(|segment| percent_decode(segment, false))
        .collect()
}

/// Segment `raw` of a path, percent-decoded: borrowed when it has no
/// escapes. The trie has refused a path with one that isn't text, which
/// reads here as empty.
pub(crate) fn decoded(raw: &str) -> std::borrow::Cow<'_, str> {
    if raw.contains('%') {
        std::borrow::Cow::Owned(percent_decode(raw, false).unwrap_or_default())
    } else {
        std::borrow::Cow::Borrowed(raw)
    }
}

/// `text` with its `%XX` escapes decoded, and `+` read as a space in a
/// query string; `None` when an escape is malformed or the bytes aren't
/// UTF-8.
pub(crate) fn percent_decode(text: &str, plus: bool) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'%' => {
                let hex = text.get(at + 1..at + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                at += 3;
            }
            b'+' if plus => {
                out.push(b' ');
                at += 1;
            }
            other => {
                out.push(other);
                at += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// A query string's values, by key, in the order they came; `None` when
/// it can't be read.
pub(crate) fn query_values(query: &str) -> Option<BTreeMap<String, Vec<String>>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        out.entry(percent_decode(key, true)?)
            .or_default()
            .push(percent_decode(value, true)?);
    }
    Some(out)
}

/// What reading a route's request gave (chunk 8.1p).
#[derive(Debug)]
pub enum Read {
    /// Answered with this failure before its values are read: a query
    /// string or a body the runtime can't read, or a body not sent as JSON.
    Refused((u16, &'static str, &'static str)),
    /// The problems found reading its values, in order (`invalid_input`).
    Problems(Vec<Problem>),
    /// Each placeholder's value, in the path's order, and its input.
    Values {
        params: Vec<Option<Value>>,
        input: Option<Value>,
    },
}

/// Route `number`'s placeholders and input, read from `request`: by the
/// route's typed entry where the program gives one (chunk 8.1p), and by
/// the codec walk otherwise. A query string or a body the route doesn't
/// read is refused here too, as an unknown field is, so either way a
/// request is refused for the same reasons, in the same order.
pub fn read_request(app: &App<'_>, number: u32, request: &Request) -> Read {
    let Some(route) = app.table.routes.get(number as usize) else {
        return Read::Values {
            params: Vec::new(),
            input: None,
        };
    };
    let entry = app.entry(number);
    let mut reading = Reading::new(app.codecs, Vec::new());
    let params = placeholders(app, number, request, &mut reading);
    // A query string or a body the route doesn't read is refused, as an
    // unknown field is: the query's keys each, the body as a whole.
    let reads_query = route.input.as_ref().is_some_and(|plan| plan.query);
    let reads_body = route.input.as_ref().is_some_and(|plan| !plan.query);
    if !reads_query && let Some(query) = request.query.as_deref() {
        let Some(values) = query_values(query) else {
            return Read::Refused(INVALID_REQUEST);
        };
        for key in values.into_keys() {
            reading.problems_mut().push(Problem {
                field: key,
                rule: "unknown_field".to_string(),
            });
        }
    }
    if !reads_body && !request.body.iter().all(u8::is_ascii_whitespace) {
        reading.problems_mut().push(Problem {
            field: String::new(),
            rule: "unknown_field".to_string(),
        });
    }
    // The input.
    let input = match &route.input {
        None => None,
        Some(plan) => {
            let read = match entry.and_then(|entry| entry.input) {
                Some(read) => typed_input(plan, request, &mut reading, read),
                None => walked_input(app, plan, request, reading.problems_mut()),
            };
            match read {
                Ok(input) => input,
                Err(refused) => return Read::Refused(refused),
            }
        }
    };
    let problems = reading.into_problems();
    if !problems.is_empty() {
        return Read::Problems(problems);
    }
    Read::Values { params, input }
}

/// Whether `request`'s body is blank, empty or only whitespace, and read
/// as `{}` (area 7, "A request with no body"; chunk 10.7b): it is when no
/// field of input `plan` must come in the body, each optional, with a
/// default or read from a header, whatever its `Content-Type` says. When
/// one must, a blank body is refused as any body that can't be read is.
fn blank_reads_empty(
    codecs: &Codecs<'_>,
    plan: &jadpo_std::http::InputPlan,
    request: &Request,
) -> bool {
    if plan.query || !request.body.iter().all(u8::is_ascii_whitespace) {
        return false;
    }
    let Some(Codec::Object { shape, fields, .. }) = codecs.codecs.get(plan.codec.0 as usize) else {
        return false;
    };
    let Some(shape) = codecs.shapes.get(shape.0 as usize) else {
        return false;
    };
    (0..fields.len()).all(|slot| match shape.field(slot) {
        Some((name, absent)) => absent || plan.headers.iter().any(|(field, _)| field == name),
        None => true,
    })
}

/// A route's input read by the codec walk: its query string's values or
/// its body as a `serde_json` object, its header fields put in, then read
/// by its codec.
fn walked_input(
    app: &App<'_>,
    plan: &jadpo_std::http::InputPlan,
    request: &Request,
    problems: &mut Vec<Problem>,
) -> Result<Option<Value>, (u16, &'static str, &'static str)> {
    let mut object = serde_json::Map::new();
    // The body's numbers as written, so a vector's items are read from
    // their own text (chunk 5.8c).
    let mut numbers = jadpo_value::json::Numbers::default();
    if plan.query {
        let Some(values) = query_values(request.query.as_deref().unwrap_or("")) else {
            return Err(INVALID_REQUEST);
        };
        let lists = list_fields(app, plan.codec);
        for (key, values) in values {
            let value = if lists.contains(&key) {
                serde_json::Value::Array(
                    values.into_iter().map(serde_json::Value::String).collect(),
                )
            } else if values.len() == 1 {
                values
                    .into_iter()
                    .next()
                    .map_or(serde_json::Value::Null, serde_json::Value::String)
            } else {
                // A single value given twice: reported as the wrong kind.
                serde_json::Value::Array(
                    values.into_iter().map(serde_json::Value::String).collect(),
                )
            };
            object.insert(key, value);
        }
    } else if !blank_reads_empty(&app.codecs, plan, request) {
        // The body's members, unless it is blank and read as `{}`.
        if !json_content(request) {
            return Err(BODY_NOT_JSON);
        }
        if request.body.iter().all(u8::is_ascii_whitespace) {
            return Err(INVALID_REQUEST);
        }
        // A member named twice makes the body unreadable, as `json.read`
        // reads it (chunk 5.8c).
        match jadpo_value::json::parse(&request.body) {
            Some((serde_json::Value::Object(entries), written)) => {
                object = entries;
                numbers = written;
            }
            Some(_) => {
                problems.push(Problem {
                    field: String::new(),
                    rule: "type".to_string(),
                });
            }
            None => return Err(INVALID_REQUEST),
        }
    }
    // Fields read from headers never come in the body or the query.
    for (field, header) in &plan.headers {
        if object.contains_key(field) {
            problems.push(Problem {
                field: field.clone(),
                rule: "unknown_field".to_string(),
            });
            object.remove(field);
        }
        if let Some(value) = request.header(header) {
            object.insert(field.clone(), header_json(app, plan.codec, field, value));
        }
    }
    // A body's `Int` is read in the form Jadpo writes it; a query
    // string's values are text (area 2, "Numbers in JSON").
    let path = Path::default().numbered(&numbers);
    let path = if plan.query { path } else { path.sent() };
    let before = problems.len();
    let value = app.codecs.read(
        plan.codec,
        &serde_json::Value::Object(object),
        &path,
        problems,
    );
    Ok(if problems.len() > before { None } else { value })
}

/// A route's input read by its typed entry's reader (chunk 8.1p): its
/// query string's values, or its body read in place ([`Doc`]), as the
/// members of an object with its header fields in place of any member of
/// their names, refused and reported as [`walked_input`] refuses and
/// reports them.
fn typed_input(
    plan: &jadpo_std::http::InputPlan,
    request: &Request,
    reading: &mut Reading<'_>,
    read: InputReader,
) -> Result<Option<Value>, (u16, &'static str, &'static str)> {
    let values;
    let doc;
    let members = if plan.query {
        values = query_values(request.query.as_deref().unwrap_or("")).ok_or(INVALID_REQUEST)?;
        Members::query(&values)
    } else {
        let blank = blank_reads_empty(reading.codecs(), plan, request);
        if !blank && !json_content(request) {
            return Err(BODY_NOT_JSON);
        }
        if !blank && request.body.iter().all(u8::is_ascii_whitespace) {
            return Err(INVALID_REQUEST);
        }
        // A member named twice makes the body unreadable, as `json.read`
        // reads it (chunk 5.8c). A blank body read as `{}` is parsed as
        // one, so it is read exactly as `{}` sent is.
        let body: &[u8] = if blank { b"{}" } else { &request.body };
        doc = Doc::parse(body).ok_or(INVALID_REQUEST)?;
        match doc.root().members() {
            Some(members) => members,
            None => {
                reading.problems_mut().push(Problem {
                    field: String::new(),
                    rule: "type".to_string(),
                });
                Members::empty()
            }
        }
    };
    // Fields read from headers never come in the body or the query.
    let mut headers = Vec::with_capacity(plan.headers.len());
    for (field, header) in &plan.headers {
        if members.contains(field) {
            reading.problems_mut().push(Problem {
                field: field.clone(),
                rule: "unknown_field".to_string(),
            });
        }
        headers.push((field.as_str(), request.header(header)));
    }
    let members = members.with_headers(&headers);
    let before = reading.count();
    let value = read(reading, &members);
    Ok(if reading.count() > before {
        None
    } else {
        value
    })
}

async fn run_route(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    (number, route): (u32, &RoutePlan),
) -> Response {
    // The deadline counts from here; the timer is made at once.
    let host = ctx.host();
    let mut deadline = host.sleep(u64::from(route.deadline_ms));
    // A stream the route sends ends by it too (chunk 5.5v6).
    let ends_at = host
        .monotonic_ms()
        .map(|now| now.saturating_add(u64::from(route.deadline_ms)));
    // So does how long a route waits for its follow-on work (chunk 6.3).
    let within = route
        .settle
        .as_ref()
        .map(|settle| host.sleep(u64::from(settle.within_ms)));
    // Who is calling, before the input is read or anything runs (area 8).
    let mut reissued = None;
    let mut exchanged = None;
    let mut browser = false;
    // A generated test's request is answered as the caller it gives, in
    // place of one signed in (area 13, "Tests generated for each route").
    let admitted = if route.authentication.needs_caller() {
        ctx.take_admitted()
    } else {
        None
    };
    let caller = if let Some(admitted) = admitted {
        Some(admitted)
    } else if route.authentication.needs_caller() {
        let checked = crate::boxed(|| identity::authenticate(app, executor, ctx, request, route));
        match race(checked, &mut deadline).await {
            First::Left(Ok(admitted)) => {
                reissued = admitted.reissued;
                exchanged = admitted.exchanged;
                browser = admitted.browser;
                Some(admitted.caller)
            }
            First::Left(Err(refused)) => {
                // A socket's message, or its `opened:`, whose caller is no
                // longer signed in closes it with 1008 (area 8, "A
                // WebSocket stays signed in").
                if request.socket.on_socket() {
                    let mut response = identity::refusal(app.table, &refused, request_id);
                    response.socket =
                        crate::socket::Close::for_refusal(response.status, refused.failure.1)
                            .map(|close| Box::new(Socketed::Closes(close)));
                    response.fault = refused.fault;
                    return response;
                }
                if refused.credential
                    && let Some(limited) = once_by_address(ctx, request_id).await
                {
                    return limited;
                }
                let mut response = identity::refusal(app.table, &refused, request_id);
                response.counted = refused.credential;
                response.fault = refused.fault;
                return response;
            }
            First::Right(()) => return runtime_failure(DEADLINE_EXCEEDED, request_id, None),
        }
    } else {
        // A route anyone may call runs as no one, so a request with a
        // credential counts against its address before it runs, as every
        // other does: against the route's own limit if it counts callers,
        // whom this one isn't, unless that has counted it already.
        if identity::carries_credential(app.table, request) && !request.socket.hook() {
            let limited = match &route.rate_limit {
                None => once_by_address(ctx, request_id).await,
                Some(RouteLimit::Own(own)) if own.by == RateLimitKey::Caller => {
                    own_by_address(ctx, own, request_id).await
                }
                Some(_) => None,
            };
            if let Some(limited) = limited {
                return limited;
            }
        }
        None
    };
    let was_counted = caller.is_none() && identity::carries_credential(app.table, request);
    // A service of the same installation, as `trusted_apps:` lists it,
    // has the trace context it named continued (chunk O2).
    if let Some(caller) = &caller {
        continue_trusted(executor, ctx, caller);
    }
    // A socket's `opened:` and `closed:` count as its upgrade, which was
    // counted.
    if let Some(caller) = caller.as_ref().filter(|_| !request.socket.hook()) {
        let limited = match &route.rate_limit {
            None => counted_once(ctx, caller.key.clone(), CALLER_LIMIT, request_id).await,
            Some(RouteLimit::Own(own)) if own.by == RateLimitKey::Caller => {
                let key = format!("{} {}", own.counted, caller.key);
                counted(ctx, &key, own.limit, request_id).await
            }
            Some(_) => None,
        };
        if let Some(limited) = limited {
            return limited;
        }
    }
    // A token narrowed to its scopes keeps its keys apart from its
    // person's other credentials', so a repeat never answers it with a
    // response they were given (area 9, "Scopes"; chunk N2).
    let scope = caller.as_ref().map_or_else(
        || idempotency::ANONYMOUS.to_string(),
        |caller| match &caller.scopes {
            Some(scopes) => format!("{} scopes {}", caller.key, scopes.join(" ")),
            None => caller.key.clone(),
        },
    );
    // The challenge widget's token, checked before anything runs and
    // within the deadline (area 16, "Bot protection"; chunk C5); taken as
    // given for a generated test's request answered with what it forces.
    // Made and boxed in a frame of its own, so neither the check nor its
    // provider call is held in, or built on, this deep frame.
    if route.bot_check
        && exchanged.is_none()
        && !ctx.forcing()
        && let Some(refused) =
            bot_checked(app, executor, ctx, request, request_id, &mut deadline).await
    {
        return refused;
    }
    let mut response = match (exchanged, &route.run) {
        // The exchange runs nothing: the key's read signed its token.
        (Some(exchanged), _) => exchange(request, request_id, exchanged),
        // The runtime answers the passkey routes itself (area 8,
        // "Passkeys"), with no idempotency key: a replayed answer is never
        // answered from a stored response.
        (None, Run::Passkey(step)) if crate::parts::PASSKEYS => {
            let answered = crate::boxed(|| {
                passkeys::answer(
                    app,
                    executor,
                    ctx,
                    request,
                    request_id,
                    *step,
                    caller.as_ref().map(|caller| (caller, browser)),
                )
            });
            match race(answered, &mut deadline).await {
                First::Left(response) => response,
                First::Right(()) => runtime_failure(DEADLINE_EXCEEDED, request_id, None),
            }
        }
        // The runtime answers each sign-in provider's routes itself (area
        // 8, "Providers"; chunk A7b), with no idempotency key: a sign-in
        // is used once.
        (None, Run::Provider(at, step)) if crate::parts::SIGN_IN_PROVIDERS => {
            let answered = crate::boxed(|| {
                provider_sign_in::answer(app, executor, ctx, request, request_id, *at, *step)
            });
            match race(answered, &mut deadline).await {
                First::Left(response) => response,
                First::Right(()) => runtime_failure(DEADLINE_EXCEEDED, request_id, None),
            }
        }
        // The runtime answers an OAuth provider's endpoints itself (area
        // 8, "Acting as an OAuth provider"), with no idempotency key: a code
        // is used once.
        (None, Run::OAuth(step)) if crate::parts::OAUTH_PROVIDER => {
            let answered =
                crate::boxed(|| oauth_provider::answer(app, ctx, request, request_id, *step));
            match race(answered, &mut deadline).await {
                First::Left(response) => response,
                First::Right(()) => runtime_failure(DEADLINE_EXCEEDED, request_id, None),
            }
        }
        // The runtime answers each grant connection's routes itself (area
        // 11, "Connecting"; chunk K12), with no idempotency key: a consent
        // is used once, and disconnecting twice leaves none.
        (None, Run::Grant(at, step)) if crate::parts::GRANTS => {
            let answered = crate::boxed(|| {
                grants::answer(
                    app,
                    ctx,
                    request,
                    request_id,
                    (*at, *step),
                    (caller.as_ref(), browser),
                )
            });
            match race(answered, &mut deadline).await {
                First::Left(response) => response,
                First::Right(()) => runtime_failure(DEADLINE_EXCEEDED, request_id, None),
            }
        }
        // The runtime answers the magic-link routes itself (area 8, "Magic
        // links"), with no idempotency key: a link or a code is used once.
        (None, Run::MagicLink(step)) if crate::parts::MAGIC_LINKS => {
            let answered = crate::boxed(|| {
                magic_links::answer(app, executor, ctx, request, request_id, *step)
            });
            match race(answered, &mut deadline).await {
                First::Left(response) => response,
                First::Right(()) => runtime_failure(DEADLINE_EXCEEDED, request_id, None),
            }
        }
        // The runtime answers the data-request routes itself (area 15), with
        // no idempotency key: a link is used once, and asking twice gives
        // the same request.
        (None, Run::Privacy(step)) if crate::parts::PRIVACY => {
            let answered = crate::boxed(|| {
                privacy::answer(
                    app,
                    executor,
                    ctx,
                    request,
                    request_id,
                    *step,
                    caller.as_ref(),
                )
            });
            match race(answered, &mut deadline).await {
                First::Left(response) => response,
                First::Right(()) => runtime_failure(DEADLINE_EXCEEDED, request_id, None),
            }
        }
        // A bulk email's one-click unsubscribe (area 16, "Bulk mail"; chunk
        // L2e), with no idempotency key: asking twice keeps one row.
        (None, Run::Unsubscribe { store, key }) if crate::parts::EMAILS => {
            let answered =
                crate::boxed(|| unsubscribe::answer(ctx, request, request_id, store, *key));
            match race(answered, &mut deadline).await {
                First::Left(response) => response,
                First::Right(()) => runtime_failure(DEADLINE_EXCEEDED, request_id, None),
            }
        }
        // Each API's own OpenAPI document (area 7, "OpenAPI"), as it is.
        (None, Run::OpenApi(document)) => openapi(request, request_id, document),
        // A confirmed route's options (area 8, "Confirm one request with a
        // passkey"), with no idempotency key: each request is a new
        // challenge.
        (None, Run::Confirmation(confirmed)) if crate::parts::PASSKEYS => {
            let answered = crate::boxed(|| {
                confirmation::options(
                    app,
                    executor,
                    ctx,
                    request,
                    request_id,
                    *confirmed,
                    confirmation::person(caller.as_ref()),
                )
            });
            match race(answered, &mut deadline).await {
                First::Left(response) => response,
                First::Right(()) => runtime_failure(DEADLINE_EXCEEDED, request_id, None),
            }
        }
        // Each `client: true` flag, worked out for the caller (area 16,
        // "Flags in browsers and apps"; chunk B10).
        (None, Run::Flags { numbers, member }) => {
            ctx.set_caller(caller.clone());
            crate::boxed(|| client_flags(ctx, request, request_id, numbers, member.as_ref())).await
        }
        // A socket's `opened:` or `closed:` (area 7, "WebSockets"): its
        // action run as a message's is, with no input and no reply.
        (None, _) if route.socket && request.socket.hook() => {
            let hook = match request.socket {
                Socket::Opened => route.opened.as_ref(),
                _ => route.closed.as_ref(),
            };
            let Some(hooked) = hook.map(|hook| hook_route(route, hook)) else {
                return Response {
                    status: 204,
                    ..Response::default()
                };
            };
            let mut response = crate::boxed(|| {
                run_with_caller(
                    app,
                    executor,
                    ctx,
                    request,
                    request_id,
                    (number, &hooked),
                    (deadline, ends_at),
                    within,
                    caller,
                    scope,
                    reissued,
                )
            })
            .await;
            // An `opened:` that didn't run to the end closes the socket.
            if request.socket == Socket::Opened
                && !(200..300).contains(&response.status)
                && response.socket.is_none()
            {
                response.socket = Some(Box::new(Socketed::Closes(
                    crate::socket::Close::OPEN_FAILED,
                )));
            }
            response
        }
        // A socket's upgrade, signed in and counted, opens it (area 7,
        // "Opening the socket"): its messages run the action. One whose
        // caller may not hear its channel opens nothing (chunk WS2).
        (None, _) if route.socket && !request.socket.on_socket() => {
            let heard =
                crate::boxed(|| may_hear(app, executor, ctx, request, number, caller.as_ref()));
            let hears = match race(heard, &mut deadline).await {
                First::Left(Ok(Hearing::Hears(channel, key))) => Some((channel, key)),
                First::Left(Ok(Hearing::Nothing)) => None,
                First::Left(Ok(Hearing::Refused)) => {
                    ctx.set_caller(None);
                    return runtime_failure(NOT_HEARD, request_id, None);
                }
                First::Left(Err(())) => {
                    ctx.set_caller(None);
                    return runtime_failure(UNHEARD, request_id, None);
                }
                First::Right(()) => return runtime_failure(DEADLINE_EXCEEDED, request_id, None),
            };
            // One that hears a channel opens only while what is sent to it
            // is heard, so its client misses nothing sent once it is open.
            if hears.is_some() {
                let host = ctx.host();
                match race(host.channels_heard(), &mut deadline).await {
                    First::Left(true) => {}
                    First::Left(false) | First::Right(()) => {
                        ctx.set_caller(None);
                        let mut response = runtime_failure(NOT_LISTENING, request_id, None);
                        response
                            .headers
                            .push(("retry-after".to_string(), SOCKETS_RETRY_S.to_string()));
                        return response;
                    }
                }
            }
            let id = ctx
                .new_id()
                .map(|id| crate::uuid_text(&id))
                .unwrap_or_default();
            let mut response = upgraded(app, request, request_id, number, (id, caller));
            if let Some(Socketed::Opened(opened)) = response.socket.as_deref_mut() {
                opened.hears = hears.map(Box::new);
            }
            response
        }
        // A socket's message whose caller may no longer hear its channel
        // closes it with 1008 `not_permitted` (area 7, "Staying signed in";
        // chunk WS2); one that can't be told runs, as the minute's check
        // asks again.
        (None, _)
            if route.socket
                && request.socket == Socket::Message
                && matches!(
                    crate::boxed(|| may_hear(app, executor, ctx, request, number, caller.as_ref()))
                        .await,
                    Ok(Hearing::Refused)
                ) =>
        {
            ctx.set_caller(None);
            let mut response = runtime_failure(NOT_HEARD, request_id, None);
            response.socket = Some(Box::new(Socketed::Closes(
                crate::socket::Close::NOT_PERMITTED,
            )));
            response
        }
        // A message on a socket the client only listens on, holding
        // `data`, is answered with a failure, and the socket stays open
        // (area 7, "The messages"; chunk WS2b, Richard's decision of
        // 2026-12-24). A `{"type": "ping"}` never reaches a route.
        (None, Run::Listens) => runtime_failure(LISTENS_ONLY, request_id, None),
        (None, _) => {
            crate::boxed(|| {
                run_with_caller(
                    app,
                    executor,
                    ctx,
                    request,
                    request_id,
                    (number, route),
                    (deadline, ends_at),
                    within,
                    caller,
                    scope,
                    reissued,
                )
            })
            .await
        }
    };
    response.counted = response.counted || was_counted || ctx.caller().is_some();
    // Who reads the page this is drawn as, while the caller is known.
    if let Some(reader) = ctx.take_page() {
        response =
            crate::boxed(|| pages::read_by(app, ctx, request, request_id, reader, response)).await;
    }
    ctx.set_caller(None);
    response
}

/// What a host can't hold, or a `GET` to a socket's path that doesn't ask
/// to upgrade rightly, is answered with (area 7, "Opening the socket"):
/// 426 `upgrade_required` for a plain `GET`, with what it would ask for;
/// 400 for a handshake RFC 6455 can't read; 503 `unavailable` when the
/// host holds no more sockets. `None` once it may be signed in.
fn socket_refused(request: &Request, request_id: &str) -> Option<Response> {
    use crate::socket::Handshake;
    let mut refused = match crate::socket::handshake(request) {
        Handshake::Plain => runtime_failure(UPGRADE_REQUIRED, request_id, None),
        Handshake::Version => {
            let mut response = runtime_failure(UPGRADE_REQUIRED, request_id, None);
            response
                .headers
                .push(("sec-websocket-version".to_string(), "13".to_string()));
            response
        }
        Handshake::Unreadable => runtime_failure(HANDSHAKE_UNREADABLE, request_id, None),
        Handshake::Accept(_) => {
            return match request.socket {
                Socket::Room | Socket::Message | Socket::Opened | Socket::Closed => None,
                Socket::Full | Socket::Unheld => {
                    let mut response = runtime_failure(SOCKETS_FULL, request_id, None);
                    response
                        .headers
                        .push(("retry-after".to_string(), SOCKETS_RETRY_S.to_string()));
                    Some(response)
                }
            };
        }
    };
    if refused.status == 426 {
        refused
            .headers
            .push(("upgrade".to_string(), "websocket".to_string()));
        refused
            .headers
            .push(("connection".to_string(), "Upgrade".to_string()));
    }
    Some(refused)
}

/// A `GET` to a socket's path that doesn't ask to upgrade.
const UPGRADE_REQUIRED: (u16, &str, &str) = (
    426,
    jadpo_std::http::UPGRADE_REQUIRED,
    "This path opens a WebSocket: ask to upgrade, as RFC 6455 says.",
);

/// An upgrade RFC 6455 can't read.
const HANDSHAKE_UNREADABLE: (u16, &str, &str) = (
    400,
    "invalid_request",
    "A WebSocket upgrade sends `Connection: Upgrade` and a `Sec-WebSocket-Key` of 16 bytes in base64.",
);

/// An upgrade the host holds no room for.
const SOCKETS_FULL: (u16, &str, &str) = (
    503,
    "unavailable",
    "This server holds as many sockets as it can.",
);

/// How long a client waits before asking a full server again, in seconds.
const SOCKETS_RETRY_S: u32 = 5;

/// An upgrade, or a message, whose caller may not hear its socket's
/// channel (area 9, "Who may subscribe to a channel"; chunk WS2).
const NOT_HEARD: (u16, &str, &str) = (
    403,
    "not_permitted",
    "You may not hear this socket's channel.",
);

/// A message holding `data` on a socket the client only listens on (area
/// 7, "The messages"; chunk WS2b): answered as a `failure`, the socket
/// kept open.
const LISTENS_ONLY: (u16, &str, &str) = (
    400,
    "invalid_request",
    "This socket only listens: it takes no message but {\"type\": \"ping\"}.",
);

/// An upgrade whose server isn't hearing what is sent to channels (area 7,
/// "When the server stops hearing channels").
const NOT_LISTENING: (u16, &str, &str) = (
    503,
    "unavailable",
    "This server isn't hearing its channels; try again.",
);

/// An upgrade whose caller couldn't be asked about its channel, a store
/// that couldn't be reached.
const UNHEARD: (u16, &str, &str) = (
    503,
    "unavailable",
    "This socket's channel couldn't be checked; try again.",
);

/// What a socket hears (area 7, "What a WebSocket route holds"; chunk
/// WS2).
enum Hearing {
    /// Its channel, by domain and name, at its key, empty without one.
    Hears(String, String),
    /// Its route subscribes to nothing.
    Nothing,
    /// Its caller may not hear its channel at its key.
    Refused,
}

/// Whether the caller signed in as `caller` may hear the channel socket
/// route `number` subscribes to (area 9, "Who may subscribe to a channel";
/// chunk WS2), at the key its `subscribe:` reads from the path or the
/// caller; `Err` when it can't be told. The caller is left signed in on
/// `ctx`.
async fn may_hear(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    number: u32,
    caller: Option<&crate::Caller>,
) -> Result<Hearing, ()> {
    let Some(route) = app.table.routes.get(number as usize) else {
        return Ok(Hearing::Nothing);
    };
    let plan = executor.plan();
    let Some((subscription, channel)) = plan
        .events
        .and_then(|events| events.channels.subscription(&route.key))
    else {
        return Ok(Hearing::Nothing);
    };
    let key = match &subscription.key {
        None => None,
        Some(arg) => {
            let mut value = match &arg.root {
                ArgRoot::Param(at) => {
                    let mut reading = Reading::new(app.codecs, Vec::new());
                    placeholders(app, number, request, &mut reading)
                        .get(*at as usize)
                        .cloned()
                        .flatten()
                }
                ArgRoot::Caller => caller.map(|caller| caller.value.clone()),
                _ => None,
            }
            .unwrap_or(Value::None);
            for name in &arg.path {
                value = match &value {
                    Value::Record(record) => record.get(name).cloned().unwrap_or(Value::None),
                    _ => Value::None,
                };
            }
            Some(value)
        }
    };
    ctx.set_caller(caller.cloned());
    let to = key
        .as_ref()
        .and_then(crate::channel::key_text)
        .unwrap_or_default();
    Ok(
        match crate::channel::hears(ctx, app.json, channel, key.as_ref()).await? {
            true => Hearing::Hears(channel.name.clone(), to),
            false => Hearing::Refused,
        },
    )
}

/// A socket's upgrade, signed in and counted (area 7, "Opening the
/// socket"): its placeholders read, a query string or a body refused as
/// any route that reads neither refuses them, so a credential put in the
/// URL is never read; then 101, the socket for the host to hold.
fn upgraded(
    app: &App<'_>,
    request: &Request,
    request_id: &str,
    number: u32,
    kept: (String, Option<crate::Caller>),
) -> Response {
    let crate::socket::Handshake::Accept(accept) = crate::socket::handshake(request) else {
        return runtime_failure(HANDSHAKE_UNREADABLE, request_id, None);
    };
    let mut reading = Reading::new(app.codecs, Vec::new());
    placeholders(app, number, request, &mut reading);
    let mut problems = reading.into_problems();
    if let Some(query) = request.query.as_deref() {
        let Some(values) = query_values(query) else {
            return runtime_failure(INVALID_REQUEST, request_id, None);
        };
        problems.extend(values.into_keys().map(|key| Problem {
            field: key,
            rule: "unknown_field".to_string(),
        }));
    }
    if !request.body.iter().all(u8::is_ascii_whitespace) {
        problems.push(Problem {
            field: String::new(),
            rule: "unknown_field".to_string(),
        });
    }
    if !problems.is_empty() {
        return invalid_input(request_id, &problems);
    }
    Response {
        status: 101,
        headers: crate::socket::switching(accept),
        socket: Some(Box::new(Socketed::Opened(crate::socket::opened(
            number,
            request,
            app.table
                .routes
                .get(number as usize)
                .map_or((false, false), |route| {
                    (route.opened.is_some(), route.closed.is_some())
                }),
            kept,
        )))),
        ..Response::default()
    }
}

/// Socket route `route` as its `opened:` or `closed:`, `hook`, runs (area
/// 7, "WebSockets"): its action with its arguments, no input, nothing to
/// reply, no key and nothing to wait for; signed in and run as the route.
fn hook_route(route: &RoutePlan, hook: &jadpo_std::http::SocketHook) -> RoutePlan {
    RoutePlan {
        run: Run::Action(hook.callable),
        args: hook.args.clone(),
        input: None,
        output: None,
        status: jadpo_std::SuccessStatus::NoContent,
        settle: None,
        stream: false,
        sends: None,
        links: false,
        cache: None,
        keys: None,
        confirm: false,
        bot_check: false,
        opened: None,
        closed: None,
        ..route.clone()
    }
}

/// What a socket's `opened:` or `closed:` reads from `request`: route
/// `number`'s placeholders, which the upgrade read already, and no input.
fn hook_params(app: &App<'_>, number: u32, request: &Request) -> Read {
    let mut reading = Reading::new(app.codecs, Vec::new());
    let params = placeholders(app, number, request, &mut reading);
    let problems = reading.into_problems();
    if !problems.is_empty() {
        return Read::Problems(problems);
    }
    Read::Values {
        params,
        input: None,
    }
}

/// Route `number`'s placeholders, read from `request`'s path, each
/// decoded once and checked, what is wrong with them put in `reading`.
fn placeholders(
    app: &App<'_>,
    number: u32,
    request: &Request,
    reading: &mut Reading<'_>,
) -> Vec<Option<Value>> {
    let Some(route) = app.table.routes.get(number as usize) else {
        return Vec::new();
    };
    let entry = app.entry(number);
    let mut params = Vec::new();
    for (segment, written) in route.segments.iter().zip(trie::segments(&request.path)) {
        if let Segment::Param { name, codec } = segment {
            let written = decoded(written);
            let value = match entry.and_then(|entry| entry.params.get(params.len())) {
                Some(read) => read(reading, &written, &At::Member(&At::Top, name)),
                None => app.codecs.read_text(
                    *codec,
                    &written,
                    &Path::field(name),
                    reading.problems_mut(),
                ),
            };
            params.push(value);
        }
    }
    params
}

/// `POST /auth/exchange`'s answer (area 8, "Ways to sign in"): the token
/// the key signed in with is traded for, and when it expires. Like any
/// route that takes no input, it refuses a query string or a body.
fn exchange(request: &Request, request_id: &str, (token, expires): (String, i64)) -> Response {
    if request
        .query
        .as_deref()
        .is_some_and(|query| !query.is_empty())
        || !request.body.iter().all(u8::is_ascii_whitespace)
    {
        return invalid_input(
            request_id,
            &[Problem {
                field: String::new(),
                rule: "unknown_field".to_string(),
            }],
        );
    }
    let mut body = String::from("{\"token\":");
    write_string(&token, &mut body);
    body.push_str(",\"expires_at\":");
    // An instant, as the contract sends one (chunk 5.5w3).
    let expires = jadpo_value::Value::Instant(expires);
    match jadpo_value::standard::entry_of(&expires) {
        Some(entry) => jadpo_value::standard::json::write(entry, &expires, &mut body),
        None => body.push_str("null"),
    }
    body.push('}');
    Response {
        status: 200,
        headers: vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("cache-control".to_string(), "no-store".to_string()),
        ],
        body: body.into_bytes(),
        ..Response::default()
    }
}

/// `GET <prefix>/flags`'s answer (area 16, "Flags in browsers and apps";
/// chunk B10): a JSON object of each flag numbered in `numbers` by name,
/// a `Bool` as `true` or `false` and an enum as its variant's name, worked
/// out for the caller as an action's read is. It takes no body, and no
/// query but `tenant=<id>` (chunk B17): a flag decided by tenant is
/// answered, for that tenant, only to a caller `member` finds holding a
/// membership in it, and is left out otherwise, so a caller who isn't a
/// member is answered exactly what asking for no tenant answers, and
/// learns neither the tenant's values nor whether it exists.
async fn client_flags(
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    numbers: &[u32],
    member: Option<&jadpo_std::flags::TenantMember>,
) -> Response {
    let unknown = || {
        invalid_input(
            request_id,
            &[Problem {
                field: String::new(),
                rule: "unknown_field".to_string(),
            }],
        )
    };
    if !request.body.iter().all(u8::is_ascii_whitespace) {
        return unknown();
    }
    let Some(mut query) = query_values(request.query.as_deref().unwrap_or("")) else {
        return unknown();
    };
    let asked = query.remove("tenant");
    if !query.is_empty() || (asked.is_some() && member.is_none()) {
        return unknown();
    }
    let tenant = match asked.as_deref() {
        None => None,
        Some([one]) => match magic_links::parse_uuid(one) {
            Some(id) => Some((id, one.as_str())),
            None => {
                return invalid_input(
                    request_id,
                    &[Problem {
                        field: "tenant".to_string(),
                        rule: "type".to_string(),
                    }],
                );
            }
        },
        Some(_) => {
            return invalid_input(
                request_id,
                &[Problem {
                    field: "tenant".to_string(),
                    rule: "type".to_string(),
                }],
            );
        }
    };
    let tenant = match (tenant, member) {
        (Some((id, written)), Some(member)) if tenant_member(ctx, member, id).await => {
            Some(jadpo_value::Value::uuid(written))
        }
        _ => None,
    };
    let mut body = String::from("{");
    for &at in numbers {
        let Some((name, by_tenant)) = ctx
            .started()
            .flags()
            .flag(at)
            .map(|flag| (flag.name.clone(), flag.by_tenant))
        else {
            continue;
        };
        let value = match (by_tenant, &tenant) {
            (false, _) => ctx.flag(at),
            (true, Some(tenant)) => ctx.flag_for(at, Some(tenant)),
            (true, None) => continue,
        };
        let Some(value) = value else {
            continue;
        };
        if body.len() > 1 {
            body.push(',');
        }
        write_string(&name, &mut body);
        body.push(':');
        match value {
            jadpo_value::Value::Bool(on) => body.push_str(if on { "true" } else { "false" }),
            jadpo_value::Value::Variant(variant) => write_string(&variant.name, &mut body),
            _ => body.push_str("null"),
        }
    }
    body.push('}');
    Response {
        status: 200,
        headers: vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("cache-control".to_string(), "no-store".to_string()),
        ],
        body: body.into_bytes(),
        ..Response::default()
    }
}

/// Whether the signed-in user calling holds a membership in the tenant
/// whose `id` is `tenant`, as `member` asks it. A service, no one, and a
/// store that can't be read are no member: the tenant's flags are left
/// out, never an error that would tell a caller more.
async fn tenant_member(
    ctx: &mut Ctx<'_>,
    member: &jadpo_std::flags::TenantMember,
    tenant: [u8; 16],
) -> bool {
    if crate::flags::user_of(ctx.caller()).is_none() {
        return false;
    }
    let values: Vec<crate::SqlValue> = member
        .params
        .iter()
        .map(|param| match &param.source {
            jadpo_std::read::Source::Caller(part) => ctx.caller_param(*part),
            jadpo_std::read::Source::Stored(value)
            | jadpo_std::read::Source::StoredVariant(value) => value.clone(),
            jadpo_std::read::Source::Arg { .. } => crate::SqlValue::Uuid(tenant),
            _ => crate::SqlValue::Timestamp(ctx.now().saturating_mul(1000)),
        })
        .collect();
    // No action runs, so the statement is asked of the store alone.
    let Some(database) = ctx.beside(&member.store) else {
        return false;
    };
    let found = database.query_once(&member.sql, &values).await;
    matches!(found, Ok(rows) if !rows.is_empty())
}

/// `GET <prefix>/openapi.json`'s answer (area 7, "OpenAPI"): the API's
/// document. Like any route that takes no input, it refuses a query string
/// or a body.
fn openapi(request: &Request, request_id: &str, document: &str) -> Response {
    if request
        .query
        .as_deref()
        .is_some_and(|query| !query.is_empty())
        || !request.body.iter().all(u8::is_ascii_whitespace)
    {
        return invalid_input(
            request_id,
            &[Problem {
                field: String::new(),
                rule: "unknown_field".to_string(),
            }],
        );
    }
    Response {
        status: 200,
        headers: vec![("content-type".to_string(), "application/json".to_string())],
        body: document.as_bytes().to_vec(),
        ..Response::default()
    }
}

/// A request whose challenge token didn't pass (area 16, "Bot
/// protection").
const BOT_CHECK_FAILED: (u16, &str, &str) = (
    403,
    jadpo_std::bot_check::FAILED,
    "The request's bot check didn't pass.",
);

/// The answer to a request whose bot check doesn't let it run: 403
/// `bot_check_failed` for a token that didn't pass, 503 `unavailable` for
/// a provider that can't be reached or answered unreadably, 504 once the
/// deadline passes; `None` when it passed.
fn bot_checked<'f>(
    app: &'f App<'_>,
    executor: &'f dyn Executor,
    ctx: &'f mut Ctx<'_>,
    request: &'f Request,
    request_id: &'f str,
    deadline: &'f mut crate::LocalFuture<'_, ()>,
) -> crate::LocalFuture<'f, Option<Response>> {
    Box::pin(bot_check_run(
        app, executor, ctx, request, request_id, deadline,
    ))
}

async fn bot_check_run(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    deadline: &mut crate::LocalFuture<'_, ()>,
) -> Option<Response> {
    use crate::bot_check::Verdict;
    // A table with no plan for a checked route can't check it: refused.
    let Some(plan) = app.table.bot_check.as_ref() else {
        return Some(runtime_failure(UNAVAILABLE, request_id, None));
    };
    let token = request
        .header(jadpo_std::bot_check::HEADER)
        .map(|token| token.trim().to_string());
    let checked = crate::bot_check::check(executor, ctx, plan, token.as_deref());
    match race(checked, deadline).await {
        First::Left(Verdict::Passed) => None,
        First::Left(Verdict::Failed) => Some(runtime_failure(BOT_CHECK_FAILED, request_id, None)),
        First::Left(Verdict::Unreachable | Verdict::Refused) => {
            Some(runtime_failure(UNAVAILABLE, request_id, None))
        }
        First::Right(()) => Some(runtime_failure(DEADLINE_EXCEEDED, request_id, None)),
    }
}

/// What a route answers before or instead of running what it runs.
enum Early {
    Respond(Box<Response>),
    /// A repeat of a route that waits for its follow-on work: its answer
    /// query's arguments, as JSON, and the status kept for it (chunk 6.3).
    Answer {
        status: u16,
        args: String,
    },
}

/// The rest of a route's run, once its caller is known: `deadline` is the
/// route's timer, already running, and `within` its `settle:`'s.
#[allow(clippy::too_many_arguments)]
async fn run_with_caller(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    (number, route): (u32, &RoutePlan),
    (deadline, ends_at): (crate::LocalFuture<'_, ()>, Option<u64>),
    mut within: Option<crate::LocalFuture<'_, ()>>,
    caller: Option<crate::Caller>,
    scope: String,
    reissued: Option<identity::Reissued>,
) -> Response {
    let caller_value = caller.as_ref().map(|caller| caller.value.clone());
    ctx.set_caller(caller);
    let codecs = &app.codecs;
    let read = if request.socket.hook() {
        hook_params(app, number, request)
    } else {
        read_request(app, number, request)
    };
    let (params, input) = match read {
        Read::Refused(refusal) => return runtime_failure(refusal, request_id, None),
        Read::Problems(problems) => return invalid_input(request_id, &problems),
        Read::Values { params, input } => (params, input),
    };
    // What `jadpo test new --from` replays it with (chunk E0c).
    if ctx.watching() {
        ctx.timeline_route(&params, input.as_ref());
    }
    let mut deadline = deadline;
    // A person's confirmation with their passkey, before anything runs
    // (area 8, "Confirm one request with a passkey"); taken as given for
    // a generated test's request answered with what it forces.
    if route.confirm && !ctx.forcing() {
        // Never let through unasked: a build without passkeys has no such
        // route.
        if !crate::parts::PASSKEYS {
            return runtime_failure(INTERNAL_FAULT, request_id, None);
        }
        let person = confirmation::person(ctx.caller());
        let checked = crate::boxed(|| {
            confirmation::check(
                app,
                executor,
                ctx,
                request,
                request_id,
                route,
                person,
                (&params, input.as_ref()),
            )
        });
        match race(checked, &mut deadline).await {
            First::Left(Ok(())) => {}
            First::Left(Err(refused)) => return *refused,
            First::Right(()) => return runtime_failure(DEADLINE_EXCEEDED, request_id, None),
        }
    }
    // The call's arguments; a socket's `opened:` and `closed:` read its id
    // and how it ended from what its host wrote.
    let (socket_id, close) = if request.socket.hook() {
        crate::socket::hook_values(request)
    } else {
        (Value::None, Value::None)
    };
    let mut args = Vec::with_capacity(route.args.len());
    for arg in &route.args {
        let mut value = match &arg.root {
            ArgRoot::Param(at) => params.get(*at as usize).cloned().flatten(),
            ArgRoot::Input => input.clone(),
            ArgRoot::Caller => caller_value.clone(),
            ArgRoot::Flag(at) => ctx.flag(*at),
            ArgRoot::SocketId => Some(socket_id.clone()),
            ArgRoot::Close => Some(close.clone()),
        }
        .unwrap_or(Value::None);
        for name in &arg.path {
            value = match &value {
                Value::Record(record) => record.get(name).cloned().unwrap_or(Value::None),
                _ => Value::None,
            };
        }
        args.push(value);
    }
    // The key, on every route but a `GET`, and a socket's message's
    // `id` (area 7, "Repeats").
    let mut guard = None;
    let mut client_key = None;
    let message = request.socket == Socket::Message;
    if route.method != HttpMethod::Get || message {
        let key = match idempotency::key(request) {
            Ok(key) => key,
            Err(()) => return runtime_failure(KEY_INVALID, request_id, None),
        };
        let required = app
            .table
            .apis
            .get(route.api as usize)
            .is_some_and(|api| api.idempotency == Idempotency::Required);
        // A tool's call has no key to send: MCP gives it none (area 7,
        // "Actions as tools for agents").
        if key.is_none() && required && !app.table.is_tool(number) {
            let needed = if message { ID_REQUIRED } else { KEY_REQUIRED };
            return runtime_failure(needed, request_id, None);
        }
        match (key, &route.keys) {
            (Some(key), Some(store)) => {
                // An anonymous caller's secrets are told apart however the
                // app is set up, since every such caller shares one scope.
                let secrets = idempotency::secrets_key(ctx, scope == idempotency::ANONYMOUS);
                guard = Some(Guard {
                    store: store.clone(),
                    scope,
                    key,
                    digest: idempotency::digest(
                        codecs,
                        route,
                        &params,
                        input.as_ref(),
                        secrets.as_ref(),
                    ),
                    at: ctx.now(),
                    keep_ms: idempotency::keep_ms(ctx.late_press()),
                });
            }
            (Some(key), None) => client_key = Some((scope, key)),
            (None, _) => {}
        }
    }
    // What a provider call's key is derived from (area 12, "Keys"; chunks
    // 7.2c and 7.9a): the client's key in its caller's scope, kept or not,
    // so a retry under it sends the keys the first request sent; else the
    // request's id.
    match (&guard, client_key) {
        (Some(guard), _) => ctx.set_call_key(guard.scope.clone(), guard.key.clone()),
        (None, Some((scope, key))) => ctx.set_call_key(scope, key),
        (None, None) => ctx.set_call_key("request", request_id),
    }
    ctx.set_request_id(request_id);
    let claimed = Cell::new(false);
    // The revision the request carries, which skips what a cache kept
    // before it (area 7, "Write revisions").
    let revision = route
        .cache
        .as_ref()
        .and_then(|_| crate::caches::revision_of(request));
    // What was left for after the response before this route ran: only
    // its own action's work is waited for (chunk 6.3).
    let earlier = ctx.deferred().len();
    let mut attempt = 1;
    let began = crate::boundary::rerun_began(ctx);
    // Its client sends it again under its key after a crash `jadpo test`
    // made at a step (chunk 7.5d): claimed again.
    let mut again = false;
    // Sent again, its keyed calls take the steps they took, so each goes
    // under the key it went under.
    let steps = ctx.steps();
    // Where its calls start in the invocation's log, and whether an
    // unkeyed change among them went out before a concurrent change was
    // found at the commit: then it isn't run again, but answered
    // `outcome_unknown`, kept for its key (chunk 7.9a).
    let mark = ctx.capabilities().calls().len();
    let mut parked = false;
    loop {
        // Each run, after a concurrent change at the commit too, takes the
        // steps the first took.
        ctx.set_steps(steps);
        let first = attempt == 1 || std::mem::take(&mut again);
        // Made and boxed outside this frame ([`crate::boxed`]), as is
        // each future it awaits.
        let work = {
            let ctx = &mut *ctx;
            let (guard, claimed, args) = (&guard, &claimed, &args);
            crate::boxed(move || async move {
                if parked {
                    return Ok(Outcome::Failed(Box::new(crate::Failure {
                        frames: ctx.frames(),
                        ..crate::outcome_unknown()
                    })));
                }
                if first && let Some(guard) = &guard {
                    match idempotency::claim(ctx, guard, route.deadline_ms).await {
                        Claim::Claimed => claimed.set(true),
                        Claim::Replay(response) => return Err(Early::Respond(response)),
                        Claim::Answer { status, args } => {
                            return Err(Early::Answer { status, args });
                        }
                        Claim::Reused => {
                            return Err(Early::Respond(Box::new(runtime_failure(
                                KEY_REUSED, request_id, None,
                            ))));
                        }
                        Claim::InFlight => {
                            return Err(Early::Respond(Box::new(runtime_failure(
                                KEY_IN_FLIGHT,
                                request_id,
                                None,
                            ))));
                        }
                        Claim::Unavailable => {
                            return Err(Early::Respond(Box::new(runtime_failure(
                                UNAVAILABLE,
                                request_id,
                                None,
                            ))));
                        }
                    }
                }
                // What a `GET` runs can't write, whichever kind of thing it is
                // (area 7, "What a route runs"; chunk G2); a socket's
                // message writes, as a `POST` does.
                if route.method == HttpMethod::Get && !request.socket.on_socket() {
                    ctx.read_only();
                }
                // A generated test's request answered with a declared failure
                // or an output in place of what the route runs (area 13,
                // "Tests generated for each route").
                if let Some(forced) = ctx.take_forced() {
                    return Ok(match forced {
                        crate::Forced::Failure(failure) => Outcome::Failed(failure),
                        crate::Forced::Value(value) => Outcome::Value(value),
                    });
                }
                Ok(match &route.run {
                    Run::Action(callable) => {
                        // Its commit waits until the deadline can't interrupt it.
                        ctx.hold();
                        // Under a key it claimed, its key survives a retry: an
                        // action with several changing calls keeps a record of
                        // its steps, held by this claim (area 12, "One runner
                        // per record"; chunk 7.5b).
                        ctx.set_resumable(
                            guard
                                .as_ref()
                                .filter(|_| claimed.get())
                                .map(|guard| guard.at),
                        );
                        let ran = executor.run(ctx, *callable, args.clone()).await;
                        ctx.set_resumable(None);
                        ran
                    }
                    Run::Listing { keys, browser } => {
                        let holder = args.first().cloned().unwrap_or(Value::None);
                        let held = identity::Held::listed(*keys, *browser);
                        let listed = crate::boxed(|| {
                            identity::list(ctx, app.table.identity.as_ref(), held, &holder)
                        });
                        match listed.await {
                            Stored::Value(value) => Outcome::Value(value),
                            Stored::Failed(failure) => Outcome::Failed(failure),
                            Stored::Conflict { cause, .. } => Outcome::Failed(cause),
                            Stored::Fault(fault) => Outcome::Fault(fault),
                        }
                    }
                    // Answered once signed in, without running anything.
                    Run::Exchange
                    | Run::Passkey(_)
                    | Run::MagicLink(_)
                    | Run::Privacy(_)
                    | Run::Unsubscribe { .. }
                    | Run::Provider(..)
                    | Run::Grant(..)
                    | Run::OAuth(_)
                    | Run::OpenApi(_)
                    | Run::Confirmation(_)
                    | Run::Mcp(_)
                    | Run::McpMetadata(_)
                    | Run::Listens
                    | Run::Flags { .. } => Outcome::Fault(ctx.fault(
                        crate::FaultKind::Defect("an exchange with no key to trade".into()),
                        Frame::ENTRY,
                    )),
                    // A display read, served from its query's cache when it
                    // declares one, or from its entity's record cache when it
                    // reads one record by `id` (area 6, "Where a read comes
                    // from"; chunks Q9 and Q9b). An answer sent as raw bytes or
                    // holding a file's signed link is never kept.
                    Run::Query(plan) => match &route.cache {
                        Some(cache)
                            if crate::parts::CACHES && route.sends.is_none() && !route.links =>
                        {
                            match &cache.records {
                                // Boxed so this frame stays small: a Worker's stack
                                // holds every route's.
                                Some(records) => {
                                    crate::boxed(|| {
                                        crate::caches::records(
                                            ctx,
                                            app,
                                            (cache, records, plan),
                                            args,
                                            revision,
                                        )
                                    })
                                    .await
                                }
                                // Boxed too: what a cache keeps for `jadpo why`
                                // (chunk E0b) stays off this frame.
                                None => {
                                    crate::boxed(|| {
                                        crate::caches::read(
                                            ctx,
                                            app,
                                            route,
                                            (cache, plan),
                                            args,
                                            revision,
                                        )
                                    })
                                    .await
                                }
                            }
                        }
                        _ => {
                            let read = crate::boxed(|| {
                                crate::store(
                                    ctx,
                                    StoreOp::Read(plan),
                                    app.failures,
                                    app.json,
                                    args,
                                    Frame::ENTRY,
                                )
                            });
                            match read.await {
                                Stored::Value(value) => Outcome::Value(value),
                                Stored::Failed(failure) => Outcome::Failed(failure),
                                Stored::Conflict { cause, .. } => Outcome::Failed(cause),
                                Stored::Fault(fault) => Outcome::Fault(fault),
                            }
                        }
                    },
                })
            })
        };
        let outcome = match race(work, &mut deadline).await {
            // A body that ran past the deadline without waiting, stopped
            // by its executor or not, is answered as one that waited past it.
            First::Left(Ok(outcome)) if !ctx.out_of_time() => outcome,
            First::Left(Err(Early::Respond(response))) => return *response,
            // A repeat runs the answer query again, rather than replaying a
            // stored body, so it shows how far the work has got (area 7).
            First::Left(Err(Early::Answer { status, args })) => {
                let Some(settle) = &route.settle else {
                    return runtime_failure(INTERNAL_FAULT, request_id, None);
                };
                let Some(values) = kept_args(app, settle, &args) else {
                    return runtime_failure(INTERNAL_FAULT, request_id, None);
                };
                let answered = race(
                    crate::boxed(|| answer_query(app, ctx, settle, &values)),
                    &mut deadline,
                )
                .await;
                let First::Left(outcome) = answered else {
                    return runtime_failure(DEADLINE_EXCEEDED, request_id, None);
                };
                let mut response = answer(ctx, app, (number, route), request_id, outcome);
                if response.status == route.status.code() {
                    response.status = status;
                }
                return response;
            }
            First::Left(Ok(_)) | First::Right(()) => {
                // Whatever was running is dropped, its transaction with it,
                // and its path written as far as it went (chunk E1).
                ctx.abandon();
                path_written(executor, ctx);
                if claimed.get()
                    && let Some(guard) = &guard
                {
                    idempotency::release(ctx, guard).await;
                }
                return runtime_failure(DEADLINE_EXCEEDED, request_id, None);
            }
        };
        // A crash `jadpo test` made at a step of the action (chunk 7.5d):
        // nothing it wrote was kept, its claim lapses as a dead process's
        // would, and its client sends the request again under its key.
        if let Outcome::Fault(fault) = &outcome
            && fault.kind == crate::FaultKind::Crashed
            && claimed.get()
            && let Some(guard) = &guard
        {
            let _ = ctx.take_held();
            idempotency::release(ctx, guard).await;
            claimed.set(false);
            // Sent again, as a client's retry is, to a runner that kept
            // none of the models' answers this one had (chunk 7.9a).
            ctx.forget_reused();
            again = true;
            continue;
        }
        let held = ctx.take_held();
        // Its action has ended, so its path is written, for its failure's
        // event among the rest (area 16, "Path IDs"; chunk E1).
        path_written(executor, ctx);
        // A session the action started or ended sets its cookies once it
        // commits; such a response isn't kept for a repeat, so a retry signs
        // in again rather than getting an answer without its cookies.
        let session = held.as_ref().and_then(|held| held.session.clone());
        // Nor is one that carries an API token or a service key, which is
        // shown once and kept only as its verifier.
        let issued = held.as_ref().is_some_and(|held| held.issued);
        // Nor one that sets or clears a magic link's binding cookie, which
        // a repeat without the cookie would leave unbound (chunk 7.3b3).
        let binding = held.as_ref().and_then(|held| held.binding.clone());
        // Successes and the failures the action returns are kept for a
        // repeat; `unavailable` and faults are not, so a retry runs again.
        // Nor a model's answer streamed, which a repeat can't be given
        // again (chunk 5.5v6).
        let streamed = match &outcome {
            Outcome::Value(value) if route.stream => crate::stream::number_of(value),
            _ => None,
        };
        let storable = session.is_none()
            && !issued
            && binding.is_none()
            && !route.stream
            && match &outcome {
                Outcome::Value(_) => true,
                Outcome::Failed(failure) => failure.kind.as_deref() != Some("unavailable"),
                Outcome::Fault(_) | Outcome::Assertion(_) => false,
            };
        // A route that waits for its follow-on work answers with its
        // query once the action has committed, and keeps the query's
        // arguments for a repeat rather than a body (chunk 6.3).
        let settling = match (&route.settle, &outcome) {
            (Some(settle), Outcome::Value(result)) => Some((settle, answer_args(settle, result))),
            _ => None,
        };
        let mut response = match &settling {
            Some(_) => Response::default(),
            None => answer(ctx, app, (number, route), request_id, outcome),
        };
        let guard = guard.as_ref().filter(|_| claimed.get());
        let keep = guard.filter(|_| storable);
        let params = keep.map(|guard| match &settling {
            Some((settle, args)) => {
                idempotency::answer_params(guard, ACCEPTED, written_args(app, settle, args))
            }
            None => idempotency::store_params(guard, &response),
        });
        let then = match (keep, &params) {
            (Some(guard), Some(params)) => {
                Some((guard.store.as_str(), idempotency::STORE, params.as_slice()))
            }
            _ => None,
        };
        let committed = match held {
            Some(held) => crate::commit_held(ctx, held, then).await,
            None if then.is_some() => crate::commit_held(ctx, crate::Held::default(), then).await,
            None => Ok(()),
        };
        match committed {
            Ok(()) => {}
            // Another transaction changed what the action read, found as
            // it commits, after an unkeyed change went out: it isn't run
            // again, but answered `outcome_unknown` (chunk 7.9a).
            Err(crate::StoreError::ConcurrentChange)
                if matches!(route.run, Run::Action(_))
                    && ctx.capabilities().may_have_acted(mark) =>
            {
                parked = true;
                continue;
            }
            // Otherwise the whole action runs again, as the boundary
            // reruns one (area 6), within the same budget and deadline.
            Err(crate::StoreError::ConcurrentChange)
                if crate::boundary::may_rerun(ctx, attempt, began)
                    && matches!(route.run, Run::Action(_)) =>
            {
                attempt += 1;
                continue;
            }
            Err(_) => {
                if let Some(guard) = guard {
                    idempotency::release(ctx, guard).await;
                }
                return runtime_failure(UNAVAILABLE, request_id, None);
            }
        }
        // The action has committed: its stream is sent as it comes, ended
        // by the call's `timeout:` or the route's deadline (area 7,
        // "Streaming a model's answer"; chunk 5.5v6).
        if let Some(number) = streamed {
            match ctx.take_stream(number) {
                Some(mut events) => {
                    events.end_by(ends_at);
                    response.headers = vec![
                        (
                            "content-type".to_string(),
                            jadpo_std::ai::events::CONTENT_TYPE.to_string(),
                        ),
                        ("cache-control".to_string(), "no-store".to_string()),
                    ];
                    response.stream = Some(crate::stream::EventStream::new(events, request_id));
                }
                None => {
                    response = runtime_failure(INTERNAL_FAULT, request_id, None);
                    response.fault = Some(ctx.fault(
                        crate::FaultKind::Defect("a stream its action didn't open".into()),
                        Frame::ENTRY,
                    ));
                }
            }
        }
        if let Some((settle, args)) = &settling {
            // The work the action set off, delivered now, while the
            // request waits, until it settles or `within:` passes; what
            // is left carries on after the response.
            let work = ctx.background_mut().take_deferred_from(earlier);
            let settled = match within.as_mut() {
                Some(within) => {
                    crate::boxed(|| crate::runner::settle_within(executor, ctx, work, within)).await
                }
                None => {
                    ctx.background_mut().defer_all(work);
                    crate::runner::Settled::Unsettled
                }
            };
            let answered = crate::boxed(|| answer_query(app, ctx, settle, args)).await;
            response = answer(ctx, app, (number, route), request_id, answered);
            if response.status == route.status.code() {
                match settled {
                    crate::runner::Settled::Settled => {
                        if let Some(guard) = keep {
                            idempotency::settled(ctx, guard, route.status.code()).await;
                        }
                    }
                    crate::runner::Settled::Unsettled => response.status = ACCEPTED,
                }
            }
        }
        if let (Some(effect), Some(plan)) = (&session, &app.table.identity) {
            response.headers.extend(identity::set_cookies(plan, effect));
        }
        if let (Some(binding), Some(plan)) = (&binding, &app.table.identity) {
            response
                .headers
                .extend(magic_links::binding_header(plan, binding));
        }
        // A credential signing in reissued goes back with the response,
        // unless what ran started or ended the session it came with.
        if let (None, Some(reissued), Some(plan)) = (&session, &reissued, &app.table.identity) {
            response.headers.extend(identity::renewal(plan, reissued));
        }
        // A write's revision, which a client sends back to skip what a
        // cache kept before it (area 7, "Write revisions"; chunk Q9).
        if let Some(keep_ms) = app.table.revisions
            && route.method != HttpMethod::Get
            && matches!(route.run, Run::Action(_))
            && (200..300).contains(&response.status)
        {
            response.headers.extend(crate::caches::revision_headers(
                crate::steps::wall(ctx),
                keep_ms,
            ));
        }
        if keep.is_none()
            && let Some(guard) = guard
        {
            idempotency::release(ctx, guard).await;
        }
        return response;
    }
}

/// What a route that waits for its follow-on work answers with when the
/// work hadn't settled within `within:` (area 7).
const ACCEPTED: u16 = 202;

/// The arguments `settle`'s answer query takes from the action's
/// `result`: each a path read through it.
fn answer_args(settle: &jadpo_std::http::SettlePlan, result: &Value) -> Vec<Value> {
    settle
        .args
        .iter()
        .map(|path| {
            let mut at = result.clone();
            for name in path {
                at = match &at {
                    Value::Record(record) => record.get(name).cloned().unwrap_or(Value::None),
                    _ => Value::None,
                };
            }
            at
        })
        .collect()
}

/// `args`, the answer query's arguments, as the JSON kept with an
/// `Idempotency-Key`: an array, each written by its parameter's codec.
fn written_args(app: &App<'_>, settle: &jadpo_std::http::SettlePlan, args: &[Value]) -> String {
    let mut out = String::from("[");
    for (at, (value, codec)) in args.iter().zip(&settle.codecs).enumerate() {
        if at > 0 {
            out.push(',');
        }
        app.codecs.write(*codec, value, &mut out);
    }
    out.push(']');
    out
}

/// The answer query's arguments kept as `kept` ([`written_args`]), read
/// back by their codecs; `None` when they no longer read.
fn kept_args(
    app: &App<'_>,
    settle: &jadpo_std::http::SettlePlan,
    kept: &str,
) -> Option<Vec<Value>> {
    let (json, numbers) = jadpo_value::json::parse(kept.as_bytes())?;
    let serde_json::Value::Array(items) = json else {
        return None;
    };
    if items.len() != settle.codecs.len() {
        return None;
    }
    let mut problems = Vec::new();
    let values = items
        .iter()
        .zip(&settle.codecs)
        .map(|(item, codec)| {
            app.codecs.read(
                *codec,
                item,
                &Path::default().numbered(&numbers),
                &mut problems,
            )
        })
        .collect::<Option<Vec<_>>>()?;
    problems.is_empty().then_some(values)
}

/// Runs `settle`'s answer query with `args`, as the request's caller and
/// under the query's policy, as a `GET` running it would (chunk 6.3).
async fn answer_query(
    app: &App<'_>,
    ctx: &mut Ctx<'_>,
    settle: &jadpo_std::http::SettlePlan,
    args: &[Value],
) -> Outcome {
    let read = crate::boxed(|| {
        crate::store(
            ctx,
            StoreOp::Read(&settle.answer),
            app.failures,
            app.json,
            args,
            Frame::ENTRY,
        )
    });
    match read.await {
        Stored::Value(value) => Outcome::Value(value),
        Stored::Failed(failure) => Outcome::Failed(failure),
        Stored::Conflict { cause, .. } => Outcome::Failed(cause),
        Stored::Fault(fault) => Outcome::Fault(fault),
    }
}

/// The response `outcome` gives: the output with the route's status, or
/// the failure envelope.
fn answer(
    ctx: &Ctx<'_>,
    app: &App<'_>,
    (number, route): (u32, &RoutePlan),
    request_id: &str,
    outcome: Outcome,
) -> Response {
    if let Outcome::Failed(failure) = &outcome {
        crate::logging::rejected(ctx, failure, Some(&route.key));
    }
    let outcome = sent_as_links(ctx, route, outcome);
    match outcome {
        // Raw bytes for a body (area 7, "Sending raw bytes"; chunk G3).
        Outcome::Value(value) if route.sends.is_some() => sent_raw(route, &value, request_id),
        Outcome::Value(value) => match route.output {
            Some(codec) => {
                let mut body = String::new();
                match app.entry(number).and_then(|entry| entry.output) {
                    Some(write) => write(&app.codecs, &value, &mut body),
                    None => app.codecs.write(codec, &value, &mut body),
                }
                let mut headers =
                    vec![("content-type".to_string(), "application/json".to_string())];
                kept_for_good(route, &mut headers);
                Response {
                    status: route.status.code(),
                    headers,
                    body: body.into_bytes(),
                    ..Response::default()
                }
            }
            None => Response {
                status: route.status.code(),
                ..Response::default()
            },
        },
        // A page's cursor that isn't one of this query's is bad input in
        // the field it came in (area 6).
        Outcome::Failed(failure) if failure.key == crate::read::INVALID_CURSOR => invalid_input(
            request_id,
            &[Problem {
                field: cursor_field(route),
                rule: "format".to_string(),
            }],
        ),
        Outcome::Failed(failure) => declared_failure(app, &failure, request_id),
        Outcome::Fault(fault) => {
            let mut response = runtime_failure(INTERNAL_FAULT, request_id, None);
            response.fault = Some(fault);
            response
        }
        Outcome::Assertion(_) => runtime_failure(INTERNAL_FAULT, request_id, None),
    }
}

/// `outcome` with each `File` it would send as its signed link (area 16,
/// "Downloading"), or a fault if a file's store signs none: never the
/// store and key it is kept under.
fn sent_as_links(ctx: &Ctx<'_>, route: &RoutePlan, outcome: Outcome) -> Outcome {
    let linker = downloads::Linker::new(ctx);
    let unsigned = || {
        Outcome::Fault(Box::new(Fault {
            kind: crate::FaultKind::Defect("a file whose store signs no links".to_string()),
            frames: ctx.frames(),
        }))
    };
    match outcome {
        Outcome::Value(value) if route.links => match linker.linked(&value) {
            Some(linked) => Outcome::Value(linked),
            None => unsigned(),
        },
        Outcome::Failed(mut failure) => {
            for (_, value) in &mut failure.client {
                match linker.linked(value) {
                    Some(linked) => *value = linked,
                    None => return unsigned(),
                }
            }
            Outcome::Failed(failure)
        }
        other => other,
    }
}

/// `cache: immutable`'s header, on a success only, so a failure is never
/// kept (area 7, "Answers that never change"; chunk G3).
fn kept_for_good(route: &RoutePlan, headers: &mut Vec<(String, String)>) {
    if route.immutable {
        headers.push((
            "cache-control".to_string(),
            jadpo_std::http::CACHE_IMMUTABLE.to_string(),
        ));
    }
}

/// The headers of a body of `length` raw bytes: its media type, its length,
/// which a `HEAD` keeps though it sends no body, and no sniffing, so a
/// browser takes it as what it says it is.
pub(crate) fn raw_headers(media_type: &str, length: usize) -> Vec<(String, String)> {
    vec![
        ("content-type".to_string(), media_type.to_string()),
        ("content-length".to_string(), length.to_string()),
        ("x-content-type-options".to_string(), "nosniff".to_string()),
    ]
}

/// A `sends:` route's success: the field its `sends:` names, raw.
fn sent_raw(route: &RoutePlan, value: &Value, request_id: &str) -> Response {
    let field = route.sends.as_ref().and_then(|sends| {
        let Value::Record(record) = value else {
            return None;
        };
        match record.get(&sends.field) {
            Some(Value::Bytes(body)) => Some((sends, body)),
            _ => None,
        }
    });
    let Some((sends, body)) = field else {
        // The checker proved it is one `Bytes` field.
        return runtime_failure(INTERNAL_FAULT, request_id, None);
    };
    let mut headers = raw_headers(&sends.media_type, body.len());
    kept_for_good(route, &mut headers);
    Response {
        status: route.status.code(),
        headers,
        body: body.to_vec(),
        ..Response::default()
    }
}

/// The field a route's page cursor comes in, by its path in the input
/// (`after`, `filter.after`) or the placeholder's name; empty when it
/// doesn't come straight from the request.
fn cursor_field(route: &RoutePlan) -> String {
    let Run::Query(plan) = &route.run else {
        return String::new();
    };
    let Some(jadpo_std::read::Source::Arg { index, path }) =
        plan.page.as_ref().map(|page| &page.after)
    else {
        return String::new();
    };
    let Some(arg) = route.args.get(*index as usize) else {
        return String::new();
    };
    let mut parts: Vec<String> = match &arg.root {
        ArgRoot::Input => Vec::new(),
        ArgRoot::Param(at) => route
            .segments
            .iter()
            .filter_map(|segment| match segment {
                Segment::Param { name, .. } => Some(name.clone()),
                Segment::Fixed(_) => None,
            })
            .nth(*at as usize)
            .into_iter()
            .collect(),
        ArgRoot::Caller | ArgRoot::Flag(_) | ArgRoot::SocketId | ArgRoot::Close => {
            return String::new();
        }
    };
    parts.extend(arg.path.iter().cloned());
    parts.extend(path.iter().cloned());
    parts.join(".")
}

/// The names of an input's fields whose type is a list or a set, which
/// the query string gives as a repeated key.
/// Header `text` as the JSON input codec `codec`'s field `field` reads in
/// a body: an `Int` written as a number as Jadpo writes it, so a header,
/// which is text, reads among a body's members as the typed entry reads
/// it; anything else its text.
fn header_json(app: &App<'_>, codec: CodecId, field: &str, text: &str) -> serde_json::Value {
    let as_text = || serde_json::Value::String(text.to_string());
    let Some(Codec::Object { shape, fields, .. }) = app.codecs.codecs.get(codec.0 as usize) else {
        return as_text();
    };
    let Some(shape) = app.codecs.shapes.get(shape.0 as usize) else {
        return as_text();
    };
    let Some(mut id) = (0..fields.len())
        .find(|slot| shape.field(*slot).is_some_and(|(name, _)| name == field))
        .and_then(|slot| fields.get(slot).copied())
    else {
        return as_text();
    };
    if let Some(Codec::Nullable(inner)) = app.codecs.codecs.get(id.0 as usize) {
        id = *inner;
    }
    match app.codecs.codecs.get(id.0 as usize) {
        Some(Codec::Scalar {
            builtin,
            validator,
            int_as_number: true,
        }) if builtin.representation() == jadpo_std::Builtin::Int => {
            match app.codecs.text_scalar(*builtin, *validator, text) {
                Ok(Value::Int(n)) => serde_json::Value::from(n),
                _ => as_text(),
            }
        }
        _ => as_text(),
    }
}

fn list_fields(app: &App<'_>, codec: CodecId) -> Vec<String> {
    let Some(Codec::Object { shape, fields, .. }) = app.codecs.codecs.get(codec.0 as usize) else {
        return Vec::new();
    };
    let Some(shape) = app.codecs.shapes.get(shape.0 as usize) else {
        return Vec::new();
    };
    fields
        .iter()
        .enumerate()
        .filter(|(_, codec)| {
            let mut id = **codec;
            if let Some(Codec::Nullable(inner)) = app.codecs.codecs.get(id.0 as usize) {
                id = *inner;
            }
            matches!(
                app.codecs.codecs.get(id.0 as usize),
                Some(Codec::List { .. } | Codec::Set { .. })
            )
        })
        .filter_map(|(slot, _)| shape.field(slot).map(|(name, _)| name.to_string()))
        .collect()
}

/// The envelope (area 4): `code`, `message`, `request_id` and, when given,
/// `details`, already written as JSON.
pub(crate) fn envelope(
    code: &str,
    message: &str,
    request_id: &str,
    details: Option<&str>,
) -> Vec<u8> {
    let mut out = String::from("{\"error\":{\"code\":");
    write_string(code, &mut out);
    out.push_str(",\"message\":");
    write_string(message, &mut out);
    out.push_str(",\"request_id\":");
    write_string(request_id, &mut out);
    if let Some(details) = details {
        out.push_str(",\"details\":");
        out.push_str(details);
    }
    out.push_str("}}");
    out.into_bytes()
}

fn json_response(status: u16, code: &str, body: Vec<u8>) -> Response {
    Response {
        status,
        headers: vec![("content-type".to_string(), "application/json".to_string())],
        body,
        code: Some(code.to_string()),
        route: None,
        fault: None,
        counted: false,
        client: None,
        deferred: Vec::new(),
        calls: Vec::new(),
        steps: Vec::new(),
        spans: crate::spans::Spans::default(),
        refused: None,
        stream: None,
        trace: None,
        outside: None,
        recorded: crate::telemetry::Recorded::default(),
        socket: None,
    }
}

pub(crate) fn runtime_failure(
    (status, code, message): (u16, &str, &str),
    request_id: &str,
    details: Option<&str>,
) -> Response {
    json_response(status, code, envelope(code, message, request_id, details))
}

/// 422 `invalid_input`, each problem as `{ field, rule }`.
pub(crate) fn invalid_input(request_id: &str, problems: &[Problem]) -> Response {
    let mut details = String::from("{\"problems\":[");
    for (at, problem) in problems.iter().enumerate() {
        if at > 0 {
            details.push(',');
        }
        details.push_str("{\"field\":");
        write_string(&problem.field, &mut details);
        details.push_str(",\"rule\":");
        write_string(&problem.rule, &mut details);
        details.push('}');
    }
    details.push_str("]}");
    runtime_failure(INVALID_INPUT, request_id, Some(&details))
}

/// A failure the program raised, in the envelope with its client fields
/// and the status its kind sets.
pub(crate) fn declared_failure(app: &App<'_>, failure: &Failure, request_id: &str) -> Response {
    let status = failure.status.unwrap_or(500);
    let message = failure
        .message
        .clone()
        .unwrap_or_else(|| kind_message(failure.kind.as_deref()).to_string());
    let details = app.table.failure(&failure.key).and_then(|codec| {
        if codec.client.is_empty() {
            return None;
        }
        let mut out = String::from("{");
        let mut first = true;
        for (name, id) in &codec.client {
            let Some((_, value)) = failure.client.iter().find(|(field, _)| field == name) else {
                continue;
            };
            if !first {
                out.push(',');
            }
            first = false;
            write_string(name, &mut out);
            out.push(':');
            app.codecs.write(*id, value, &mut out);
        }
        out.push('}');
        Some(out)
    });
    let mut response = json_response(
        status,
        &failure.code,
        envelope(&failure.code, &message, request_id, details.as_deref()),
    );
    // A built-in failure that says when to try again: `rate_limited` or
    // `sign_in_codes_disabled` from magic links' operations (chunk 7.3b3).
    if let Some(seconds) = failure.retry_after {
        let seconds = seconds.max(1);
        response
            .headers
            .push(("retry-after".to_string(), seconds.to_string()));
        if let Some(limit) = failure.rate_limit {
            limit_headers(&mut response, seconds.unsigned_abs(), limit);
        }
    }
    response
}

// --- identity operations -------------------------------------------------------

/// `sessions.start(user_id)`, `sessions.end()`, an API token's or a service
/// key's operation, magic links' or a test's passkeys', called with `args`
/// at site `at` (area 8): the one entry point both executors call (chunk
/// 8.1h), which keeps, lists or deletes what it names in the running
/// action's transaction. A store's refusal is the failure it raised, never
/// a `conflict:` arm, which none of them has.
pub async fn session(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    op: jadpo_std::http::SessionOp,
    args: &[Value],
    at: u32,
) -> Stored {
    use jadpo_std::http::SessionOp;
    let plan = executor
        .plan()
        .routes
        .and_then(|routes| routes.identity.as_ref());
    // A token narrowed to its scopes never starts a session or issues an
    // API token, which would carry the person's whole authority: scopes
    // only ever take away (area 9, "Scopes"; chunk N2).
    // Nor does it approve a client's request or register a client, either
    // of which gives authority (area 8, "Acting as an OAuth provider").
    if matches!(
        op,
        SessionOp::Start
            | SessionOp::IssueToken
            | SessionOp::OAuthApprove
            | SessionOp::RegisterClient
            | SessionOp::RegisterServiceClient
    ) && ctx.narrowed().is_some()
    {
        return Stored::Failed(ctx.fail(crate::read::not_permitted(), at));
    }
    let stored = match (op, args) {
        // Magic links' operations, for the application's own routes (area
        // 8, "Writing the routes yourself"; chunk 7.3b3), through the code
        // the generated routes use.
        (SessionOp::MagicLinkRequest, _) if crate::parts::MAGIC_LINKS => {
            crate::boxed(|| magic_links::request(executor, ctx, plan, args, at)).await
        }
        // `privacy`'s operations (area 15), boxed so this frame stays small.
        (SessionOp::PrivacyRequest, _) if crate::parts::PRIVACY => {
            crate::boxed(|| privacy::request_op(executor, ctx, plan, args, at)).await
        }
        (SessionOp::PrivacyConfirm, _) if crate::parts::PRIVACY => {
            crate::boxed(|| privacy::confirm_op(executor, ctx, plan, args, at)).await
        }
        (SessionOp::PrivacyCancel, _) if crate::parts::PRIVACY => {
            crate::boxed(|| privacy::cancel_op(ctx, plan, args, at)).await
        }
        (SessionOp::PrivacyDownload, _) if crate::parts::PRIVACY => {
            crate::boxed(|| privacy::download_op(executor, ctx, args, at)).await
        }
        (SessionOp::PrivacyCreateRequest, _) if crate::parts::PRIVACY => {
            crate::boxed(|| privacy::create_request_op(executor, ctx, plan, args, at)).await
        }
        (SessionOp::MagicLinkRedeem, _) if crate::parts::MAGIC_LINKS => {
            crate::boxed(|| magic_links::redeem(executor, ctx, plan, args, at)).await
        }
        (SessionOp::MagicLinkRedeemCode, _) if crate::parts::MAGIC_LINKS => {
            crate::boxed(|| magic_links::redeem_code(executor, ctx, plan, args, at)).await
        }
        // `test_passkeys`, which only a route test calls (chunk 5.5z2),
        // through the generated passkey routes.
        (SessionOp::TestPasskeyRegister, _) if crate::parts::PASSKEYS => {
            crate::boxed(|| async {
                test_passkeys::register(&executor.app(), executor, ctx, args, at).await
            })
            .await
        }
        (SessionOp::TestPasskeySignIn, _) if crate::parts::PASSKEYS => {
            crate::boxed(|| async {
                test_passkeys::sign_in(&executor.app(), executor, ctx, args, at).await
            })
            .await
        }
        (SessionOp::TestPasskeyConfirm, _) if crate::parts::PASSKEYS => {
            test_passkeys::confirm(ctx, args, at)
        }
        // `test_providers`, which only a route test calls (chunk A7b),
        // through a provider's routes with the local issuer as the
        // provider.
        #[cfg(feature = "testing")]
        (SessionOp::TestProviderSignIn, _) => {
            test_providers::sign_in(&executor.app(), executor, ctx, args, at).await
        }
        // A deployable holds no local issuer, so signs no test in.
        #[cfg(not(feature = "testing"))]
        (SessionOp::TestProviderSignIn, _) => crate::Stored::Fault(ctx.fault(
            crate::FaultKind::Defect(
                "`test_providers.sign_in` outside a test: only a test has a local issuer".into(),
            ),
            at,
        )),
        // Acting as an OAuth provider (area 8, "Acting as an OAuth
        // provider"), boxed so this frame stays small.
        (SessionOp::OAuthRequest, _) if crate::parts::OAUTH_PROVIDER => {
            crate::boxed(|| oauth_provider::request_op(ctx, plan, args, at)).await
        }
        (SessionOp::OAuthApprove, _) if crate::parts::OAUTH_PROVIDER => {
            crate::boxed(|| oauth_provider::approve(ctx, plan, args, at)).await
        }
        (SessionOp::OAuthDeny, _) if crate::parts::OAUTH_PROVIDER => {
            crate::boxed(|| oauth_provider::deny(ctx, plan, args, at)).await
        }
        (SessionOp::RegisterClient | SessionOp::RegisterServiceClient, _)
            if crate::parts::OAUTH_PROVIDER =>
        {
            crate::boxed(|| oauth_provider::register(ctx, plan, args, at)).await
        }
        (SessionOp::Clients, []) if crate::parts::OAUTH_PROVIDER => {
            crate::boxed(|| oauth_provider::clients(ctx, plan, at)).await
        }
        (SessionOp::RevokeClient, _) if crate::parts::OAUTH_PROVIDER => {
            crate::boxed(|| oauth_provider::revoke(ctx, plan, args, at)).await
        }
        (SessionOp::Start, [user]) => identity::start(ctx, plan, user, at).await,
        (SessionOp::End, []) => identity::end(ctx, plan, at).await,
        (SessionOp::IssueToken, [user]) => identity::issue_token(ctx, plan, user, None, at).await,
        (SessionOp::IssueToken, [user, scopes]) => {
            identity::issue_token(ctx, plan, user, Some(scopes), at).await
        }
        (SessionOp::IssueKey, [service, expires_at]) => {
            identity::issue_key(ctx, plan, service, expires_at, at).await
        }
        (SessionOp::Tokens | SessionOp::BrowserSessions | SessionOp::Keys, [holder]) => {
            identity::issued(ctx, plan, identity::Held::of(op), holder, at).await
        }
        (SessionOp::RevokeToken | SessionOp::RevokeBrowserSession | SessionOp::RevokeKey, [id]) => {
            identity::revoke(ctx, plan, identity::Held::of(op), id, at).await
        }
        // A webhooks entity's addresses are reached through [`webhooks`],
        // which names the entity.
        _ => {
            return Stored::Fault(ctx.fault(
                crate::FaultKind::Defect(format!(
                    "`{}` called with the wrong arguments",
                    op.name()
                )),
                at,
            ));
        }
    };
    match stored {
        Stored::Conflict { cause, .. } => Stored::Failed(cause),
        stored => stored,
    }
}

/// `<Entity>.register_webhook(id, url)`, `<Entity>.webhooks(id)` or
/// `<Entity>.remove_webhook(webhook_id)` on `entity`, called with `args` at
/// site `at` (area 16, "Outgoing webhooks"; chunks C1b and C1c): the one
/// entry point both executors call, which keeps, lists or deletes the
/// addresses of `entity`'s records alone, in the running action's
/// transaction. Boxed so a caller's frame stays small.
pub async fn webhooks(
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    entity: &str,
    op: jadpo_std::http::SessionOp,
    args: &[Value],
    at: u32,
) -> Stored {
    use jadpo_std::http::SessionOp;
    let stored = match (op, args) {
        (SessionOp::RegisterWebhook, _) => {
            Box::pin(crate::outgoing::register(executor, ctx, entity, args, at)).await
        }
        (SessionOp::Webhooks, [holder]) => {
            Box::pin(crate::outgoing::listed(executor, ctx, entity, holder, at)).await
        }
        (SessionOp::RemoveWebhook, [id]) => {
            Box::pin(crate::outgoing::remove(executor, ctx, entity, id, at)).await
        }
        _ => {
            return Stored::Fault(ctx.fault(
                crate::FaultKind::Defect(format!(
                    "`{entity}.{}` called with the wrong arguments",
                    op.name()
                )),
                at,
            ));
        }
    };
    match stored {
        Stored::Conflict { cause, .. } => Stored::Failed(cause),
        stored => stored,
    }
}

/// A caller made from its record, `record`, in a test, fixture or seed
/// (`Principal.user(user)`, area 8, question 10), as the program's sign-in
/// plan makes one of `kind`: both executors make it here. `None` when the
/// value isn't such a record, which the checker rules out.
pub fn caller_from(
    executor: &dyn Executor,
    kind: jadpo_std::http::PrincipalKind,
    record: &Value,
) -> Option<Value> {
    let plan = executor
        .plan()
        .routes
        .and_then(|routes| routes.identity.as_ref())?
        .principal(kind)?;
    identity::caller_from_record(plan, kind, record)
}

// --- route tests ---------------------------------------------------------------

/// A route test's request's values as its site gives them: the route's
/// placeholders and input, then, as the site says, the `Idempotency-Key`
/// it sends, the caller it signs in as (`as:`), and how that caller
/// signed in (`sign_in:` and `strength:`; chunk A10).
#[derive(Debug)]
pub struct RequestValues<'a> {
    pub args: &'a [Value],
    pub key: Option<&'a Value>,
    pub caller: Option<&'a Value>,
    /// By magic link with one factor unless the request says otherwise.
    pub by: identity::SignedInBy,
    /// `scopes:`: the scope-tokens the user's external token carries
    /// (area 9, "Scopes"; chunk N2); given, the user signs in with an
    /// external token, narrowed to them.
    pub scopes: Option<Vec<String>>,
}

impl<'a> RequestValues<'a> {
    /// `values` split as `[keyed, signed, way, strong, scoped]` say: each
    /// flag set has its value, from the last back.
    pub fn split(values: &'a [Value], [keyed, signed, way, strong, scoped]: [bool; 5]) -> Self {
        let mut rest = values;
        let mut last = |given: bool| -> Option<&'a Value> {
            if !given {
                return None;
            }
            let (value, before) = rest.split_last()?;
            rest = before;
            Some(value)
        };
        // The scope-tokens, joined by spaces as the checker gave them.
        let scopes = last(scoped).map(|value| match value {
            Value::Text(text) => text
                .split(' ')
                .filter(|token| !token.is_empty())
                .map(str::to_string)
                .collect(),
            _ => Vec::new(),
        });
        let strength = last(strong);
        let sign_in = last(way);
        let caller = last(signed);
        let key = last(keyed);
        let name = |value: Option<&Value>| match value {
            Some(Value::Variant(variant)) => Some(variant.name.to_string()),
            _ => None,
        };
        let by = identity::SignedInBy {
            method: Some(
                name(sign_in)
                    .unwrap_or_else(|| jadpo_std::SignInMethod::MagicLink.name().to_string()),
            ),
            multi_factor: name(strength).as_deref()
                == Some(jadpo_std::AuthenticationStrength::MultiFactor.name()),
            scopes: None,
        };
        RequestValues {
            args: rest,
            key,
            caller,
            by,
            scopes,
        }
    }
}

/// A route test's request (area 13: "through the real generated boundary
/// without a network"), answered by the HTTP component in the test's own
/// context and read back as a `Response` value: route `route`'s request
/// built from `args` ([`test_request`]), with `key` as its
/// `Idempotency-Key` and signed in as `caller` when given. The fault
/// behind a 500 ends the test with that fault, as one anywhere else in it
/// would: a 500 is never what a test means to check.
pub async fn route_test(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    route: u32,
    sent: RequestValues<'_>,
) -> Result<Value, Box<Fault>> {
    // A `socket { }` (area 7, "Sockets in a route test").
    if app
        .table
        .routes
        .get(route as usize)
        .is_some_and(|plan| plan.socket)
    {
        return socket_test(app, executor, ctx, route, sent).await;
    }
    let RequestValues {
        args,
        key,
        caller,
        by,
        scopes,
    } = sent;
    let Some(mut request) =
        test_request(ctx, app, route, args, key, caller, &by, scopes.as_deref()).await?
    else {
        return Ok(Value::None);
    };
    // A route with `confirm:`, confirmed with the test passkey
    // `test_passkeys.confirm` gave (area 8; chunk R1).
    if app
        .table
        .routes
        .get(route as usize)
        .is_some_and(|plan| plan.confirm)
        && let Some(confirming) = ctx.take_confirming()
    {
        test_passkeys::confirming(app, executor, ctx, route, &mut request, confirming).await?;
    }
    let id = request_id(ctx, u64::from(ctx.actions()));
    let mut response = handle(app, executor, ctx, &request, &id).await;
    if let Some(fault) = response.fault.take() {
        return Err(fault);
    }
    // A streaming route's events, read to the last as a client reads
    // them (area 7, "Streaming a model's answer"; chunk 5.5v6).
    let mut events = Vec::new();
    if let Some(stream) = response.stream.take() {
        while let Some(event) = stream.next_on(Some(ctx.host())).await {
            events.push(event);
        }
    }
    let value = response_value(app, route, &response, &events);
    // The body as sent, not only the typed value read back from it: a
    // member sent in another form than its type writes ends the test
    // (area 13, "Route tests").
    if let Some(problem) = unwritten_body(app, route, &response, &value) {
        return Err(Box::new(Fault {
            kind: crate::FaultKind::Defect(problem),
            frames: ctx.frames(),
        }));
    }
    Ok(value)
}

/// The type a route test's `socket { }` gives (area 7, "Sockets in a
/// route test").
pub const TEST_SOCKET: &str = "TestSocket";

/// `socket { path: }` in a route test (area 7, "Sockets in a route test";
/// chunk WS1): route `route`'s upgrade, sent as the test's caller as a
/// client sends it, answered as any request is. It gives a `TestSocket`:
/// the request each message is sent as once it opened, or, refused, the
/// `Response` it was refused with, which each of its messages gets.
pub async fn socket_test(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    route: u32,
    sent: RequestValues<'_>,
) -> Result<Value, Box<Fault>> {
    let RequestValues {
        args,
        caller,
        by,
        scopes,
        ..
    } = sent;
    let Some(mut request) =
        test_request(ctx, app, route, args, None, caller, &by, scopes.as_deref()).await?
    else {
        return Ok(Value::None);
    };
    let key = ctx
        .new_id()
        .map(|id| jadpo_value::encoding::to_base64(&id))
        .unwrap_or_else(|| "dGhlIHNhbXBsZSBub25jZQ==".to_string());
    request.headers.extend([
        ("upgrade".to_string(), "websocket".to_string()),
        ("connection".to_string(), "Upgrade".to_string()),
        ("sec-websocket-version".to_string(), "13".to_string()),
        ("sec-websocket-key".to_string(), key),
    ]);
    request.socket = Socket::Room;
    let id = request_id(ctx, u64::from(ctx.actions()));
    let mut response = handle(app, executor, ctx, &request, &id).await;
    if let Some(fault) = response.fault.take() {
        return Err(fault);
    }
    // Opening it runs its `opened:`, which closes it when it fails, so
    // each message gets that failure.
    if let Some(Socketed::Opened(opened)) = response.socket.as_deref()
        && opened.on_open
    {
        let hook = crate::socket::hook_request(opened, None);
        let caller = opened.caller.0.clone().map(|caller| *caller);
        let mut ran = test_hook(app, executor, ctx, &hook, caller).await;
        if let Some(fault) = ran.fault.take() {
            return Err(fault);
        }
        if let Some(Socketed::Closes(_)) = ran.socket.as_deref() {
            let fields = vec![
                ("route".into(), Value::Int(i64::from(route))),
                ("refused".into(), response_value(app, route, &ran, &[])),
            ];
            return Ok(Value::record(TEST_SOCKET, fields));
        }
    }
    if let Some(Socketed::Opened(opened)) = response.socket.as_deref() {
        ctx.keep_test_socket(
            opened.id.clone(),
            opened.caller.clone(),
            opened.hears.as_deref().cloned(),
        );
    }
    let fields = match response.socket.as_deref() {
        Some(Socketed::Opened(opened)) => vec![
            ("route".into(), Value::Int(i64::from(opened.route))),
            ("id".into(), Value::text(&opened.id)),
            ("path".into(), Value::text(&opened.request.path)),
            (
                "headers".into(),
                Value::list(
                    opened
                        .request
                        .headers
                        .iter()
                        .map(|(name, value)| {
                            Value::list(vec![Value::text(name), Value::text(value)])
                        })
                        .collect(),
                ),
            ),
            (
                "address".into(),
                Value::text(opened.request.address.as_deref().unwrap_or("")),
            ),
            ("refused".into(), Value::None),
        ],
        _ => vec![
            ("route".into(), Value::Int(i64::from(route))),
            ("refused".into(), response_value(app, route, &response, &[])),
        ],
    };
    Ok(Value::record(TEST_SOCKET, fields))
}

/// `.send(message)` on a route test's `socket`: one message, with a fresh
/// `id` from the test's seed, answered as a socket's message is, its
/// credential looked up again. It gives what came back as a `Response`:
/// a reply's status, 200 or for `Unit` 204, and its output; a failure's
/// status and code; and, for a caller no longer signed in or let in,
/// whom the socket closes on, the refusal a request gets. A socket the
/// upgrade refused gives that refusal.
pub async fn socket_send(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    socket: &Value,
    message: &Value,
) -> Result<Value, Box<Fault>> {
    let Value::Record(record) = socket else {
        return Ok(Value::None);
    };
    if let Some(refused) = record
        .get("refused")
        .filter(|value| !matches!(value, Value::None))
    {
        return Ok(refused.clone());
    }
    let Some(opened) = test_opened(app, socket) else {
        return Ok(Value::None);
    };
    let route = opened.route;
    let Some(plan) = app.table.routes.get(route as usize) else {
        return Ok(Value::None);
    };
    let mut data = String::new();
    if let Some(input) = &plan.input {
        app.codecs.write(input.codec, message, &mut data);
    }
    let key = ctx.new_id().map(|id| crate::uuid_text(&id));
    let request = crate::socket::request(&opened, key.as_deref(), &data);
    let id = request_id(ctx, u64::from(ctx.actions()));
    let mut response = handle(app, executor, ctx, &request, &id).await;
    if let Some(fault) = response.fault.take() {
        return Err(fault);
    }
    // A message that closed the socket ends what it hears (chunk WS2).
    if let Some(Socketed::Closes(_)) = response.socket.as_deref() {
        ctx.close_test_socket(&opened.id);
    }
    let value = response_value(app, route, &response, &[]);
    if let Some(problem) = unwritten_body(app, route, &response, &value) {
        return Err(Box::new(Fault {
            kind: crate::FaultKind::Defect(problem),
            frames: ctx.frames(),
        }));
    }
    Ok(value)
}

/// `.close()` on a route test's `socket`: closed as its client would close
/// it, with 1000 and no reason, and its route's `closed:` run as the
/// caller it was opened as. Nothing for a socket that never opened.
pub async fn socket_close(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    socket: &Value,
) -> Result<Value, Box<Fault>> {
    let Some(opened) = test_opened(app, socket) else {
        return Ok(Value::Unit);
    };
    ctx.close_test_socket(&opened.id);
    if !opened.on_close {
        return Ok(Value::Unit);
    }
    let ended = crate::socket::Ended {
        code: 1000,
        reason: String::new(),
    };
    let hook = crate::socket::hook_request(&opened, Some(&ended));
    let caller = ctx.test_socket(&opened.id).0.map(|caller| *caller);
    let mut ran = test_hook(app, executor, ctx, &hook, caller).await;
    if let Some(fault) = ran.fault.take() {
        return Err(fault);
    }
    Ok(Value::Unit)
}

/// The socket a route test's `socket` value holds, as its messages are
/// sent on it; `None` for one its upgrade or `opened:` refused.
fn test_opened(app: &App<'_>, socket: &Value) -> Option<crate::socket::Opened> {
    let Value::Record(record) = socket else {
        return None;
    };
    if record
        .get("refused")
        .is_some_and(|value| !matches!(value, Value::None))
    {
        return None;
    }
    let route = match record.get("route") {
        Some(Value::Int(route)) => u32::try_from(*route).ok()?,
        _ => return None,
    };
    let plan = app.table.routes.get(route as usize)?;
    let text = |name: &str| match record.get(name) {
        Some(Value::Text(text)) => text.to_string(),
        _ => String::new(),
    };
    let headers = match record.get("headers") {
        Some(Value::List(pairs)) => pairs
            .iter()
            .filter_map(|pair| match pair {
                Value::List(both) => match &both[..] {
                    [Value::Text(name), Value::Text(value)] => {
                        Some((name.to_string(), value.to_string()))
                    }
                    _ => None,
                },
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    let address = text("address");
    Some(crate::socket::Opened {
        route,
        request: Request {
            method: "GET".to_string(),
            path: text("path"),
            headers,
            address: (!address.is_empty()).then_some(address),
            socket: Socket::Message,
            ..Request::default()
        },
        on_open: plan.opened.is_some(),
        on_close: plan.closed.is_some(),
        id: text("id"),
        caller: crate::socket::Kept::default(),
        hears: None,
    })
}

/// What is wrong with a successful answer's body, when it isn't the JSON
/// its route's output type writes for the value read back from it: the
/// first member that differs, by its path, with what was sent and what
/// the type writes. `None` for a route that sends no JSON output, and for
/// one whose body is that JSON, whatever order its members come in.
fn unwritten_body(app: &App<'_>, route: u32, response: &Response, value: &Value) -> Option<String> {
    let plan = app.table.routes.get(route as usize)?;
    let codec = plan.output?;
    if plan.stream || plan.sends.is_some() || !(200..300).contains(&response.status) {
        return None;
    }
    let sent: serde_json::Value = serde_json::from_slice(&response.body).ok()?;
    let output = match value {
        Value::Record(record) => record.get("output")?,
        _ => return None,
    };
    let mut written = String::new();
    app.codecs.write(codec, output, &mut written);
    let wanted: serde_json::Value = serde_json::from_str(&written).ok()?;
    let mut at = Vec::new();
    let (was, is) = first_difference(&sent, &wanted, &mut at)?;
    let place = if at.is_empty() {
        "the body".to_string()
    } else {
        format!("`{}`", at.join("."))
    };
    Some(format!(
        "the route sent {place} as `{was}`, where its output's type writes `{is}`"
    ))
}

/// The first place `sent` and `wanted` differ, with each side there; its
/// path from the top is left in `at`.
fn first_difference(
    sent: &serde_json::Value,
    wanted: &serde_json::Value,
    at: &mut Vec<String>,
) -> Option<(String, String)> {
    use serde_json::Value as J;
    match (sent, wanted) {
        (J::Object(sent), J::Object(wanted)) => {
            for (name, value) in wanted {
                at.push(name.clone());
                let found = match sent.get(name) {
                    Some(was) => first_difference(was, value, at),
                    None => Some(("nothing".to_string(), value.to_string())),
                };
                if found.is_some() {
                    return found;
                }
                at.pop();
            }
            for (name, value) in sent {
                if !wanted.contains_key(name) {
                    at.push(name.clone());
                    return Some((value.to_string(), "nothing".to_string()));
                }
            }
            None
        }
        (J::Array(sent), J::Array(wanted)) if sent.len() == wanted.len() => {
            for (place, (was, is)) in sent.iter().zip(wanted).enumerate() {
                at.push(place.to_string());
                let found = first_difference(was, is, at);
                if found.is_some() {
                    return found;
                }
                at.pop();
            }
            None
        }
        _ if sent == wanted => None,
        _ => Some((sent.to_string(), wanted.to_string())),
    }
}

/// The request a route test sends: route `route`'s method and path, its
/// placeholders written from `args` (in the route's order), then its input,
/// the last of `args`, as the query string or the JSON body, its header
/// fields as headers. Every request but a `GET` sends an `Idempotency-Key`,
/// as a real client would: `key`, the one the test gives, or a fresh one
/// from the test's seed (chunk 4.7). With `caller` (`as:`), it signs in
/// through the application's real authentication
/// ([`identity::test_credentials`]), with an external token carrying
/// `scopes` when it gives them (chunk N2). `None` when `route` isn't in
/// the table.
#[allow(clippy::too_many_arguments)]
pub async fn test_request(
    ctx: &mut Ctx<'_>,
    app: &App<'_>,
    route: u32,
    args: &[Value],
    key: Option<&Value>,
    caller: Option<&Value>,
    by: &identity::SignedInBy,
    scopes: Option<&[String]>,
) -> Result<Option<Request>, Box<Fault>> {
    let Some(mut request) = written_request(app, route, args) else {
        return Ok(None);
    };
    let writes = app
        .table
        .routes
        .get(route as usize)
        .is_some_and(|plan| plan.method != HttpMethod::Get);
    if writes && request.header(idempotency::HEADER).is_none() {
        let key = match key {
            Some(Value::Text(text)) => Some(text.to_string()),
            Some(_) => None,
            None => ctx.new_id().map(|id| crate::uuid_text(&id)),
        };
        if let Some(key) = key {
            request.headers.push(("Idempotency-Key".to_string(), key));
        }
    }
    let started = ctx.started();
    if let Some(caller) = caller {
        let headers =
            identity::test_credentials_scoped(ctx, app, started.auth(), route, caller, by, scopes)
                .await?;
        request.headers.extend(headers);
    }
    // The app's own site, as a browser's request from it says, so a route
    // that checks `Origin`, a generated confirmation's among them, takes it
    // (area 8, "In development and tests").
    if request.header("origin").is_none()
        && let Some(origin) = started.auth().origin()
    {
        request
            .headers
            .push(("origin".to_string(), origin.to_string()));
    }
    Ok(Some(request))
}

/// Route `route`'s request as its values write it, before its key and
/// credentials.
fn written_request(app: &App<'_>, route: u32, args: &[Value]) -> Option<Request> {
    let plan = app.table.routes.get(route as usize)?;
    let mut values = args.iter();
    let mut path = String::new();
    for segment in &plan.segments {
        path.push('/');
        match segment {
            Segment::Fixed(text) => path.push_str(text),
            Segment::Param { codec, .. } => {
                let value = values.next().cloned().unwrap_or(Value::None);
                let mut json = String::new();
                app.codecs.write(*codec, &value, &mut json);
                path.push_str(&percent_encode(&json_text(&json)));
            }
        }
    }
    if path.is_empty() {
        path.push('/');
    }
    let mut request = Request {
        method: plan.method.word().to_string(),
        path,
        address: Some("route test".to_string()),
        ..Request::default()
    };
    // A socket's upgrade sends none of its input: each message does.
    if let Some(input) = plan.input.as_ref().filter(|_| !plan.socket) {
        let value = values.next().cloned().unwrap_or(Value::None);
        let mut json = String::new();
        app.codecs.write(input.codec, &value, &mut json);
        let mut object = match serde_json::from_str::<serde_json::Value>(&json) {
            Ok(serde_json::Value::Object(object)) => object,
            _ => serde_json::Map::new(),
        };
        for (field, header) in &input.headers {
            if let Some(value) = object.remove(field)
                && !value.is_null()
            {
                request
                    .headers
                    .push((header.clone(), json_text(&value.to_string())));
            }
        }
        if input.query {
            let mut pairs = Vec::new();
            for (key, value) in &object {
                let items = match value {
                    serde_json::Value::Array(items) => items.clone(),
                    serde_json::Value::Null => Vec::new(),
                    other => vec![other.clone()],
                };
                for item in items {
                    pairs.push(format!(
                        "{}={}",
                        percent_encode(key),
                        percent_encode(&json_text(&item.to_string()))
                    ));
                }
            }
            request.query = (!pairs.is_empty()).then(|| pairs.join("&"));
        } else {
            request.body = serde_json::Value::Object(object).to_string().into_bytes();
            request
                .headers
                .push(("content-type".to_string(), "application/json".to_string()));
        }
    } else if matches!(
        plan.run,
        Run::MagicLink(_) | Run::Privacy(_) | Run::Unsubscribe { .. }
    ) {
        // A generated magic-link or privacy route's built-in input (area 8, "In
        // development and tests"): its fields as the body names them, a
        // locale by its name and each left `none` out.
        let value = values.next().cloned().unwrap_or(Value::None);
        let mut object = serde_json::Map::new();
        if let Value::Record(record) = &value {
            for (name, field) in &record.fields {
                let json = match field {
                    Value::Text(text) => serde_json::Value::from(&**text),
                    Value::Variant(variant) => serde_json::Value::from(&*variant.name),
                    _ => continue,
                };
                object.insert(name.to_string(), json);
            }
        }
        request.body = serde_json::Value::Object(object).to_string().into_bytes();
        request
            .headers
            .push(("content-type".to_string(), "application/json".to_string()));
    }
    Some(request)
}

/// What a generated magic-link route answers a route test with, read back
/// from its body as the built-in type the API record names: the
/// confirmation's `MagicLinkConfirmed` and the redemption's
/// `MagicLinkToken`, each one text field.
fn magic_link_output(step: jadpo_std::http::MagicLinkStep, body: &[u8]) -> Value {
    let (ty, field) = match step {
        jadpo_std::http::MagicLinkStep::Confirm => {
            (jadpo_std::http::MAGIC_LINK_CONFIRMED, "return_to")
        }
        jadpo_std::http::MagicLinkStep::Redeem => (jadpo_std::http::MAGIC_LINK_TOKEN, "token"),
        jadpo_std::http::MagicLinkStep::Request => return Value::None,
    };
    match serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .as_ref()
        .and_then(|json| json.get(field))
        .and_then(serde_json::Value::as_str)
    {
        Some(text) => Value::record(ty, vec![(field.into(), Value::text(text))]),
        None => Value::None,
    }
}

/// A JSON value as text: a string's contents, anything else as written.
fn json_text(json: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(json) {
        Ok(serde_json::Value::String(text)) => text,
        _ => json.to_string(),
    }
}

/// `text` with everything but unreserved characters percent-encoded.
pub(crate) fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// What a route test gets back: a `Response` with its `status`, the
/// failure's `code` (`none` on success) and route `route`'s output read
/// back from the body (`none` unless it succeeded). A streaming route's
/// has `pieces`, the text of each `piece` event of `events`, in place of
/// its output, and `code` the `error` event's that ended it (chunk 5.5v6).
pub fn response_value(
    app: &App<'_>,
    route: u32,
    response: &Response,
    events: &[crate::stream::ServerEvent],
) -> Value {
    let plan = app.table.routes.get(route as usize);
    if plan.is_some_and(|plan| plan.stream) {
        let pieces = events
            .iter()
            .filter_map(|event| match event {
                crate::stream::ServerEvent::Piece(text) => Some(Value::text(text)),
                _ => None,
            })
            .collect();
        let code = events
            .iter()
            .find_map(|event| match event {
                crate::stream::ServerEvent::Failed { code, .. } => Some(Value::text(code)),
                _ => None,
            })
            .or_else(|| response.code.as_deref().map(Value::text))
            .unwrap_or(Value::None);
        return Value::record(
            "Response",
            vec![
                ("status".into(), Value::Int(i64::from(response.status))),
                ("code".into(), code),
                ("pieces".into(), Value::list(pieces)),
            ],
        );
    }
    // What `sends:` sent, read back through its `Output`'s codec.
    let raw = plan
        .and_then(|plan| plan.sends.as_ref())
        .filter(|_| (200..300).contains(&response.status))
        .map(|sends| {
            serde_json::json!({
                sends.field.as_str(): jadpo_value::encoding::to_base64(&response.body)
            })
            .to_string()
            .into_bytes()
        });
    let output = match plan.map(|plan| (plan.output, &plan.run)) {
        Some((None, Run::MagicLink(step))) if (200..300).contains(&response.status) => {
            magic_link_output(*step, &response.body)
        }
        Some((None, Run::Privacy(step))) if (200..300).contains(&response.status) => {
            privacy::response_output(*step, &response.body)
        }
        Some((Some(codec), _)) if (200..300).contains(&response.status) => {
            jadpo_value::json::parse(raw.as_deref().unwrap_or(&response.body))
                .and_then(|(json, numbers)| {
                    app.codecs.read(
                        codec,
                        &json,
                        &Path::default().numbered(&numbers),
                        &mut Vec::new(),
                    )
                })
                .unwrap_or(Value::None)
        }
        _ => Value::None,
    };
    let code = match &response.code {
        Some(code) => Value::text(code),
        None => Value::None,
    };
    Value::record(
        "Response",
        vec![
            ("status".into(), Value::Int(i64::from(response.status))),
            ("code".into(), code),
            ("output".into(), output),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_query_strings_decode_their_escapes() {
        assert_eq!(
            split_path("/todos/a%20b/"),
            Some(vec!["todos".to_string(), "a b".to_string()])
        );
        assert_eq!(split_path("/bad/%zz"), None);
        let values = query_values("status=open&status=done&q=milk+and%20eggs").unwrap();
        assert_eq!(values["status"], ["open", "done"]);
        assert_eq!(values["q"], ["milk and eggs"]);
    }

    #[test]
    fn a_host_that_cant_serve_answers_in_the_envelope_with_a_request_id() {
        let host = crate::MemoryHost::new();
        for (response, status, code) in [
            (unavailable(&host), 503, "unavailable"),
            (unreadable(&host), 400, "invalid_request"),
        ] {
            assert_eq!(response.status, status);
            assert_eq!(response.code.as_deref(), Some(code));
            let id = response.header("x-request-id").expect("a request id");
            assert!(id.starts_with("req_"), "{id}");
            let body: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
            assert_eq!(body["error"]["code"], code);
            assert_eq!(body["error"]["request_id"], id);
        }
    }

    #[test]
    fn the_envelope_carries_the_request_id() {
        let body = envelope("route_not_found", "No route.", "req_1", None);
        assert_eq!(
            String::from_utf8(body).unwrap(),
            "{\"error\":{\"code\":\"route_not_found\",\"message\":\"No route.\",\"request_id\":\"req_1\"}}"
        );
    }
}
