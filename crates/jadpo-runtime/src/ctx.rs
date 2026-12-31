//! The per-invocation context (docs/compiler-runtime.md §2.5): what an
//! executor is handed, never what it owns. It keeps the shadow stack of
//! frames both executors push, the depth limit, the faults and failures
//! that capture the stack, the recording of a failed `assert`'s parts, the
//! action boundary the runtime runs ([`crate::action`]), who runs it (a
//! request's signed-in caller, or no one under a test), and the clock.
//!
//! Two parts of it are structs of their own, each reached through
//! methods, never written field by field from elsewhere (chunk 7.0b): its
//! background-run state ([`Background`]: the system, the delivery being
//! handled, the chain and trace, the work left for after the response and
//! the events kept), which the runner sets; and its capabilities
//! ([`Capabilities`]: the host's stores, passkeys and random bytes, with
//! the identities made from them, what a recording keeps, and the log of
//! the calls that left the process through the capability seam, chunk
//! 7.0c). Reads and writes run through [`crate::store`] against it, and
//! operations with effects, outside calls among them, through
//! [`crate::effects`].

use std::fmt;

use jadpo_value::Value;

use crate::Database as _;
use crate::boundary::Boundary;
use crate::outcome::{Assertion, AssertionDetail, Part};
use crate::runner::Deferred;
use crate::{
    Beside, Env, Event, Failure, Fault, FaultKind, Frame, Host, Isolation, MAX_DEPTH, Places,
    SqlType, SqlValue, StoreError, Transaction,
};

mod background;
mod capabilities;

pub(crate) use background::{Background, Claimed, Handled};
pub use capabilities::Capabilities;
pub(crate) use capabilities::random_id;

/// The values an `assert`'s condition gave, site by site, while it runs.
struct Recording {
    /// The asserting callable and the depth of its frame: callees run
    /// deeper, and their values aren't the condition's.
    callable: u32,
    depth: usize,
    values: Vec<(u32, Value)>,
    /// How many inline functions it is inside: their values are per item,
    /// not one a report could show.
    paused: u32,
}

/// What an action did to the session of the request a route answers
/// (area 8, "Starting and ending a session"): the cookies its response
/// sets once the action commits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEffect {
    /// `sessions.start`: the new session's token and CSRF token.
    Start { token: String, csrf: String },
    /// `sessions.end`.
    End,
}

/// The start of a batch item of a provider's list whose `each:` action
/// makes outside calls (area 12, "Items that make outside calls"; chunk
/// J6): the run's place with a copy of the item in it, written in a
/// statement of its own before the item's first outside call goes out, so
/// a run taken up after a crash finishes the item from its copy when the
/// provider no longer lists it.
#[derive(Clone, Debug)]
pub(crate) struct ItemStart {
    /// The store the run is kept in.
    pub store: String,
    /// The run's id.
    pub run: SqlValue,
    /// The run's place as the item was read, which the write is held to.
    pub from: Option<String>,
    /// The place with the item's copy in it.
    pub to: String,
    /// It has been written, by this runner or, for an item started
    /// before, by the one before it.
    pub written: bool,
    /// The item was started before, by a runner that may have sent its
    /// calls: a changing call with no key isn't sent again.
    pub resumed: bool,
}

/// Marks a batch item started: the run's place, held to where it was as
/// the item was read, given the item's copy.
pub(crate) const ITEM_STARTED: &str = "UPDATE \"jadpo_batch_runs\" SET \"position\" = $2 WHERE \"id\" = $1 AND \"state\" = 'running' AND \"position\" IS NOT DISTINCT FROM $3 RETURNING \"id\"";

/// Why a sign-in was refused (area 8, "Events"; chunk 7.3b4), which the
/// log keeps while the person sees only the refusal's own failure: a
/// `SignInRefusal`'s name, and for `refused_by_app` the failure the
/// application's action refused with. Never an address, a link or a code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignInRefused {
    pub reason: &'static str,
    pub failure: Option<String>,
}

/// What an action did to the cookie binding a `same_browser:` magic link
/// to the browser that asked for it (area 8, "Writing the routes
/// yourself"; chunk 7.3b3): the response of the route whose action calls
/// `magic_links.request` sets it, and one that signs in with the link
/// clears it, as the generated routes do.
#[derive(Clone, PartialEq, Eq)]
pub enum Binding {
    /// Set: its token, and how long it lasts in seconds.
    Set { token: String, max_age: i64 },
    /// Cleared.
    Clear,
}

impl fmt::Debug for Binding {
    /// Never the token.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Binding::Set { max_age, .. } => f
                .debug_struct("Set")
                .field("max_age", max_age)
                .finish_non_exhaustive(),
            Binding::Clear => f.write_str("Clear"),
        }
    }
}

/// The signed-in caller of the request being answered (area 8).
#[derive(Clone, Debug, PartialEq)]
pub struct Caller {
    /// The caller value code receives: a `Principal.user` or
    /// `Principal.service` record.
    pub value: Value,
    /// Whose it is, for rate limits and idempotency keys: `user <id>` or
    /// `service <id>`.
    pub key: String,
    /// The browser session or API token it came with, when it did, by
    /// `id`, which `sessions.end()` ends.
    pub session: Option<[u8; 16]>,
    /// The `SignInMethod` its session was started through, by name, or
    /// `external_token` for a provider's token (area 8, "How a session
    /// started"; chunk A10): `None` for a session `sessions.start` or
    /// `sessions.issue_token` started, or a service, so a role that needs
    /// a way in doesn't count for it (area 9).
    pub sign_in: Option<String>,
    /// Whether that sign-in proved more than one factor: a passkey, or a
    /// provider's token whose `amr` names a second factor.
    pub multi_factor: bool,
    /// The scope-tokens a narrowed token carries of those its way in
    /// declares (area 9, "Scopes"; chunk N2): `None` for every caller that
    /// isn't narrowed, which scopes never touch.
    pub scopes: Option<Vec<String>>,
}

/// Who reads a page, worked out while its route still holds its caller.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PageReader {
    /// The page, by its place in the route table's pages.
    pub(crate) page: u32,
    /// Each of the page's people the reader is, by place.
    pub(crate) people: Vec<u32>,
    /// The reader's own `id`, when they are signed in.
    pub(crate) user: Option<Value>,
}

/// What a generated test gives the request it sends (area 13, "Generated
/// tests"): the caller it is answered as, in place of signing one in, since
/// what the test checks comes after sign-in; and what its route answers
/// with in place of running, a declared failure or an output made for its
/// type, so the failure's envelope and the output's fields are seen as a
/// client sees them. Only `jadpo test` gives one.
#[derive(Clone, Debug, Default)]
pub struct Generated {
    pub caller: Option<Caller>,
    pub forced: Option<Forced>,
}

/// What a generated test's request is answered with in place of what its
/// route runs.
#[derive(Clone, Debug)]
pub enum Forced {
    /// A failure the route's action declares, made with values for its
    /// fields.
    Failure(Box<crate::Failure>),
    /// A value of the route's output.
    Value(Value),
}

/// The system: who a schedule's run and a subscriber's delivery act as
/// (area 9, `Access.system`; area 12), a caller of its own that only the
/// runtime's runner makes ([`crate::runner`]), never a request (chunk
/// 6.1a). Policy lets it in exactly where a grant names `Access.system`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct System {
    /// The tenant it is limited to: the one a subscriber's event came
    /// from, or a batch's saved tenant id names. `None` for a schedule's
    /// run, which isn't.
    pub tenant: Option<[u8; 16]>,
}

impl System {
    /// The system limited to no tenant, reaching only the records every
    /// tenant shares: a webhook's reply action and `on_first_sign_in:`'s,
    /// which run inside a request no tenant's event starts (area 9,
    /// "Background work"; chunk 7.9b). Never `None`, which is every
    /// tenant, a schedule's.
    pub const NO_TENANT: System = System {
        tenant: Some(crate::outbox::NO_TENANT),
    };
}

/// An action's transaction and outbox, kept open after its body succeeded
/// for whoever asked the boundary to hold it ([`Ctx::hold`]): the HTTP
/// component, which writes the request's idempotency key into the same
/// transaction and commits it once the route's deadline can no longer
/// interrupt it.
#[derive(Default)]
pub struct Held {
    /// `None` when the body did no store operation.
    pub transaction: Option<Box<dyn Transaction>>,
    /// The deliveries of what it emitted, written to the outbox in
    /// `transaction`, for the runner once it commits (chunk 6.1b).
    pub deliveries: Vec<crate::outbox::Delivery>,
    /// The people it erased: what holds only if it commits.
    pub(crate) erased: Vec<crate::boundary::Erased>,
    /// In a test, the events it kept, by type, for `assert emitted`.
    pub(crate) emitted: Vec<(String, Value)>,
    /// What it sent to channels, noted once it commits (chunk WS2).
    pub(crate) sent: Vec<crate::channel::Sent>,
    /// How many events it kept, counted once it commits (a schedule's run
    /// record keeps the count; chunk 6.7).
    pub kept: u32,
    /// What the body did to the request's session.
    pub session: Option<SessionEffect>,
    /// Whether the body issued an API token or a service key.
    pub issued: bool,
    /// What the body did to a `same_browser:` magic link's cookie.
    pub binding: Option<Binding>,
    /// The cached entries its writes may have changed, cleared once it
    /// commits (area 5, "Caches"; chunk Q9).
    pub clears: Vec<jadpo_std::caches::Clear>,
}

impl fmt::Debug for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Held")
            .field("transaction", &self.transaction.is_some())
            .field("deliveries", &self.deliveries)
            .field("session", &self.session)
            .field("issued", &self.issued)
            .field("binding", &self.binding)
            .finish()
    }
}

/// Why an `emit` wasn't kept (area 12, "Limits and runtime faults").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmitRefused {
    /// No action is running.
    OutsideAction,
    /// The action has emitted [`crate::outbox::MAX_EVENTS`] already.
    TooMany,
    /// The event's payload is past [`crate::outbox::MAX_EVENT_BYTES`].
    TooLarge,
}

/// One invocation's context.
pub struct Ctx<'p> {
    places: &'p Places,
    /// The executor running it, when it was made for one ([`Ctx::of`]):
    /// what a search in an engine runs the package's encoders with (area
    /// 16; chunk C4).
    executor: Option<&'p dyn crate::Executor>,
    env: Env,
    /// Outermost first.
    frames: Vec<Frame>,
    recording: Option<Recording>,
    /// The running action's boundary, while one is open.
    boundary: Option<Boundary>,
    /// How many boundaries it has opened.
    actions: u32,
    /// The next action to open a boundary of its own holds its commit.
    hold: bool,
    /// The next action to open a boundary of its own runs what a `GET` runs
    /// ([`Ctx::read_only`]).
    read_only: bool,
    /// The next action to open a boundary of its own answers a `HEAD`, so
    /// it keeps none of the events it emits ([`Ctx::set_serves_nothing`]).
    serves_nothing: bool,
    /// Whether what is being answered is a press its page may keep for later
    /// (area 22, "Pressing with no connection"), whose key is kept as long.
    late_press: bool,
    /// The page the request being answered is drawn as (area 22; chunk
    /// PG6), and who its reader is of the people it tells apart.
    page: Option<Box<PageReader>>,
    /// What a request for a page has done so far, for its report (area 17,
    /// "A page's report"; chunk PG12); `None` for every other request.
    trail: Option<Box<crate::http::reports::Trail>>,
    /// What the request being answered did, for the app's analytics (area
    /// 16; chunk AN1); `None` when they are off.
    seen: Option<Box<crate::analytics::Seen>>,
    /// What a request for a page has counted against by default; `None` for
    /// every other request ([`Ctx::counts_once`]).
    counts: Option<Vec<String>>,
    /// What a held boundary left open.
    held: Option<Held>,
    /// The signed-in caller of the request being answered (area 8).
    caller: Option<Caller>,
    /// The address the request being answered counts as (area 10, "Client
    /// addresses"); `None` when none is known.
    client: Option<String>,
    /// What the request being answered brought from outside about its
    /// trace (area 16, "Trace context and request IDs from outside"; chunk
    /// O2): the trace context its `traceparent` named, which is continued
    /// only for a trusted caller, and the attributes its root span keeps.
    outside: Option<Box<crate::telemetry::incoming::Outside>>,
    /// The cookie binding a `same_browser:` magic link to this browser,
    /// as the request being answered sent it (area 8; chunk 7.3b3).
    sign_in_cookie: Option<String>,
    /// The cookie binding an OAuth client's request for access to this
    /// browser, as the request being answered sent it (area 8, "Acting as
    /// an OAuth provider").
    oauth_cookie: Option<String>,
    /// Why a sign-in was refused while answering the request, for the
    /// host's log line (area 8, "Events"; chunk 7.3b4).
    sign_in_refused: Option<SignInRefused>,
    /// Whether the statements it runs leave their policy out: only for a
    /// call a test, fixture or seed makes without a caller (area 9).
    unpoliced: bool,
    /// Whether an action in a boundary of its own rolls back where it
    /// would commit: `jadpo call --rollback` (area 17; chunk E0d).
    rolls_back: bool,
    /// When the request being answered runs out of time, on the host's
    /// monotonic clock (area 7, "Time limits").
    deadline: Option<u64>,
    /// How many inline functions are running, one inside another's body
    /// ([`Ctx::inline_begin`]).
    inline: usize,
    /// The settings a test gives its own values (area 13): each by its
    /// number in the plan.
    settings: Vec<(u32, Value)>,
    /// The test passkey `test_passkeys.confirm` gave for the next request
    /// a route test makes to a route with `confirm:`, by its device's
    /// number, with the call's site (area 8; chunk R1).
    confirming: Option<(u32, u32)>,
    /// What a generated test gives the next request in place of signing
    /// in and of what its route runs (area 13, "Tests generated for each route").
    generated: Option<Generated>,
    /// The caller an MCP endpoint signed in, for the tool it calls next
    /// (area 7, "Actions as tools for agents").
    admitted: Option<Caller>,
    /// What a test's `flags:` gives, by flag and value number (area 16).
    test_flags: Vec<(u32, u32)>,
    /// The flags' state the operation's first flag fixed, and each flag's
    /// value once worked out, by number: fixed for the operation.
    flag_state: Option<std::rc::Rc<crate::flags::State>>,
    flag_values: Vec<(u32, Option<String>, Value)>,
    /// The credentials a route test's `as:` signed its callers in with,
    /// each sent again by the same caller's later requests (area 13,
    /// "Signing in for a route test"; chunk A11).
    signed_in: Vec<(crate::http::identity::SignedInAs, Vec<(String, String)>)>,
    /// What the program running in it started with (chunk 7.9e): its
    /// settings' values, keys, credentials, sign-in settings, how a
    /// request's client address is chosen and its purges' periods. `None`
    /// until the runtime gives it ([`Ctx::of`], [`Ctx::start`]).
    started: Option<std::rc::Rc<crate::Started>>,
    /// Each person an erasure erased, by entity and `id`, for the export
    /// the runtime asks after a test (area 15, "Export").
    erased: Vec<(String, String)>,
    /// In a test, each event a committed step kept, by its type's
    /// identity key, in the order they committed: what `assert emitted`
    /// reads (area 13, "Events and query cost").
    emitted: Vec<(String, Value)>,
    /// The span each of `emitted` was emitted in, the innermost open when
    /// its step committed: what a failed test's report tells (chunk W3).
    emitted_in: Vec<Option<u32>>,
    /// What background work carries while it runs.
    background: Background,
    /// What it reaches outside itself, through its host.
    capabilities: Capabilities<'p>,
    /// The scope and key a provider call's idempotency key is derived
    /// from (area 12, "Keys"; chunk 7.2c): the caller's scope and the
    /// client's `Idempotency-Key` or the request's id in a route, the
    /// delivery's id in a subscriber; one made from the invocation's
    /// randomness otherwise.
    call_key: Option<CallKey>,
    /// How many keyed provider calls its actions have made: each call's
    /// step, which its key is derived from (chunk 7.2c).
    steps: u32,
    /// The id of the request being answered, which the development call
    /// log files each provider call under (chunk 7.2d).
    request_id: Option<String>,
    /// The id of the socket whose `opened:` or `closed:` it runs, which
    /// a failure it ends with is logged with (area 7, "When a socket
    /// opens and closes").
    socket_id: Option<String>,
    /// The sockets a route test opened, by id, with the caller each
    /// upgrade signed in, whom `.close()` runs `closed:` as, and what
    /// each hears.
    test_sockets: Vec<TestSocket>,
    /// In a test, every message its committed steps sent, in the order
    /// they committed (chunk WS2).
    sent: Vec<crate::channel::Sent>,
    /// Whether its keyed provider calls count their steps outside an
    /// action: only `jadpo package record`'s one call (chunk 7.2d2).
    standalone_calls: bool,
    /// The generation of the runner that runs it where its key survives a
    /// retry: a delivery's attempt, a route's claim (area 12, "One runner
    /// per record"; chunk 7.5b). `None` for anything else, which keeps no
    /// record of its steps.
    resumable: Option<i64>,
    /// The start of the batch item it runs, an item of a provider's list
    /// whose `each:` action makes outside calls (area 12, "Items that make
    /// outside calls"; chunk J6): written before its first outside call.
    item_start: Option<ItemStart>,
    /// The record of the steps of the action its outermost boundary runs,
    /// while that is open (chunk 7.5b).
    record: Option<crate::steps::Record>,
    /// The connections the package actions it is running were called
    /// through, innermost last (area 11, "What package code may do";
    /// chunk 7.6): a package action's own operations go through it.
    through: Vec<String>,
    /// The owner each of `through`'s package actions acts for, where its
    /// connection's credential is an OAuth grant (chunk K12b).
    acting_for: Vec<Option<[u8; 16]>>,
    /// The steps it reached under a record, and the crash `jadpo test`
    /// asked for, if any (chunk 7.5d).
    #[cfg(feature = "testing")]
    crashes: crate::crashes::Crashes,
    /// Each `ai.generate` call's answer, by the step it took and the
    /// request it sent, given back to an action run again after a
    /// concurrent change (area 21; chunk 5.5v3).
    reused: Vec<crate::ai::Reused>,
    /// The steps each record it ran reached, as the record closed: what
    /// `jadpo dev` shows under a request or a delivery (chunk 7.5f).
    shown: Vec<crate::steps::RunSteps>,
    /// Each `ai.stream` call's answer, open and waiting to be sent by the
    /// route its action answers, by the step it took and the request it
    /// sent (area 21; chunk 5.5v6): what an `AiStream` value names.
    streams: Vec<crate::stream::OpenStream>,
    /// The tokens the `ai` calls of the request being answered used (area
    /// 21, "Budgets"; chunk 5.5v5), with the action that request is: each
    /// action a test calls is a request of its own.
    ai_spent: (u32, u64),
    /// The paths its bodies took, while a test's record keeps them
    /// ([`Ctx::track_paths`]; chunk 9.3).
    /// And the path of the request being answered (area 16, "Path IDs";
    /// chunk E1): both boxed together, so a context holds one word for
    /// them, which a WebAssembly module's stack has little room for.
    paths: Option<Box<crate::path_ids::Tracked>>,
    /// What it did: a span for each action, read, write and outside call,
    /// in the order each started (chunk 10.3c).
    spans: crate::spans::Spans,
    /// What its code recorded through `telemetry.` (chunk O1).
    recorded: crate::telemetry::Recorded,
}

/// What a provider call's idempotency key is derived from besides the
/// application, the connection and the step (area 12, "Keys").
#[derive(Clone, PartialEq, Eq)]
pub struct CallKey {
    /// Whose it is: a route's caller's idempotency scope, `delivery`.
    pub scope: String,
    /// The action's key: the client's `Idempotency-Key`, the request's id,
    /// the delivery's id.
    pub key: String,
}

impl fmt::Debug for CallKey {
    /// Never the key, which a client sent.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CallKey")
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Ctx<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ctx")
            .field("env", &self.env)
            .field("frames", &self.frames)
            .field("recording", &self.recording.is_some())
            .field("in_action", &self.boundary.is_some())
            .finish()
    }
}

impl<'p> Ctx<'p> {
    /// A context for one invocation on `host`, under `env`, naming its
    /// frames from `places`. Its stack is empty until the executor enters
    /// the callable the invocation starts at.
    pub fn new(places: &'p Places, host: &'p dyn Host, env: Env) -> Ctx<'p> {
        let mut capabilities = Capabilities::new(host, env.seed);
        if host.keeps_timelines() {
            capabilities.set_timeline(Some(crate::timeline::Watch::new(host)));
        }
        Ctx {
            places,
            executor: None,
            env,
            frames: Vec::new(),
            recording: None,
            boundary: None,
            actions: 0,
            hold: false,
            read_only: false,
            serves_nothing: false,
            late_press: false,
            page: None,
            trail: None,
            seen: None,
            counts: None,
            held: None,
            caller: None,
            client: None,
            outside: None,
            sign_in_cookie: None,
            oauth_cookie: None,
            sign_in_refused: None,
            unpoliced: false,
            rolls_back: false,
            deadline: None,
            inline: 0,
            settings: Vec::new(),
            confirming: None,
            generated: None,
            admitted: None,
            test_flags: Vec::new(),
            flag_state: None,
            flag_values: Vec::new(),
            signed_in: Vec::new(),
            erased: Vec::new(),
            emitted: Vec::new(),
            emitted_in: Vec::new(),
            started: None,
            background: Background::default(),
            capabilities,
            call_key: None,
            steps: 0,
            request_id: None,
            socket_id: None,
            test_sockets: Vec::new(),
            sent: Vec::new(),
            standalone_calls: false,
            resumable: None,
            item_start: None,
            record: None,
            through: Vec::new(),
            acting_for: Vec::new(),
            #[cfg(feature = "testing")]
            crashes: crate::crashes::Crashes::default(),
            reused: Vec::new(),
            shown: Vec::new(),
            streams: Vec::new(),
            ai_spent: (0, 0),
            paths: None,
            spans: crate::spans::Spans::default(),
            recorded: crate::telemetry::Recorded::default(),
        }
    }

    /// A context for one invocation of `executor`'s program on `host`,
    /// under `env`: its frames named from the program's places, and what
    /// the program started with given to it (chunk 7.9e). What the
    /// runtime makes a context with for work of its own: a request, a
    /// delivery, a tick.
    pub fn of(executor: &'p dyn crate::Executor, host: &'p dyn Host, env: Env) -> Ctx<'p> {
        let mut ctx = Ctx::new(executor.places(), host, env);
        ctx.executor = Some(executor);
        if let Some(started) = executor.started() {
            ctx.start(started);
        }
        ctx
    }

    /// The executor it was made for, when it was.
    pub(crate) fn executor(&self) -> Option<&'p dyn crate::Executor> {
        self.executor
    }

    /// Gives it what the program running in it started with: its
    /// settings' values and what is held apart from them (chunk 7.9e).
    pub fn start(&mut self, started: std::rc::Rc<crate::Started>) {
        self.started = Some(started);
    }

    /// What the program running in it started with (chunk 7.9e): nothing,
    /// no setting with a value, until it is given that.
    pub fn started(&self) -> std::rc::Rc<crate::Started> {
        match &self.started {
            Some(started) => std::rc::Rc::clone(started),
            None => crate::started::unstarted(),
        }
    }

    #[cfg(feature = "testing")]
    pub(crate) fn crashes(&self) -> &crate::crashes::Crashes {
        &self.crashes
    }

    #[cfg(feature = "testing")]
    pub(crate) fn crashes_mut(&mut self) -> &mut crate::crashes::Crashes {
        &mut self.crashes
    }

    /// Runs what follows where its key survives a retry, for the runner
    /// whose generation is `generation` (a delivery's attempt, a route's
    /// claim), or with `None` where it doesn't: an action with several
    /// changing calls keeps a record of its steps only there (area 12;
    /// chunk 7.5b).
    pub fn set_resumable(&mut self, generation: Option<i64>) {
        self.resumable = generation;
    }

    /// The generation of the runner that runs it where its key survives a
    /// retry.
    pub fn resumable(&self) -> Option<i64> {
        self.resumable
    }

    /// The record of the running action's steps, while one is kept.
    pub(crate) fn steps_record(&self) -> Option<&crate::steps::Record> {
        self.record.as_ref()
    }

    pub(crate) fn steps_record_mut(&mut self) -> Option<&mut crate::steps::Record> {
        self.record.as_mut()
    }

    pub(crate) fn set_steps_record(&mut self, record: Option<crate::steps::Record>) {
        self.record = record;
    }

    pub(crate) fn take_steps_record(&mut self) -> Option<crate::steps::Record> {
        self.record.take()
    }

    /// Where the running action's record has got to: the step it reached
    /// last, with that step's key generation (chunk 7.5b).
    pub(crate) fn steps_at(&self) -> Option<crate::steps::StepAt> {
        self.record.as_ref().and_then(crate::steps::Record::reached)
    }

    /// Stops the invocation's clock at `clock`: a record's first run's
    /// start, which `clock.now` reads for every rerun (chunk 7.5b).
    pub(crate) fn set_clock(&mut self, clock: crate::Clock) {
        self.env.clock = clock;
    }

    /// A package action called through `connection` starts (chunk 7.6).
    pub fn enter_package(&mut self, connection: &str) {
        self.enter_package_for(connection, None);
    }

    /// A package action called through `connection` starts, acting with
    /// `owner`'s grant where its credential is an OAuth grant (chunk
    /// K12b).
    pub fn enter_package_for(&mut self, connection: &str, owner: Option<[u8; 16]>) {
        self.through.push(connection.to_string());
        self.acting_for.push(owner);
    }

    /// The package action [`Ctx::enter_package`] started has ended.
    pub fn leave_package(&mut self) {
        self.through.pop();
        self.acting_for.pop();
    }

    /// The owner whose grant the package action running was called with.
    pub fn package_owner(&self) -> Option<[u8; 16]> {
        self.acting_for.last().copied().flatten()
    }

    /// The connection the package action running was called through, which
    /// its own operations go through; `None` outside one.
    pub fn package_connection(&self) -> Option<&str> {
        self.through.last().map(String::as_str)
    }

    /// Gives the invocation the id of the request it answers (chunk 7.2d).
    pub fn set_request_id(&mut self, id: impl Into<String>) {
        self.request_id = Some(id.into());
    }

    /// The id of the request it answers, when it answers one.
    pub fn request_id(&self) -> Option<&str> {
        self.request_id.as_deref()
    }

    /// Gives the invocation the id of the socket whose `opened:` or
    /// `closed:` it runs.
    pub(crate) fn set_socket_id(&mut self, id: Option<String>) {
        self.socket_id = id;
    }

    /// Keeps the caller a route test's socket `id` was opened as, and
    /// what it hears from now on.
    pub(crate) fn keep_test_socket(
        &mut self,
        id: String,
        caller: crate::socket::Kept,
        hears: Option<(String, String)>,
    ) {
        let from = self.sent.len();
        self.test_sockets.push(TestSocket {
            id,
            caller,
            hears,
            from,
            until: None,
        });
    }

    /// The caller a route test's socket `id` was opened as.
    pub(crate) fn test_socket(&self, id: &str) -> crate::socket::Kept {
        self.test_sockets
            .iter()
            .find(|kept| kept.id == id)
            .map(|kept| kept.caller.clone())
            .unwrap_or_default()
    }

    /// A route test's socket `id` closed: it hears nothing from now on.
    pub(crate) fn close_test_socket(&mut self, id: &str) {
        let now = self.sent.len();
        if let Some(kept) = self.test_sockets.iter_mut().find(|kept| kept.id == id) {
            kept.until.get_or_insert(now);
        }
    }

    /// Every message route test socket `id` heard while it was open, in
    /// order (chunk WS2).
    pub(crate) fn test_heard(&self, id: &str) -> Vec<Value> {
        let Some(kept) = self.test_sockets.iter().find(|kept| kept.id == id) else {
            return Vec::new();
        };
        let Some((channel, key)) = &kept.hears else {
            return Vec::new();
        };
        let until = kept.until.unwrap_or(self.sent.len()).min(self.sent.len());
        self.sent
            .get(kept.from.min(until)..until)
            .unwrap_or_default()
            .iter()
            .filter(|sent| sent.channel == *channel && sent.to == *key)
            .map(|sent| sent.value.clone())
            .collect()
    }

    /// The id of the socket whose `opened:` or `closed:` it runs.
    pub fn socket_id(&self) -> Option<&str> {
        self.socket_id.as_deref()
    }

    /// Gives the invocation the scope and key its provider calls' keys are
    /// derived from (area 12, "Keys"; chunk 7.2c).
    pub fn set_call_key(&mut self, scope: impl Into<String>, key: impl Into<String>) {
        self.call_key = Some(CallKey {
            scope: scope.into(),
            key: key.into(),
        });
    }

    /// Gives the batch item it runs its start, or takes it away (chunk
    /// J6), giving back what it had: written before its first outside
    /// call unless it was already.
    pub(crate) fn set_item_start(&mut self, start: Option<ItemStart>) -> Option<ItemStart> {
        std::mem::replace(&mut self.item_start, start)
    }

    /// Whether a changing call with no key must not go out: the batch item
    /// it runs was started before and may have sent it, so sending it again
    /// could act twice (area 12, "Items that make outside calls").
    pub(crate) fn unkeyed_in_doubt(&self) -> bool {
        self.item_start.as_ref().is_some_and(|start| start.resumed)
    }

    /// Writes the start of the batch item it runs, once, before its first
    /// outside call goes out, in a statement of its own: its copy kept
    /// with the run's place. `Err` when it couldn't be, the store
    /// unreachable or the run's place not where the item was read.
    pub(crate) async fn item_starting(&mut self) -> Result<(), ()> {
        let Some(start) = self.item_start.as_ref().filter(|start| !start.written) else {
            return Ok(());
        };
        let Some(database) = self.beside(&start.store) else {
            return Err(());
        };
        let params = [
            start.run.clone(),
            SqlValue::Text(start.to.clone()),
            start
                .from
                .clone()
                .map_or(SqlValue::Null(SqlType::Text), SqlValue::Text),
        ];
        match database.query_once(ITEM_STARTED, &params).await {
            Ok(rows) if !rows.is_empty() => {
                if let Some(start) = self.item_start.as_mut() {
                    start.written = true;
                }
                Ok(())
            }
            _ => Err(()),
        }
    }

    /// Marks the delivery whose action it runs as `sending`, once, before
    /// an unkeyed change goes out: its worker lost from then on, the sweep
    /// parks it for an operator and never runs it again (area 16, "Parked,
    /// never sent again blindly"). `Err` when it couldn't be, the store
    /// unreachable or the delivery another runner's by now, so nothing may
    /// be sent. Nothing to do outside a delivery.
    pub(crate) async fn delivery_sending(&mut self) -> Result<(), ()> {
        let Some(claimed) = self
            .background_mut()
            .claimed_mut()
            .filter(|claimed| !claimed.marked)
        else {
            return Ok(());
        };
        let store = claimed.store.clone();
        let params = [
            SqlValue::Uuid(claimed.id),
            SqlValue::Int4(i32::try_from(claimed.attempt).unwrap_or(i32::MAX)),
        ];
        let Some(database) = self.beside(&store) else {
            return Err(());
        };
        match database
            .query_once(crate::outbox::MARK_SENDING, &params)
            .await
        {
            Ok(rows) if !rows.is_empty() => {
                if let Some(claimed) = self.background_mut().claimed_mut() {
                    claimed.marked = true;
                }
                Ok(())
            }
            _ => Err(()),
        }
    }

    /// Puts `key` in place of the scope and key its provider calls' keys
    /// are derived from, giving back what it had: a test's delivery runs
    /// under its own and gives the test's back (chunk 7.5d).
    pub(crate) fn swap_call_key(&mut self, key: Option<CallKey>) -> Option<CallKey> {
        std::mem::replace(&mut self.call_key, key)
    }

    /// The scope and key its provider calls' keys are derived from: the
    /// one it was given, or one made from its randomness the first time
    /// it is asked, kept for the rest of the invocation so an action run
    /// again sends the same keys; `None` with no randomness to make one.
    pub fn call_key(&mut self) -> Option<CallKey> {
        if self.call_key.is_none() {
            let id = self.new_id()?;
            self.call_key = Some(CallKey {
                scope: "invocation".to_string(),
                key: jadpo_value::encoding::to_hex(&id),
            });
        }
        self.call_key.clone()
    }

    /// The running action's next keyed call's step, from 1 (chunk 7.2c),
    /// counted across the invocation, so two actions it runs never send
    /// one key; `None` outside an action.
    pub fn next_step(&mut self) -> Option<u32> {
        if !self.standalone_calls {
            self.boundary.as_ref()?;
        }
        self.steps = self.steps.saturating_add(1);
        Some(self.steps)
    }

    /// Lets a provider call it makes outside an action take a key, its
    /// step counted as an action's would be: `jadpo package record`'s one
    /// call to a sandbox, which no action makes (chunk 7.2d2).
    pub fn allow_standalone_calls(&mut self) {
        self.standalone_calls = true;
    }

    /// The answer the `ai.generate` call at step `step` was given when it
    /// sent the request digested as `digest`, on an earlier run of its
    /// action (chunk 5.5v3).
    pub(crate) fn reused(&self, step: u32, digest: &[u8; 32]) -> Option<crate::ai::Kept> {
        self.reused
            .iter()
            .find(|kept| kept.step == step && kept.digest == *digest)
            .map(|kept| kept.kept.clone())
    }

    /// Keeps an `ai.generate` call's answer for a rerun of its action,
    /// in place of any its step had.
    pub(crate) fn keep_reused(&mut self, reused: crate::ai::Reused) {
        self.reused.retain(|kept| kept.step != reused.step);
        self.reused.push(reused);
    }

    /// Puts `reused` in place of the `ai.generate` answers kept for a
    /// rerun, giving back what it had: a delivery's attempt runs with none
    /// of whoever ran it, as a runner's fresh context does (chunk 7.9a).
    pub(crate) fn swap_reused(&mut self, reused: Vec<crate::ai::Reused>) -> Vec<crate::ai::Reused> {
        std::mem::replace(&mut self.reused, reused)
    }

    /// Forgets the `ai.generate` answers kept for a rerun: a request sent
    /// again after a crash `jadpo test` made goes, as a client's retry
    /// does, to a runner that kept none (chunk 7.9a).
    pub(crate) fn forget_reused(&mut self) {
        self.reused.clear();
    }

    /// The open stream an `ai.stream` call at step `step` gave when it
    /// sent the request digested as `digest`, on an earlier run of its
    /// action (chunk 5.5v6): its number, while it is still open.
    pub(crate) fn reused_stream(&self, step: u32, digest: &[u8; 32]) -> Option<u32> {
        self.streams
            .iter()
            .position(|slot| slot.open() && slot.step == Some(step) && slot.digest == *digest)
            .and_then(|at| u32::try_from(at).ok())
    }

    /// Keeps an open stream for the route its action answers, and gives
    /// its number.
    pub(crate) fn keep_stream(&mut self, slot: crate::stream::OpenStream) -> u32 {
        self.streams.push(slot);
        u32::try_from(self.streams.len() - 1).unwrap_or(u32::MAX)
    }

    /// The open stream numbered `number`, taken to be sent.
    pub(crate) fn take_stream(&mut self, number: u32) -> Option<Box<dyn crate::stream::Events>> {
        self.streams.get_mut(number as usize)?.take()
    }

    /// Every open stream not taken to be sent, taken to be given up.
    pub(crate) fn take_open_streams(&mut self) -> Vec<Box<dyn crate::stream::Events>> {
        self.streams
            .iter_mut()
            .filter_map(|slot| slot.take())
            .collect()
    }

    /// How many keyed calls it has made.
    pub(crate) fn steps(&self) -> u32 {
        self.steps
    }

    /// Counts its keyed calls from `steps` again: an action run again
    /// after a concurrent change takes the steps it took before.
    pub(crate) fn set_steps(&mut self, steps: u32) {
        self.steps = steps;
    }

    /// Its background-run state, for the runner and the boundary.
    pub(crate) fn background(&self) -> &Background {
        &self.background
    }

    pub(crate) fn background_mut(&mut self) -> &mut Background {
        &mut self.background
    }

    /// What it reaches outside itself, through its host: its stores, its
    /// passkey ceremonies, its random bytes and the calls it made.
    pub fn capabilities(&self) -> &Capabilities<'p> {
        &self.capabilities
    }

    pub(crate) fn capabilities_mut(&mut self) -> &mut Capabilities<'p> {
        &mut self.capabilities
    }

    /// Takes the log of the calls it made through the capability seam
    /// (chunk 7.0c), leaving it empty: what a request's response carries
    /// for `jadpo calls`.
    pub fn take_calls(&mut self) -> Vec<crate::capability::Logged> {
        self.capabilities.take_calls()
    }

    // --- spans ------------------------------------------------------------

    /// Starts a span of `kind` at `frame`, now on the host's monotonic
    /// clock (chunk 10.3c).
    pub(crate) fn span_begin(
        &mut self,
        kind: crate::spans::Kind,
        frame: Option<Frame>,
    ) -> crate::spans::Begun {
        let now = self.host().monotonic_ms();
        let begun = self.spans.begin(kind, frame, now);
        if self.capabilities.watching() {
            self.timeline_moved();
        }
        begun
    }

    /// Ends the span `begun` started, now, as `ended`, having given or
    /// written `rows` records.
    pub(crate) fn span_end(
        &mut self,
        begun: crate::spans::Begun,
        rows: Option<u64>,
        ended: crate::spans::Ended,
    ) {
        let now = self.host().monotonic_ms();
        self.spans.end(begun, now, rows, ended);
        if self.capabilities.watching() {
            self.timeline_moved();
        }
    }

    /// Tells the timeline which span is innermost now. Out of line, so a
    /// span's start and end keep no room for it on the stack, where a
    /// WebAssembly module has little (chunk E0).
    #[cold]
    #[inline(never)]
    fn timeline_moved(&self) {
        if let Some(watch) = self.capabilities.timeline() {
            watch.set_current(self.spans.innermost());
        }
    }

    /// Names what the span `begun` started is of, in the timeline when
    /// one is kept: `Todo.get`, `Todo.update` (chunk E0).
    #[cold]
    #[inline(never)]
    pub(crate) fn name_span(&self, begun: crate::spans::Begun, op: crate::store::StoreOp<'_>) {
        if let (Some(watch), Some(at)) = (self.capabilities.timeline(), begun.index()) {
            watch.name(at, crate::timeline::store_name(op));
        }
    }

    /// Whether this invocation keeps its timeline.
    pub(crate) fn watching(&self) -> bool {
        self.capabilities.watching()
    }

    /// Keeps this invocation's timeline from now on (area 17; chunk E0):
    /// what a test that keeps its trace for `--keep-failed` asks for. A
    /// host that keeps timelines keeps one for every invocation.
    pub fn keep_timeline(&mut self) {
        if self.capabilities.timeline().is_none() {
            let watch = crate::timeline::Watch::new(self.host());
            self.capabilities.set_timeline(Some(watch));
        }
    }

    /// A page calls several of the app's routes to be drawn, and is one
    /// request to whoever opens it, so from now on each default limit
    /// counts it once.
    pub(crate) fn counts_once(&mut self) {
        self.counts = Some(Vec::new());
    }

    pub(crate) fn has_counted(&self, key: &str) -> bool {
        let counts = self.counts.iter().flatten();
        counts.into_iter().any(|counted| counted == key)
    }

    pub(crate) fn set_counted(&mut self, key: String) {
        if let Some(counts) = &mut self.counts {
            counts.push(key);
        }
    }

    /// What the request being answered did, for the app's analytics.
    pub(crate) fn seen_mut(&mut self) -> Option<&mut crate::analytics::Seen> {
        self.seen.as_deref_mut()
    }

    /// Notes what this request does, from now on, for the app's analytics.
    pub(crate) fn watch_for_analytics(&mut self, day: i32) {
        self.seen = Some(Box::new(crate::analytics::Seen::on(day)));
    }

    pub(crate) fn take_seen(&mut self) -> Option<Box<crate::analytics::Seen>> {
        self.seen.take()
    }

    /// Each flag this request read, with the value it gave: `basket=true`.
    pub(crate) fn flags_read(&self) -> String {
        let started = self.started();
        let mut read: Vec<String> = self
            .flag_values
            .iter()
            .filter_map(|(at, _, value)| {
                let flag = started.flags().flag(*at)?;
                let place = (0u32..)
                    .zip(&flag.values)
                    .find(|(place, _)| crate::flags::value(flag, *place) == *value);
                Some(format!("{}={}", flag.name, place?.1))
            })
            .collect();
        read.sort_unstable();
        read.dedup();
        read.join(",")
    }

    /// What a request for a page has done so far.
    pub(crate) fn trail(&self) -> Option<&crate::http::reports::Trail> {
        self.trail.as_deref()
    }

    pub(crate) fn trail_mut(&mut self) -> Option<&mut crate::http::reports::Trail> {
        self.trail.as_deref_mut()
    }

    pub(crate) fn set_trail(&mut self, trail: Box<crate::http::reports::Trail>) {
        self.trail = Some(trail);
    }

    /// Keeps, from now on, what replaying a page's request needs and no
    /// more, unless a timeline is kept already.
    #[cold]
    #[inline(never)]
    pub(crate) fn keep_lean_timeline(&mut self) {
        if self.capabilities.timeline().is_none() {
            let watch = crate::timeline::Watch::lean(self.host());
            self.capabilities.set_timeline(Some(watch));
        }
    }

    /// The timeline being kept.
    pub(crate) fn watch(&self) -> Option<&crate::timeline::Watch> {
        self.capabilities.timeline()
    }

    /// The timeline kept so far, with who it ran as; `None` when none is
    /// kept. Never inlined, and boxed, so what asks for it keeps no room
    /// for one on its stack: a WebAssembly module's stack is small.
    #[inline(never)]
    pub fn timeline(&self) -> Option<Box<crate::timeline::Timeline>> {
        let watch = self.capabilities.timeline()?;
        if let Some(caller) = &self.caller {
            watch.set_caller(Some(caller));
        }
        Some(Box::new(watch.taken()))
    }

    /// Keeps in its timeline, under the write running now, the version a
    /// write made from an old copy expected and the one its record holds
    /// (area 6, "A change made from an old copy"; chunk E2).
    #[cold]
    #[inline(never)]
    pub(crate) fn timeline_version(&self, expected: i64, found: i64) {
        if let Some(watch) = self.capabilities.timeline() {
            watch.version(expected, found);
        }
    }

    /// Keeps the failure that ended the invocation in its timeline.
    #[cold]
    #[inline(never)]
    pub(crate) fn timeline_raised(&self, failure: &crate::Failure) {
        if let Some(watch) = self.capabilities.timeline() {
            watch.raised(failure);
        }
    }

    /// Keeps what a cache did for a route's display read (area 6, "Where a
    /// read comes from"; chunk E0b): in the timeline, when one is kept, for
    /// `jadpo why --query`, and in a test's record, so the executors are
    /// held to the same. Out of line, so a cache's read keeps no room for
    /// it on the stack.
    #[cold]
    #[inline(never)]
    pub(crate) fn cache_seen(
        &self,
        cache: &jadpo_std::caches::RouteCache,
        revision: Option<i64>,
        how: crate::timeline::CacheHow,
    ) {
        let key = cache
            .key
            .rsplit_once(' ')
            .map_or(cache.key.as_str(), |(key, _)| key);
        #[cfg(feature = "testing")]
        if let Some(record) = self.host().record() {
            record.push(crate::record::Entry::Cache(format!("{key} {}", how.word())));
        }
        if let Some(watch) = self.capabilities.timeline() {
            watch.cached(crate::timeline::Cached {
                key: key.to_string(),
                store: cache.store.clone(),
                keep_ms: cache.keep_ms,
                revision,
                how,
            });
        }
    }

    /// Keeps a route's values as it read them, for `jadpo test new
    /// --from` (chunk E0c).
    #[cold]
    #[inline(never)]
    pub(crate) fn timeline_route(
        &self,
        params: &[Option<jadpo_value::Value>],
        input: Option<&jadpo_value::Value>,
    ) {
        if let Some(watch) = self.capabilities.timeline() {
            watch.route_read(self.now(), params, input);
        }
    }

    /// Keeps each record a read gave, for `jadpo test new --from` (chunk
    /// E0c).
    #[cold]
    #[inline(never)]
    pub(crate) fn timeline_records(&self, plan: &jadpo_std::read::ReadPlan, value: &Value) {
        if let Some(watch) = self.capabilities.timeline() {
            watch.records_read(plan, value);
        }
    }

    /// Keeps what a provider call answered, for `jadpo test new --from`
    /// (chunk E0c).
    #[cold]
    #[inline(never)]
    pub(crate) fn timeline_called(&self, operation: String, answer: Result<Value, String>) {
        if let Some(watch) = self.capabilities.timeline() {
            watch.called(operation, answer);
        }
    }

    /// How many things this invocation's timeline has kept in order so
    /// far, or 0 when it keeps none: where a part of it starting now
    /// begins (chunk E6).
    pub(crate) fn timeline_seen(&self) -> usize {
        self.capabilities
            .timeline()
            .map_or(0, crate::timeline::Watch::seen_len)
    }

    /// The part of this invocation from span `from` and timeline entry
    /// `seen_from` as `jadpo watch` reads it, with `fields` added (chunk
    /// E6); `None` unless its host keeps timelines.
    #[cold]
    #[inline(never)]
    pub(crate) fn watched_part(
        &self,
        from: usize,
        seen_from: usize,
        fields: serde_json::Map<String, serde_json::Value>,
    ) -> Option<serde_json::Value> {
        if !self.host().keeps_timelines() {
            return None;
        }
        let timeline = self.timeline()?;
        let mut document = crate::timeline::document_of(
            self.spans.as_slice(),
            from,
            self.spans.dropped(),
            &timeline,
            seen_from,
            self.places,
        );
        crate::timeline::with_values(&mut document, &timeline, from);
        if let Some(object) = document.as_object_mut() {
            object.extend(fields);
        }
        Some(document)
    }

    /// Keeps the input of the span `begun` started, for `jadpo watch`
    /// (chunk E6), when its host keeps timelines.
    #[cold]
    #[inline(never)]
    pub(crate) fn timeline_input(&self, begun: crate::spans::Begun, args: &[Value]) {
        if let (Some(watch), Some(at)) = (self.capabilities.timeline(), begun.index()) {
            watch.input(at, args);
        }
    }

    /// Keeps what the span `begun` started gave, for `jadpo watch` (chunk
    /// E6), when its host keeps timelines.
    #[cold]
    #[inline(never)]
    pub(crate) fn timeline_output(&self, begun: crate::spans::Begun, value: &Value) {
        if let (Some(watch), Some(at)) = (self.capabilities.timeline(), begun.index()) {
            watch.output(at, value);
        }
    }

    /// Keeps what the call span `begun` started was answered with, as its
    /// provider sent it, for `jadpo watch` (chunk E6).
    #[cold]
    #[inline(never)]
    pub(crate) fn timeline_output_text(&self, begun: crate::spans::Begun, text: &str) {
        if let (Some(watch), Some(at)) = (self.capabilities.timeline(), begun.index()) {
            watch.output_text(at, text);
        }
    }

    /// Keeps a provider's request ID on the call span `begun` started
    /// (chunk O2).
    pub(crate) fn span_request_id(&mut self, begun: crate::spans::Begun, id: String) {
        self.spans.request_id(begun, id);
    }

    /// Keeps the span id the call span `begun` started was named by in
    /// its `traceparent` (chunk O8).
    pub(crate) fn span_sent_as(&mut self, begun: crate::spans::Begun, id: [u8; 8]) {
        self.spans.sent_as(begun, id);
    }

    /// Where the operation at `site` of the frame on top is, for its span:
    /// `None` at no site of its own ([`Frame::ENTRY`]), as a route's query
    /// the runtime reads on the route's behalf.
    pub(crate) fn span_frame(&self, site: u32) -> Option<Frame> {
        if site == Frame::ENTRY {
            return None;
        }
        self.frames.last().map(|top| Frame {
            callable: top.callable,
            site,
        })
    }

    /// Where the frame on top is, for the span of an outside call it
    /// makes, its site set where the call is ([`Ctx::at`]): `None` at no
    /// site, as a call the runtime makes on its own behalf.
    pub(crate) fn span_frame_here(&self) -> Option<Frame> {
        self.frames
            .last()
            .copied()
            .filter(|top| top.site != Frame::ENTRY)
    }

    /// What it has done so far, a span for each action, read, write and
    /// outside call in the order each started (chunk 10.3c).
    pub fn spans(&self) -> &crate::spans::Spans {
        &self.spans
    }

    /// What it has done so far, leaving it none: what a request's
    /// response carries to its host's observer.
    pub fn take_spans(&mut self) -> crate::spans::Spans {
        std::mem::take(&mut self.spans)
    }

    /// What its code has recorded through `telemetry.` so far (chunk O1).
    pub fn recorded(&self) -> &crate::telemetry::Recorded {
        &self.recorded
    }

    pub(crate) fn recorded_mut(&mut self) -> &mut crate::telemetry::Recorded {
        &mut self.recorded
    }

    /// What its code has recorded, leaving it none: what a request's
    /// response carries to its host's telemetry.
    pub fn take_recorded(&mut self) -> crate::telemetry::Recorded {
        std::mem::take(&mut self.recorded)
    }

    /// Keeps the steps a record's run reached as it closes (chunk 7.5f).
    pub(crate) fn push_steps(&mut self, steps: crate::steps::RunSteps) {
        self.shown.push(steps);
    }

    /// How many records' steps it has kept so far.
    pub(crate) fn steps_kept(&self) -> usize {
        self.shown.len()
    }

    /// Takes the steps the records it ran reached from the `from`th on,
    /// leaving those before: what a response, or a delivery's line in
    /// `jadpo dev`, shows (chunk 7.5f).
    pub fn take_steps(&mut self, from: usize) -> Vec<crate::steps::RunSteps> {
        if from >= self.shown.len() {
            return Vec::new();
        }
        self.shown.split_off(from)
    }

    /// The trace context of the work under way, when it has one.
    pub fn trace(&self) -> Option<crate::outbox::Trace> {
        self.background.trace()
    }

    /// Sets the trace context of the work under way.
    pub fn set_trace(&mut self, trace: Option<crate::outbox::Trace>) {
        self.background.set_trace(trace);
    }

    /// How many events led to the work under way.
    pub fn chain(&self) -> u32 {
        self.background.chain()
    }

    /// Bytes for a new trace or span id: the host's, or worked out from
    /// the seed and the clock, without drawing on what `random` gives, so
    /// tracing never changes a test's values (area 13).
    pub fn trace_bytes(&mut self, out: &mut [u8]) {
        let (now, chain) = (self.env.clock.now(), self.background.chain());
        self.capabilities.trace_bytes(now, chain, out);
    }

    /// A new trace, for a request that brings none.
    pub fn new_trace(&mut self) -> crate::outbox::Trace {
        let mut bytes = [0u8; 24];
        self.trace_bytes(&mut bytes);
        crate::outbox::Trace::from_bytes(bytes)
    }

    /// A new span of `trace`, for work it continues.
    pub fn new_span(&mut self, trace: crate::outbox::Trace) -> crate::outbox::Trace {
        let mut bytes = [0u8; 8];
        self.trace_bytes(&mut bytes);
        if bytes == [0; 8] {
            bytes[7] = 1;
        }
        trace.child(bytes)
    }

    /// The signed-in caller of the request being answered, when there is
    /// one (area 8).
    pub fn caller(&self) -> Option<&Caller> {
        self.caller.as_ref()
    }

    /// The address the request being answered counts as: what the default
    /// rate limits count, and what its request line and timeline show.
    pub fn client(&self) -> Option<&str> {
        self.client.as_deref()
    }

    /// Sets the address the request being answered counts as.
    pub fn set_client(&mut self, client: Option<String>) {
        self.client = client;
    }

    /// What the request being answered brought from outside about its
    /// trace (chunk O2).
    pub fn outside(&self) -> Option<&crate::telemetry::incoming::Outside> {
        self.outside.as_deref()
    }

    pub fn outside_mut(&mut self) -> &mut crate::telemetry::incoming::Outside {
        self.outside.get_or_insert_with(Box::default)
    }

    /// Takes what the request being answered brought from outside, leaving
    /// nothing.
    pub fn take_outside(&mut self) -> crate::telemetry::incoming::Outside {
        self.outside
            .take()
            .map(|outside| *outside)
            .unwrap_or_default()
    }

    /// Continues the trace context the request named, once its caller,
    /// `caller`, is known to be one `telemetry: { trusted_apps: }` lists (chunk O2):
    /// the request's trace becomes a new span of it, in place of the trace
    /// of its own it started, and the link to it goes.
    pub fn continue_trusted(
        &mut self,
        plan: Option<&jadpo_std::telemetry::TelemetryPlan>,
        caller: &Caller,
    ) {
        let Some(named) = self
            .outside
            .as_ref()
            .and_then(|outside| outside.named.filter(|_| outside.continued.is_none()))
        else {
            return;
        };
        if !crate::telemetry::incoming::trusted(plan, caller) {
            return;
        }
        let continued = self.new_span(named);
        self.set_trace(Some(continued));
        self.outside_mut().continued = Some(continued);
    }

    /// The cookie binding a `same_browser:` magic link to the browser the
    /// request being answered came from, when it sent one.
    pub fn sign_in_cookie(&self) -> Option<&str> {
        self.sign_in_cookie.as_deref()
    }

    /// Sets the cookie binding a magic link to the request's browser.
    pub fn set_sign_in_cookie(&mut self, cookie: Option<String>) {
        self.sign_in_cookie = cookie;
    }

    /// The cookie binding an OAuth client's request to the browser the
    /// request being answered came from, when it sent one.
    pub fn oauth_cookie(&self) -> Option<&str> {
        self.oauth_cookie.as_deref()
    }

    /// Sets the cookie binding an OAuth client's request to the request's
    /// browser.
    pub fn set_oauth_cookie(&mut self, cookie: Option<String>) {
        self.oauth_cookie = cookie;
    }

    /// Gives the test passkey, by its device's number, that the next
    /// request a route test makes to a route with `confirm:` is confirmed
    /// with, and where `test_passkeys.confirm` was called (chunk R1).
    pub fn set_confirming(&mut self, device: u32, site: u32) {
        self.confirming = Some((device, site));
    }

    /// The test passkey `test_passkeys.confirm` gave, once.
    pub fn take_confirming(&mut self) -> Option<(u32, u32)> {
        self.confirming.take()
    }

    /// Gives the next request a generated test sends its caller and what
    /// its route answers with (area 13, "Tests generated for each route"). Only `jadpo
    /// test` gives one, so a deployable, built without `testing`, can't.
    #[cfg(feature = "testing")]
    pub fn set_generated(&mut self, generated: Generated) {
        self.generated = Some(generated);
    }

    /// The caller a generated test's request is answered as, in place of
    /// one it signs in, once.
    pub fn take_admitted(&mut self) -> Option<Caller> {
        if let Some(caller) = self.admitted.take() {
            return Some(caller);
        }
        self.generated.as_mut()?.caller.take()
    }

    /// Gives the tool an MCP endpoint calls next the caller it signed in
    /// (area 7, "Actions as tools for agents"), in place of one the tool's
    /// route would sign in.
    pub(crate) fn admit(&mut self, caller: Caller) {
        self.admitted = Some(caller);
    }

    /// What a generated test's request is answered with in place of what
    /// its route runs, once.
    pub fn take_forced(&mut self) -> Option<Forced> {
        self.generated.as_mut()?.forced.take()
    }

    /// Whether a generated test's request answers with what it forces,
    /// so a confirmation it would need is taken as given.
    pub fn forcing(&self) -> bool {
        self.generated
            .as_ref()
            .is_some_and(|generated| generated.forced.is_some())
    }

    /// Keeps why a sign-in was refused, for the request's log line.
    pub fn refuse_sign_in(&mut self, refused: SignInRefused) {
        self.sign_in_refused = Some(refused);
    }

    /// Why a sign-in was refused while answering the request, once.
    pub fn take_sign_in_refused(&mut self) -> Option<SignInRefused> {
        self.sign_in_refused.take()
    }

    /// Records what the running action did to a magic link's binding
    /// cookie; `false` outside an action.
    pub fn binding(&mut self, binding: Binding) -> bool {
        match &mut self.boundary {
            Some(boundary) => {
                boundary.set_binding(binding);
                true
            }
            None => false,
        }
    }

    /// Whether the running action has asked for a magic link, whose row
    /// its transaction holds until it ends.
    pub fn asked_sign_in(&self) -> bool {
        self.boundary
            .as_ref()
            .is_some_and(|boundary| boundary.asked_sign_in())
    }

    /// Records that the running action asked for a magic link.
    pub fn ask_sign_in(&mut self) {
        if let Some(boundary) = &mut self.boundary {
            boundary.ask_sign_in();
        }
    }

    /// Takes the running action's boundary away, for work that must run
    /// in a transaction of its own while it waits, such as
    /// `on_first_sign_in:`'s action (area 8); [`Ctx::give_boundary`] puts
    /// it back.
    pub(crate) fn take_boundary(&mut self) -> Option<Boundary> {
        self.boundary.take()
    }

    pub(crate) fn give_boundary(&mut self, boundary: Option<Boundary>) {
        self.boundary = boundary;
    }

    /// The store called `store`, for a transaction or a statement beside
    /// whatever the work has open: the running action's own transaction,
    /// its snapshots of other stores, and those of one that waits.
    #[track_caller]
    pub(crate) fn beside(&self, store: &str) -> Option<Beside<'p>> {
        let database = self.capabilities.database(store)?;
        Some(Beside::new(database, self.capabilities.held().here()))
    }

    /// Sets the request's signed-in caller, for what a route runs; the
    /// policy compiled into each statement applies to it (area 9). Whoever
    /// signed in, or no one, it is never the system.
    pub fn set_caller(&mut self, caller: Option<Caller>) {
        if caller.is_some() && self.capabilities.watching() {
            self.timeline_caller(caller.as_ref());
        }
        self.caller = caller;
        self.background.set_system(None);
        self.unpoliced = false;
    }

    /// Keeps who signed in in the timeline as they do, since the request's
    /// caller is cleared before its timeline is handed on (chunk E0b).
    #[cold]
    #[inline(never)]
    fn timeline_caller(&self, caller: Option<&Caller>) {
        if let (Some(watch), Some(caller)) = (self.capabilities.timeline(), caller) {
            watch.set_caller(Some(caller));
        }
    }

    /// Runs what follows with no caller and without policy: a call a test,
    /// fixture or seed makes without passing a caller, which proves
    /// behaviour and data, as a route test or a call with a caller proves
    /// policy (areas 9 and 13). Nothing a request runs does this.
    pub fn set_unpoliced(&mut self) {
        self.caller = None;
        self.background.set_system(None);
        self.unpoliced = true;
    }

    /// The system, when what runs is a schedule's or a subscriber's work
    /// (area 12); `None` for everything a request or a test's call runs.
    pub fn system(&self) -> Option<System> {
        self.background.system()
    }

    /// Runs what follows as the system, with no signed-in caller and with
    /// policy: only the runner does this ([`crate::runner`]), so nothing
    /// outside the runtime, a request least of all, can.
    pub(crate) fn become_system(&mut self, system: System) {
        self.caller = None;
        self.background.set_system(Some(system));
        self.unpoliced = false;
    }

    /// Who runs what follows, to put back with [`Ctx::restore_runner`]
    /// once the runner's work inside it is done.
    pub(crate) fn runner(&self) -> (Option<Caller>, Option<System>, bool) {
        (
            self.caller.clone(),
            self.background.system(),
            self.unpoliced,
        )
    }

    pub(crate) fn restore_runner(
        &mut self,
        (caller, system, unpoliced): (Option<Caller>, Option<System>, bool),
    ) {
        self.caller = caller;
        self.background.set_system(system);
        self.unpoliced = unpoliced;
    }

    /// Leaves `work` to run after the response: the runner runs it, in
    /// the background on a deployable (`Host::defer`), or at once for a
    /// route that waits for it (chunk 6.1a).
    pub fn defer(&mut self, work: Deferred) {
        self.background.defer(work);
    }

    /// The work left for after the response, in the order it was left.
    pub fn deferred(&self) -> &[Deferred] {
        self.background.deferred()
    }

    /// Takes the work left for after the response.
    pub fn take_deferred(&mut self) -> Vec<Deferred> {
        self.background.take_deferred()
    }

    /// Rolls back every action this invocation runs in a boundary of its
    /// own where it would commit, so nothing it writes is kept and nothing
    /// it emits is delivered: what `jadpo call --rollback` runs an action
    /// in (area 17, "Writes, on your machine only"; chunk E0d). The action
    /// runs as it always does up to its commit, its outbox written in its
    /// transaction, so the timeline shows what it would have kept.
    pub fn roll_back_actions(&mut self) {
        self.rolls_back = true;
    }

    /// Whether actions roll back where they would commit
    /// ([`Ctx::roll_back_actions`]).
    pub(crate) fn rolls_back(&self) -> bool {
        self.rolls_back
    }

    /// Whether statements leave their policy out ([`Ctx::set_unpoliced`]).
    pub fn unpoliced(&self) -> bool {
        self.unpoliced
    }

    /// The scope-tokens the caller's token carries, when its way in
    /// narrows it (area 9, "Scopes"; chunk N2); `None` for a caller scopes
    /// don't touch, the system and no one.
    pub fn narrowed(&self) -> Option<&[String]> {
        self.caller.as_ref()?.scopes.as_deref()
    }

    /// The value of part `part` of the caller, for the policy compiled into
    /// a statement: the signed-in user's or service's `id`, `NULL` for
    /// anyone else, whether anyone is signed in, whether the system runs
    /// it, and the tenant the system is limited to, `NULL` when it isn't.
    pub fn caller_param(&self, part: jadpo_std::policy::CallerPart) -> SqlValue {
        use jadpo_std::policy::CallerPart;
        let held = self.caller.as_ref().and_then(|caller| match &caller.value {
            Value::Record(record) => Some((record.ty.to_string(), record.get("id").cloned()?)),
            _ => None,
        });
        match part {
            CallerPart::System => SqlValue::Bool(self.background.system().is_some()),
            CallerPart::SystemTenant => {
                match self.background.system().and_then(|system| system.tenant) {
                    Some(tenant) => SqlValue::Uuid(tenant),
                    None => SqlValue::Null(SqlType::Uuid),
                }
            }
            CallerPart::Signed => SqlValue::Bool(held.is_some()),
            CallerPart::SignInMethod => {
                match self.caller.as_ref().and_then(|c| c.sign_in.clone()) {
                    Some(method) => SqlValue::Text(method),
                    None => SqlValue::Null(SqlType::Text),
                }
            }
            CallerPart::MultiFactor => SqlValue::Bool(
                self.caller
                    .as_ref()
                    .is_some_and(|caller| caller.multi_factor),
            ),
            CallerPart::Scopes => match self.narrowed() {
                Some(scopes) => SqlValue::Text(scopes.join(" ")),
                None => SqlValue::Null(SqlType::Text),
            },
            CallerPart::User | CallerPart::Service => {
                let wanted = if part == CallerPart::User {
                    jadpo_std::http::PrincipalKind::User
                } else {
                    jadpo_std::http::PrincipalKind::Service
                };
                match held {
                    Some((ty, id)) if ty == wanted.type_name() => {
                        crate::to_sql(&id, SqlType::Uuid).unwrap_or(SqlValue::Null(SqlType::Uuid))
                    }
                    _ => SqlValue::Null(SqlType::Uuid),
                }
            }
        }
    }

    /// Fills `out` with random bytes: in a replayed run, the next bytes the
    /// recorded run was given; otherwise the host's, or under a seed (a
    /// test's) from a generator the seed starts, so a test reproduces.
    /// While recording, what it gives is kept. `false` when there is none
    /// to give, a replay that has run out included: never a weaker source.
    /// What `random` gives and the tokens signing in makes come from here
    /// (areas 8 and 19).
    pub fn random_bytes(&mut self, out: &mut [u8]) -> bool {
        self.capabilities.random_bytes(out)
    }

    /// Fills `out` with random bytes a credential is made of (a session's
    /// or an API token's, a service key's, a CSRF token's; area 8): the
    /// host's, or under a seed the seed's, as [`Ctx::random_bytes`] gives,
    /// but never kept on a recording's tape nor taken from a replayed one,
    /// so a recording never holds what would sign someone in (area 17,
    /// chunk 5.5r2). A replayed run makes a fresh credential, and the
    /// draws around it still replay in order.
    pub fn secret_random_bytes(&mut self, out: &mut [u8]) -> bool {
        self.capabilities.secret_random_bytes(out)
    }

    /// Keeps the random bytes the invocation is given and its outside
    /// calls' answers from now on, for [`Ctx::recorded_run`]: what a recorded
    /// run replays (area 17).
    pub fn record_run(&mut self) {
        self.capabilities.record();
    }

    /// What was kept since [`Ctx::record_run`]; `None` when not recording. It
    /// can hold tokens and personal data, so it never leaves the process
    /// except as area 17's recording does.
    pub fn recorded_run(&self) -> Option<&crate::capability::Recording> {
        self.capabilities.recorded()
    }

    /// Gives `bytes`, a production request's random bytes, to the request
    /// this context answers next, once its route is found: what `jadpo
    /// replay` gives the request its test sends, whose fixtures draw as
    /// any test's do (area 17, "Replaying a production request"; chunk
    /// E1b). Its outside calls stay the test's fakes'.
    pub fn replay_random_on_request(&mut self, bytes: Vec<u8>) {
        self.capabilities.replay_random_on_request(bytes);
    }

    /// Gives `recording`, a recorded run's, as the invocation's random
    /// bytes and its outside calls' answers, in order, so it makes the
    /// same tokens, codes and shuffles and no call leaves the process;
    /// once the bytes run out it has no randomness to give, and a call the
    /// recording doesn't have next is refused (area 17).
    pub fn replay_run(&mut self, recording: crate::capability::Recording) {
        self.capabilities.replay(recording);
    }

    /// Records what the running action did to the request's session;
    /// `false` outside an action.
    pub fn session(&mut self, effect: SessionEffect) -> bool {
        match &mut self.boundary {
            Some(boundary) => {
                boundary.set_session(effect);
                true
            }
            None => false,
        }
    }

    /// Records that the running action issued an API token or a service
    /// key; `false` outside an action.
    pub fn issued(&mut self) -> bool {
        match &mut self.boundary {
            Some(boundary) => {
                boundary.set_issued();
                true
            }
            None => false,
        }
    }

    pub fn places(&self) -> &'p Places {
        self.places
    }

    pub fn host(&self) -> &'p dyn Host {
        self.capabilities.host()
    }

    /// The address of the service Jadpo runs for `connection`, as the host
    /// that started it hands it over (chunk K11).
    pub fn service_address(&self, connection: &str) -> Option<String> {
        self.host().service_address(connection)
    }

    pub fn env(&self) -> &Env {
        &self.env
    }

    /// Moves a test's clock on by `by` milliseconds (area 13, "Controlling
    /// time"): what the next call reads, never one already running. `false`
    /// for a move backwards.
    pub fn advance_clock(&mut self, by: i64) -> bool {
        match self.env.clock.advanced(by) {
            Some(clock) => {
                self.env.clock = clock;
                true
            }
            None => false,
        }
    }

    // --- frames -----------------------------------------------------------

    /// How many frames the stack holds.
    pub fn depth(&self) -> usize {
        self.frames.len()
    }

    /// Enters `callable`, called from `site` of the current frame. Past
    /// [`MAX_DEPTH`] frames it is the `recursion_limit` fault, at that site,
    /// and in a WebAssembly module so it is with less than
    /// [`crate::WASM_STACK_RESERVE`] of its own stack left, so frames too
    /// large for it stop there rather than write past its end.
    pub fn enter(&mut self, callable: u32, site: u32) -> Result<(), Box<Fault>> {
        if self.frames.len() >= MAX_DEPTH || stack_low() {
            return Err(self.fault(FaultKind::RecursionLimit, site));
        }
        self.at(site);
        self.frames.push(Frame {
            callable,
            site: Frame::ENTRY,
        });
        if let Some(paths) = &mut self.paths {
            paths.enter(callable, site);
        }
        Ok(())
    }

    /// Leaves the current callable, which ran to its end or returned.
    pub fn leave(&mut self) {
        self.frames.pop();
        if let Some(paths) = &mut self.paths {
            paths.leave(None);
        }
    }

    /// Leaves the current callable, which stopped at the site it is at: a
    /// failure or a fault raised there, or one a call there stopped with.
    pub fn leave_stopped(&mut self) {
        let site = self.frames.last().map_or(Frame::ENTRY, |frame| frame.site);
        self.frames.pop();
        if let Some(paths) = &mut self.paths {
            paths.leave(Some(site));
        }
    }

    // --- paths ------------------------------------------------------------

    /// From here on, the path each body entered takes is kept, for a
    /// test's record (docs/compiler-runtime.md §2.5, "Differential test";
    /// chunk 9.3).
    pub fn track_paths(&mut self) {
        self.paths.get_or_insert_with(Box::default).track_test();
    }

    /// Whether the paths its bodies take are kept: for a test's record, or
    /// for the request being answered.
    pub fn tracks_paths(&self) -> bool {
        self.paths.as_ref().is_some_and(|paths| paths.tracking())
    }

    /// The current frame took a branch, left through a `return` or worked
    /// out an `and`'s right side, which adds `increment` to region
    /// `region`'s path number (`jadpo_graph::paths::Edge`).
    pub fn branch(&mut self, region: u32, increment: u64) {
        if let Some(paths) = &mut self.paths {
            paths.branch(region, increment);
        }
    }

    /// A turn of the current frame's region `region` starts: a `for`'s
    /// body's, or an inline function's.
    pub fn turn(&mut self, region: u32) {
        if let Some(paths) = &mut self.paths {
            paths.turn(region);
        }
    }

    /// A turn of the current frame's region `region` ran to its end.
    pub fn turned(&mut self, region: u32) {
        if let Some(paths) = &mut self.paths {
            paths.turned(region);
        }
    }

    /// Region `region`'s way so far ends as a segment after statement
    /// `site`, the rest numbered from 0 (`jadpo_graph::paths::Paths::cuts`).
    pub fn cut(&mut self, region: u32, site: u32) {
        if let Some(paths) = &mut self.paths {
            paths.cut(region, site);
        }
    }

    /// From here on, the path of the request being answered is recorded
    /// (area 16, "Path IDs"; chunk E1): it took route `route` of the
    /// table's `routes`, keyed `key`, whose action, when it runs one, is
    /// callable `root`.
    #[inline(never)]
    pub fn record_path(&mut self, route: u32, routes: u32, key: &str, root: Option<u32>) {
        self.paths
            .get_or_insert_with(Box::default)
            .request
            .start(route, routes, key, root);
    }

    /// The path of the request being answered, written with each
    /// callable's shape once its action has ended, and kept: `None` for a
    /// request that took no route.
    #[inline(never)]
    pub fn finish_path(
        &mut self,
        shapes: &[jadpo_std::path_ids::Shape],
    ) -> Option<Box<crate::path_ids::PathId>> {
        self.paths.as_mut()?.request.finish(shapes)
    }

    /// The path of the request being answered, once it is written.
    pub fn path_id(&self) -> Option<&crate::path_ids::PathId> {
        self.paths.as_ref()?.request.written()
    }

    /// Keeps the path of the request just answered by route `route` with
    /// `status` and `code` for a test, when the test keeps its record
    /// (chunk E1) or its requests (chunk E1b), and forgets it for the next
    /// request.
    #[inline(never)]
    pub fn keep_request_path(&mut self, route: &str, status: u16, code: Option<&str>) {
        if let Some(paths) = &mut self.paths {
            let keep = paths.keeps_requests();
            paths.request.answered(route, (status, code), keep);
        }
    }

    /// The request being answered has found its route: random bytes a
    /// replay gave it are drawn from now on (chunk E1b).
    pub(crate) fn request_found(&mut self) {
        self.capabilities.request_found();
    }

    /// Keeps each request this context answers, with its path and how it
    /// was answered, for a test's path coverage (area 17, "Coverage by
    /// path"; chunk E1b).
    pub fn keep_requests(&mut self) {
        self.paths.get_or_insert_with(Box::default).keep_requests = true;
    }

    /// Each request a test kept, with its path, in order.
    pub fn request_paths(&self) -> &[crate::path_ids::RequestRun] {
        self.paths
            .as_ref()
            .map_or(&[], |paths| paths.request.kept())
    }

    /// Every path its bodies took, each open frame closed first; nothing
    /// when they aren't kept.
    pub fn paths_taken(&mut self) -> Vec<crate::paths::Taken> {
        self.paths
            .as_mut()
            .and_then(|paths| paths.test.as_mut())
            .map(|log| log.taken())
            .unwrap_or_default()
    }

    /// An operation is about to run an inline function: `false`, and
    /// nothing counted, when [`crate::MAX_INLINE_DEPTH`] are running
    /// already, which the operation's site raises as the `recursion_limit`
    /// fault; otherwise it counts until [`Ctx::inline_end`].
    pub fn inline_begin(&mut self) -> bool {
        if self.inline >= crate::MAX_INLINE_DEPTH {
            return false;
        }
        self.inline += 1;
        true
    }

    /// The operation [`Ctx::inline_begin`] let run its inline function has
    /// ended.
    pub fn inline_end(&mut self) {
        self.inline = self.inline.saturating_sub(1);
    }

    /// Moves the current frame to `site`.
    pub fn at(&mut self, site: u32) {
        if let Some(top) = self.frames.last_mut() {
            top.site = site;
        }
    }

    /// The frames, innermost first.
    pub fn frames(&self) -> Vec<Frame> {
        self.frames.iter().rev().copied().collect()
    }

    /// A fault at `site` of the current frame, with the stack.
    pub fn fault(&mut self, kind: FaultKind, site: u32) -> Box<Fault> {
        self.at(site);
        Box::new(Fault {
            kind,
            frames: self.frames(),
        })
    }

    /// `failure`, raised at `site` of the current frame.
    pub fn fail(&mut self, mut failure: Failure, site: u32) -> Box<Failure> {
        self.at(site);
        failure.frames = self.frames();
        Box::new(failure)
    }

    // --- recording an assertion -------------------------------------------

    /// An `assert` starts working out its condition in the current frame:
    /// from here until [`Ctx::assertion_end`], the values its frame's
    /// expressions give are kept for the report if it fails.
    pub fn assertion_begin(&mut self) {
        self.recording = self.frames.last().map(|frame| Recording {
            callable: frame.callable,
            depth: self.frames.len(),
            values: Vec::new(),
            paused: 0,
        });
    }

    /// Whether a value the current frame works out now is one of the
    /// condition's parts.
    pub fn recording(&self) -> bool {
        self.recording
            .as_ref()
            .is_some_and(|recording| recording.paused == 0 && recording.depth == self.frames.len())
    }

    /// Keeps the value site `site` of the current frame gave, when it is
    /// one of the condition's parts.
    pub fn record(&mut self, site: u32, value: &Value) {
        if self.recording()
            && let Some(recording) = &mut self.recording
        {
            recording.values.push((site, value.clone()));
        }
    }

    /// An inline function runs: its values are per item, so none is kept
    /// until [`Ctx::resume_recording`].
    pub fn pause_recording(&mut self) {
        if let Some(recording) = &mut self.recording {
            recording.paused += 1;
        }
    }

    pub fn resume_recording(&mut self) {
        if let Some(recording) = &mut self.recording {
            recording.paused = recording.paused.saturating_sub(1);
        }
    }

    /// The `assert` is done: the parts it recorded, each site once, in the
    /// order their anchors are written.
    pub fn assertion_end(&mut self) -> Vec<Part> {
        let Some(recording) = self.recording.take() else {
            return Vec::new();
        };
        let sites = self
            .places
            .callable(recording.callable)
            .map(|callable| callable.sites.as_slice())
            .unwrap_or_default();
        let mut seen = std::collections::HashSet::new();
        let mut parts: Vec<Part> = Vec::new();
        for (site, value) in recording.values {
            let Some(place) = sites.get(site as usize) else {
                continue;
            };
            if !seen.insert(site) {
                continue;
            }
            parts.push(Part {
                start: place.start,
                end: place.end,
                anchor: place.anchor,
                value,
            });
        }
        parts.sort_by_key(|part| (part.anchor, std::cmp::Reverse(part.end)));
        parts
    }

    /// The `assert` at `site` of the current frame didn't hold.
    pub fn assertion_failed(&mut self, site: u32, detail: AssertionDetail) -> Box<Assertion> {
        self.at(site);
        Box::new(Assertion {
            frames: self.frames(),
            detail,
            parts: Vec::new(),
        })
    }

    // --- the action boundary ----------------------------------------------

    /// The tokens the `ai` calls of the request being answered have used.
    pub(crate) fn ai_spent(&self) -> u64 {
        if self.ai_spent.0 == self.actions {
            self.ai_spent.1
        } else {
            0
        }
    }

    /// Counts `tokens` against the request being answered.
    pub(crate) fn add_ai_spent(&mut self, tokens: u64) {
        if self.ai_spent.0 != self.actions {
            self.ai_spent = (self.actions, 0);
        }
        self.ai_spent.1 = self.ai_spent.1.saturating_add(tokens);
    }

    /// How many actions this invocation has run in a boundary of their
    /// own: each action or fixture a test calls opens one, and an action it
    /// calls joins it.
    pub fn actions(&self) -> u32 {
        self.actions
    }

    /// Whether an action is running: its boundary is open.
    pub fn in_action(&self) -> bool {
        self.boundary.is_some()
    }

    /// Whether the running action has a transaction open: it has read or
    /// written since its boundary opened, or since an outside call closed
    /// what it had only read. No outside call goes out then (area 6,
    /// "Outside calls hold no transaction"; chunks 7.0c and 7.4).
    pub fn transaction_open(&self) -> bool {
        self.boundary
            .as_ref()
            .is_some_and(Boundary::has_transaction)
    }

    /// The level the running action's transaction begins, or began, at;
    /// `None` outside an action.
    pub fn isolation(&self) -> Option<Isolation> {
        self.boundary.as_ref().map(Boundary::isolation)
    }

    /// The running action's boundary, while one is open.
    pub(crate) fn boundary(&self) -> Option<&Boundary> {
        self.boundary.as_ref()
    }

    pub(crate) fn boundary_mut(&mut self) -> Option<&mut Boundary> {
        self.boundary.as_mut()
    }

    /// Opens a boundary whose transaction begins at `isolation`, in
    /// `store` when a plan names it, otherwise in the first store it uses.
    pub(crate) fn open_boundary(&mut self, isolation: Isolation, store: Option<String>) {
        self.boundary = Some(Boundary::new(isolation, store));
    }

    /// Closes the running action's boundary, giving back what it holds.
    pub(crate) fn close_boundary(&mut self) -> Boundary {
        self.boundary.take().unwrap_or_default()
    }

    /// Counts an action that opens a boundary of its own, and says whether
    /// it is to hold its commit ([`Ctx::hold`]), which only it is.
    pub(crate) fn own_boundary(&mut self) -> bool {
        self.actions += 1;
        std::mem::take(&mut self.hold)
    }

    /// Keeps what a held boundary left open, for [`Ctx::take_held`].
    pub(crate) fn keep_held(&mut self, held: Held) {
        self.held = Some(held);
    }

    /// Gives the invocation its own values for some settings, by their
    /// numbers in the plan: what a test's `config:` says (area 13), read
    /// instead of the values the application started with.
    pub fn set_settings(&mut self, settings: Vec<(u32, Value)>) {
        self.settings = settings;
    }

    /// Gives the invocation a test's `flags:`, by flag and value number
    /// (area 16): each read instead of what the flags' state gives.
    pub fn set_test_flags(&mut self, flags: Vec<(u32, u32)>) {
        self.test_flags = flags;
    }

    /// `flags.<name>`, flag number `at`, worked out for the caller (area
    /// 16, "Who gets which value"): a test's own value, else what the state
    /// the operation's first flag fixed gives the signed-in user, or
    /// everyone else's value for a service, the system or no one. Worked
    /// out once per operation, and never failing: a flag no state names
    /// gives its `default:`. `None` for a number no flag has.
    pub fn flag(&mut self, at: u32) -> Option<Value> {
        self.flag_for(at, None)
    }

    /// `flags.<name>(<tenant>)`, flag number `at` read for the tenant whose
    /// `id` is `tenant` (area 16, "A flag for each tenant"; chunk B17): on
    /// a flag decided by tenant, what the state gives that tenant, whoever
    /// is calling, so everyone in it and the background work done for it
    /// get one value; a test's own value is every tenant's. With no tenant
    /// a flag decided by tenant gives everyone's value. Worked out once per
    /// operation for each tenant.
    pub fn flag_for(&mut self, at: u32, tenant: Option<&Value>) -> Option<Value> {
        let tenant = crate::flags::tenant_of(tenant);
        if let Some((_, _, value)) = self
            .flag_values
            .iter()
            .find(|(number, kept, _)| *number == at && *kept == tenant)
        {
            return Some(value.clone());
        }
        let started = self.started();
        let flag = started.flags().flag(at)?;
        let place = match self.test_flags.iter().find(|(number, _)| *number == at) {
            Some((_, place)) => *place,
            None => {
                let state = self
                    .flag_state
                    .get_or_insert_with(|| started.flags().state());
                let state = std::rc::Rc::clone(state);
                let key = if flag.by_tenant {
                    tenant.clone()
                } else {
                    crate::flags::user_of(self.caller.as_ref())
                };
                let visit = match state.trying(at, flag) {
                    true => crate::analytics::visit(self),
                    false => None,
                };
                let given = visit.and_then(|visit| state.try_out(at, flag, key.as_deref(), &visit));
                if let Some(version) = given {
                    crate::analytics::gave(self, at, version);
                }
                given.unwrap_or_else(|| state.choose(at, flag, key.as_deref()))
            }
        };
        let value = crate::flags::value(flag, place);
        self.flag_values.push((at, tenant, value.clone()));
        Some(value)
    }

    /// The headers a route test's earlier request signed `who` in with,
    /// kept as a browser keeps its cookie (area 13; chunk A11).
    pub(crate) fn signed_in(
        &self,
        who: &crate::http::identity::SignedInAs,
    ) -> Option<Vec<(String, String)>> {
        self.signed_in
            .iter()
            .find(|(kept, _)| kept == who)
            .map(|(_, headers)| headers.clone())
    }

    /// Keeps the headers a route test's request signed `who` in with, for
    /// that caller's later requests in the same test.
    pub(crate) fn keep_signed_in(
        &mut self,
        who: crate::http::identity::SignedInAs,
        headers: Vec<(String, String)>,
    ) {
        self.signed_in.push((who, headers));
    }

    /// The value setting number `at` has in this invocation, read one way
    /// wherever a setting is read (chunk 7.9e): its own, a test's
    /// `config:` (area 13), else the one its program started with. `None`
    /// when neither gives one, and for a secret, which code never reads.
    /// Notes that the person of `entity` with `id` was erased (area 15).
    pub(crate) fn note_erased(&mut self, entity: String, id: String) {
        self.erased.push((entity, id));
    }

    /// Keeps that the person of `entity` with `id` was erased, for its
    /// access record and what a test checks, once the action commits.
    pub(crate) fn erasing(&mut self, entity: &str, id: &str) {
        let erased = crate::boundary::Erased {
            entity: entity.to_string(),
            id: id.to_string(),
            fields: crate::logging::erased(self, entity, id),
        };
        match self.boundary.as_mut() {
            Some(boundary) => boundary.erased_on_commit(erased),
            None => crate::boundary::confirm_erased(self, vec![erased]),
        }
    }

    /// Keeps, in a test, the events a step that committed kept.
    pub(crate) fn note_emitted(&mut self, emitted: Vec<(String, Value)>) {
        let span = self.spans.innermost();
        self.emitted_in
            .extend(std::iter::repeat_n(span, emitted.len()));
        self.emitted.extend(emitted);
    }

    /// The span each event [`Ctx::emitted`] holds was emitted in, by its
    /// place in [`Ctx::spans`], in the same order (chunk W3).
    pub fn emitted_in(&self) -> &[Option<u32>] {
        &self.emitted_in
    }

    /// In a test, every event its committed steps kept so far, by its
    /// type's identity key, in the order they committed (area 13).
    pub fn emitted(&self) -> &[(String, Value)] {
        &self.emitted
    }

    /// Who this run has erased so far, each once.
    pub(crate) fn take_erased(&mut self) -> Vec<(String, String)> {
        let mut seen = std::mem::take(&mut self.erased);
        seen.sort();
        seen.dedup();
        seen
    }

    pub fn setting(&self, at: u32) -> Option<&Value> {
        self.settings
            .iter()
            .find(|(number, _)| *number == at)
            .map(|(_, value)| value)
            .or_else(|| self.started.as_deref()?.setting(at))
    }

    /// The values of the settings numbered `numbers` in this invocation,
    /// each read as [`Ctx::setting`] reads it: what a call's site hands the
    /// part of the runtime that makes its request, its address's and its
    /// model's settings among them. One no value reached is left out.
    pub fn settings_of(&self, numbers: impl IntoIterator<Item = u32>) -> Vec<(u32, Value)> {
        numbers
            .into_iter()
            .filter_map(|at| Some((at, self.setting(at)?.clone())))
            .collect()
    }

    /// `clock.now`: the time the invocation's clock reads, in milliseconds
    /// since 1970-01-01T00:00:00Z. A test's clock is fixed (area 13); the
    /// same source fills generated fields and a query's `clock.now`.
    pub fn now(&self) -> i64 {
        self.env.clock.now()
    }

    /// Sets the request being answered to run out of time `millis` from
    /// now on the host's monotonic clock, or with `None` to have no
    /// deadline. A host without that clock, as a test's, sets none.
    pub fn set_deadline(&mut self, millis: Option<u64>) {
        let host = self.capabilities.host();
        self.deadline =
            millis.and_then(|millis| host.monotonic_ms().map(|now| now.saturating_add(millis)));
    }

    /// Whether the invocation answers a request with a deadline: then an
    /// executor gives the thread back as it checks the deadline
    /// ([`crate::yield_now`]), so other requests the thread serves carry on.
    pub fn has_deadline(&self) -> bool {
        self.deadline.is_some()
    }

    /// When, on the host's monotonic clock, the invocation's time is up:
    /// the request's deadline, or what background work's budget leaves it
    /// ([`Ctx::set_deadline`]); `None` with none. A call never waits to be
    /// sent again past it (chunk 7.9d).
    pub(crate) fn deadline_at(&self) -> Option<u64> {
        self.deadline
    }

    /// Whether the request's deadline has passed: what an executor checks
    /// as it runs work that never waits, and the route once its work ends
    /// (area 7, "Time limits").
    pub fn out_of_time(&self) -> bool {
        let host = self.capabilities.host();
        self.deadline
            .is_some_and(|at| host.monotonic_ms().is_some_and(|now| now >= at))
    }

    /// The running action's transaction in `store`, begun at the first
    /// store operation at the action's isolation level (area 6): every
    /// action it calls joins it. Outside an action there is none, and an
    /// action writes one store (area 5), so asking to write a second is a
    /// fault.
    pub async fn transaction(&mut self, store: &str) -> Result<&mut dyn Transaction, StoreError> {
        let Some(boundary) = &mut self.boundary else {
            return Err(StoreError::Fault(
                "a store operation outside an action".into(),
            ));
        };
        boundary.transaction(&self.capabilities, store, true).await
    }

    /// [`Ctx::transaction`], for a statement that only reads: while the
    /// action has only read, its transaction is a snapshot, which an
    /// outside call closes before it goes out (area 6, "Outside calls
    /// hold no transaction"; chunk 7.4). A read of another store than the
    /// action's own runs outside its transaction, in a read-only snapshot
    /// of that store's own (area 6, "One store per action"; chunk Q5).
    pub async fn read_transaction(
        &mut self,
        store: &str,
    ) -> Result<&mut dyn Transaction, StoreError> {
        let Some(boundary) = &mut self.boundary else {
            return Err(StoreError::Fault(
                "a store operation outside an action".into(),
            ));
        };
        boundary.transaction(&self.capabilities, store, false).await
    }

    /// Keeps `ids`, rows a read of `store` just loaded, while the running
    /// action has only read, for the versions an outside call reads before
    /// it closes the snapshot (chunk 7.4): only those of its own store.
    pub(crate) fn loaded(
        &mut self,
        store: &str,
        versions: &jadpo_std::read::RowVersions,
        ids: Vec<SqlValue>,
    ) {
        if let Some(boundary) = &mut self.boundary {
            boundary.loaded(store, versions, ids);
        }
    }

    /// Closes the running action's transaction when it has only read,
    /// once the versions of the rows it loaded are read: what an outside
    /// call does before it goes out, so no transaction is open while it is
    /// out (area 6, "Outside calls hold no transaction"; chunk 7.4), and
    /// what a password does before it is hashed or checked (chunk 9.2b). A
    /// transaction that has written stays open.
    pub async fn close_snapshot(&mut self) -> Result<(), StoreError> {
        match &mut self.boundary {
            Some(boundary) => boundary.close_snapshot().await,
            None => Ok(()),
        }
    }

    /// Whether the running action loaded rows in a snapshot an outside
    /// call closed (chunk 7.4).
    pub(crate) fn loaded_before_call(&self) -> bool {
        self.boundary
            .as_ref()
            .is_some_and(Boundary::loaded_before_call)
    }

    pub(crate) fn expected_row(
        &self,
        row: &jadpo_std::write::RowCheck,
        id: &SqlValue,
    ) -> Option<String> {
        self.boundary
            .as_ref()
            .and_then(|boundary| boundary.expected(row, id))
    }

    pub(crate) fn checked_row(&mut self, row: &jadpo_std::write::RowCheck, id: SqlValue) {
        if let Some(boundary) = &mut self.boundary {
            boundary.checked(row, id);
        }
    }

    /// Holds the row `row` names, `id`, to the version a snapshot an
    /// outside call closed loaded it at, when a write in `store` changed
    /// no row: `ConcurrentChange` before its ordinary refusal when it
    /// changed or went since.
    pub(crate) async fn check_row(
        &mut self,
        store: &str,
        row: &jadpo_std::write::RowCheck,
        id: SqlValue,
    ) -> Result<(), StoreError> {
        let Some(boundary) = &mut self.boundary else {
            return Ok(());
        };
        boundary.check(&self.capabilities, store, row, id).await
    }

    /// A new identity: a version 7 UUID (area 5), its first 48 bits the
    /// clock's milliseconds and the rest random: in a deployable, from the
    /// host's random bytes; under a seed (a test's), from a generator the
    /// seed starts, so a test that makes records reproduces with its seed.
    /// `None` when there is no seed and the host has no randomness to give.
    pub fn new_id(&mut self) -> Option<[u8; 16]> {
        self.capabilities.new_id(self.env.clock.now())
    }

    /// Queues `event` in the running action's outbox, written to it as
    /// the action commits and delivered once it has (area 12); refused
    /// outside an action, and past the limits of one action's events.
    pub fn emit(&mut self, event: Event) -> Result<(), EmitRefused> {
        match &mut self.boundary {
            Some(boundary) => boundary.emit(event),
            None => Err(EmitRefused::OutsideAction),
        }
    }

    /// Keeps `sent` in the running action's boundary, sent with `NOTIFY`
    /// in its transaction as it commits (area 12, "Sending to a channel";
    /// chunk WS2); refused outside an action, and past one action's 1,000
    /// messages.
    pub fn send(&mut self, sent: crate::channel::Sent) -> Result<(), EmitRefused> {
        match &mut self.boundary {
            Some(boundary) => boundary.send(sent),
            None => Err(EmitRefused::OutsideAction),
        }
    }

    /// Keeps `later.run` or `later.cancel` in the running action, written
    /// once it commits (area 12, "Running an action later"; chunk SC1).
    pub(crate) fn later(&mut self, later: crate::later::Later) -> Result<(), EmitRefused> {
        match &mut self.boundary {
            Some(boundary) => {
                boundary.later(later);
                Ok(())
            }
            None => Err(EmitRefused::OutsideAction),
        }
    }

    /// What a step that committed sent: handed to the host, which on
    /// Workers takes each message to its channel's key's Durable Object
    /// (chunk WS3), and kept in a test (chunk WS2).
    pub(crate) fn note_sent(&mut self, sent: Vec<crate::channel::Sent>) {
        if !sent.is_empty() {
            self.host().channel_sent(&sent);
        }
        if cfg!(feature = "testing") {
            self.sent.extend(sent);
        }
    }

    /// In a test, every message its committed steps sent so far, in the
    /// order they committed.
    pub fn sent(&self) -> &[crate::channel::Sent] {
        &self.sent
    }

    /// Asks the next action that opens a boundary of its own not to commit
    /// when its body succeeds, but to leave its transaction and outbox for
    /// [`Ctx::take_held`]. A body that fails, or runs out of reruns, ends
    /// as it always does.
    pub fn hold(&mut self) {
        self.hold = true;
    }

    /// Asks the next action that opens a boundary of its own to run as a
    /// `GET` runs (area 7, "What a route runs"; chunk G2): its transaction
    /// begun `READ ONLY`, and a write, an emit or a changing call a fault,
    /// on top of the graph's proof that none is made.
    pub fn read_only(&mut self) {
        self.read_only = true;
    }

    pub(crate) fn take_read_only(&mut self) -> bool {
        std::mem::take(&mut self.read_only)
    }

    /// Whether the request being answered is a `HEAD`, which serves
    /// nothing: the action it runs keeps none of the events it emits (area
    /// 7, "A `GET` that runs an action"; chunk Q16).
    pub fn set_serves_nothing(&mut self, serves_nothing: bool) {
        self.serves_nothing = serves_nothing;
    }

    pub(crate) fn set_late_press(&mut self, late: bool) {
        self.late_press = late;
    }

    pub(crate) fn late_press(&self) -> bool {
        self.late_press
    }

    pub(crate) fn set_page(&mut self, page: Option<Box<PageReader>>) {
        self.page = page;
    }

    /// Each of the people of the page being drawn that its reader is.
    pub(crate) fn page_people(&self) -> &[u32] {
        self.page.as_ref().map_or(&[], |page| &page.people)
    }

    /// Says which of them its reader was, where a report is replayed.
    #[cfg(feature = "testing")]
    pub(crate) fn set_page_people(&mut self, people: Vec<u32>) {
        if let Some(page) = &mut self.page {
            page.people = people;
        }
    }

    pub(crate) fn take_page(&mut self) -> Option<Box<PageReader>> {
        self.page.take()
    }

    pub(crate) fn take_serves_nothing(&mut self) -> bool {
        std::mem::take(&mut self.serves_nothing)
    }

    /// Whether what is running runs as a `GET` runs.
    pub(crate) fn running_read_only(&self) -> bool {
        self.boundary.as_ref().is_some_and(Boundary::read_only)
    }

    /// What the held boundary left open, once; `None` when no action held
    /// one, or it didn't succeed.
    pub fn take_held(&mut self) -> Option<Held> {
        self.hold = false;
        self.read_only = false;
        self.held.take()
    }

    /// Gives up whatever is running: an open or held transaction is
    /// dropped without a commit, which aborts it in the store, and the
    /// stack is emptied. What a route does when its deadline passes
    /// (area 7, "Time limits").
    pub fn abandon(&mut self) {
        self.boundary = None;
        self.held = None;
        self.hold = false;
        self.read_only = false;
        self.frames.clear();
        self.recording = None;
    }

    /// A store operation found what this action read changed by another
    /// transaction: the boundary runs the whole action again within its
    /// budget (area 6).
    pub fn concurrent_change(&mut self) {
        if let Some(boundary) = &mut self.boundary {
            boundary.mark_changed();
        }
    }
}

/// Whether a WebAssembly module's own stack has less than
/// [`crate::WASM_STACK_RESERVE`] left. Rust links it first in the module's
/// memory (`--stack-first`), growing down towards address 0, so the
/// address of a value on it is what is left. Natively a thread's stack is
/// [`crate::STACK_BYTES`], which a thousand frames of any reasonable size
/// don't reach.
#[cfg(target_arch = "wasm32")]
fn stack_low() -> bool {
    let here = 0u8;
    let at = std::ptr::addr_of!(here) as usize;
    DEEPEST_AT.fetch_min(at, std::sync::atomic::Ordering::Relaxed);
    at < crate::WASM_STACK_RESERVE
}

#[cfg(not(target_arch = "wasm32"))]
fn stack_low() -> bool {
    false
}

/// The least address of the module's own stack a callable has been
/// entered at since [`reset_deepest_stack`]: what [`stack_low`] read.
#[cfg(target_arch = "wasm32")]
static DEEPEST_AT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);

/// How much of a WebAssembly module's own stack, in bytes, was in use at
/// the deepest a callable was entered since [`reset_deepest_stack`], as
/// [`Ctx::enter`] measures what is left: [`crate::WASM_STACK_BYTES`] less
/// that. A test Worker answers it with each run, so a test can hold the
/// routes it runs to a share of the stack (docs/compiler-runtime.md §2.6,
/// "Route tests on workerd"). Natively, and before any callable, it is 0.
#[cfg(target_arch = "wasm32")]
pub fn deepest_stack() -> usize {
    match DEEPEST_AT.load(std::sync::atomic::Ordering::Relaxed) {
        usize::MAX => 0,
        at => crate::WASM_STACK_BYTES.saturating_sub(at),
    }
}

/// How much of a WebAssembly module's own stack was in use at the deepest
/// a callable was entered: natively, where there is none, 0.
#[cfg(not(target_arch = "wasm32"))]
pub fn deepest_stack() -> usize {
    0
}

/// Starts [`deepest_stack`]'s measure again.
pub fn reset_deepest_stack() {
    #[cfg(target_arch = "wasm32")]
    DEEPEST_AT.store(usize::MAX, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CallablePlace, MemoryHost, SitePlace};

    fn places() -> Places {
        let mut places = Places::new();
        for (label, line) in [("action place_order", 10), ("function countdown", 20)] {
            places.push(CallablePlace {
                label: label.into(),
                file: "main.jadpo".into(),
                line,
                sites: vec![
                    SitePlace {
                        line: line + 1,
                        start: 5,
                        end: 9,
                        anchor: 7,
                    },
                    SitePlace {
                        line: line + 2,
                        start: 1,
                        end: 9,
                        anchor: 1,
                    },
                ],
            });
        }
        places
    }

    #[test]
    fn faults_carry_the_frames_innermost_first() {
        let places = places();
        let host = MemoryHost::new();
        let mut ctx = Ctx::new(&places, &host, Env::default());
        ctx.enter(0, Frame::ENTRY).expect("room");
        ctx.enter(1, 1).expect("room");
        let fault = ctx.fault(FaultKind::IntOverflow, 0);
        assert_eq!(
            fault.stack(&places),
            [
                "main.jadpo:21  function countdown",
                "main.jadpo:12  action place_order"
            ]
        );
        ctx.leave();
        let failure = ctx.fail(Failure::new("type Gone", "Gone", "gone"), 0);
        assert_eq!(failure.trace(&places), ["action place_order"]);
        assert_eq!(
            failure.site(),
            Some(Frame {
                callable: 0,
                site: 0
            })
        );
    }

    /// A host whose random bytes are all `byte`.
    struct Random(u8);

    impl Host for Random {
        fn database(&self, _store: &str) -> Option<&dyn crate::Database> {
            None
        }

        fn random(&self, bytes: &mut [u8]) -> bool {
            bytes.fill(self.0);
            true
        }
    }

    #[test]
    fn a_new_identity_takes_the_hosts_random_bytes_unless_a_seed_reproduces_it() {
        let places = places();
        let seeded = Env {
            seed: Some(7),
            clock: crate::Clock::fixed(0x0102_0304_0506),
        };
        let random = Random(0xFF);
        let mut ctx = Ctx::new(&places, &random, seeded);
        let first = ctx.new_id().expect("seeded");
        let mut again = Ctx::new(&places, &random, seeded);
        assert_eq!(
            again.new_id(),
            Some(first),
            "a seed reproduces its identities"
        );
        assert_ne!(ctx.new_id(), Some(first), "each identity is new");
        assert_eq!(first[..6], [1, 2, 3, 4, 5, 6], "the clock's milliseconds");
        let live = Env {
            seed: None,
            ..seeded
        };
        let mut ctx = Ctx::new(&places, &random, live);
        assert_eq!(
            crate::uuid_text(&ctx.new_id().expect("random")),
            "01020304-0506-7fff-bfff-ffffffffffff",
            "version 7 and RFC 9562's variant around the host's bytes"
        );
        let none = MemoryHost::new();
        let mut ctx = Ctx::new(&places, &none, live);
        assert_eq!(ctx.new_id(), None, "no seed and no randomness");
    }

    #[test]
    fn random_bytes_follow_the_seed_and_a_recorded_run_replays_them() {
        let places = places();
        let none = MemoryHost::new();
        let seeded = Env {
            seed: Some(7),
            clock: crate::Clock::TEST,
        };
        let draw = |ctx: &mut Ctx<'_>| {
            let mut bytes = [0u8; 12];
            assert!(ctx.random_bytes(&mut bytes));
            bytes
        };
        // A seed gives the same bytes every time, each draw new.
        let mut ctx = Ctx::new(&places, &none, seeded);
        let first = draw(&mut ctx);
        let second = draw(&mut ctx);
        assert_ne!(first, second);
        let mut again = Ctx::new(&places, &none, seeded);
        assert_eq!((draw(&mut again), draw(&mut again)), (first, second));
        // A deployable's run, on the host's generator, recorded...
        let live = Env {
            seed: None,
            ..seeded
        };
        let host = Random(0x5a);
        let mut recorded = Ctx::new(&places, &host, live);
        recorded.record_run();
        let given = (draw(&mut recorded), draw(&mut recorded));
        let tape = recorded.recorded_run().expect("recording").random.clone();
        assert_eq!(tape.len(), 24);
        // ...replays on a host with no generator and no seed, and once
        // the recording runs out there is no randomness, never a weaker one.
        let mut replayed = Ctx::new(&places, &none, live);
        replayed.replay_run(crate::capability::Recording {
            random: tape,
            calls: Vec::new(),
        });
        assert_eq!((draw(&mut replayed), draw(&mut replayed)), given);
        assert!(!replayed.random_bytes(&mut [0u8; 1]));
        assert!(!Ctx::new(&places, &none, live).random_bytes(&mut [0u8; 1]));
        assert!(format!("{recorded:?}").contains("Ctx"));
        assert!(
            !format!("{recorded:?}").contains("90, 90"),
            "never the bytes"
        );
    }

    /// A replayed production request's random bytes are its alone: a
    /// test's fixtures draw from its seed until the request's route is
    /// found, then the request draws the recorded bytes, and none past
    /// them (area 17, "Replaying a production request"; chunk E1b).
    #[test]
    fn a_replayed_request_draws_its_recorded_bytes_once_its_route_is_found() {
        let places = places();
        let none = MemoryHost::new();
        let seeded = Env {
            seed: Some(7),
            clock: crate::Clock::TEST,
        };
        let draw = |ctx: &mut Ctx<'_>| {
            let mut bytes = [0u8; 4];
            assert!(ctx.random_bytes(&mut bytes));
            bytes
        };
        let mut plain = Ctx::new(&places, &none, seeded);
        let fixture = draw(&mut plain);
        let mut ctx = Ctx::new(&places, &none, seeded);
        ctx.replay_random_on_request(vec![1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(draw(&mut ctx), fixture, "the seed's, before the route");
        ctx.request_found();
        assert_eq!(draw(&mut ctx), [1, 2, 3, 4]);
        assert_eq!(draw(&mut ctx), [5, 6, 7, 8]);
        assert!(!ctx.random_bytes(&mut [0u8; 1]), "none past the tape");
    }

    #[test]
    fn a_credential_s_bytes_are_never_on_a_recording() {
        let places = places();
        let live = Env {
            seed: None,
            clock: crate::Clock::TEST,
        };
        let host = Random(0x5a);
        let mut recorded = Ctx::new(&places, &host, live);
        recorded.record_run();
        let mut code = [0u8; 4];
        assert!(recorded.random_bytes(&mut code));
        let mut token = [0u8; 32];
        assert!(recorded.secret_random_bytes(&mut token));
        let mut after = [0u8; 4];
        assert!(recorded.random_bytes(&mut after));
        // Only the draws a program makes are kept, in order.
        let tape = recorded.recorded_run().expect("recording").random.clone();
        assert_eq!(tape, [code, after].concat());
        // A replay gives them back in order, and the token's draw takes
        // fresh bytes of its own, never the recording's.
        let other = Random(0x11);
        let mut replayed = Ctx::new(&places, &other, live);
        replayed.replay_run(crate::capability::Recording {
            random: tape,
            calls: Vec::new(),
        });
        let mut again = [0u8; 4];
        assert!(replayed.random_bytes(&mut again));
        assert_eq!(again, code);
        let mut fresh = [0u8; 32];
        assert!(replayed.secret_random_bytes(&mut fresh));
        assert_ne!(fresh, token);
        assert!(replayed.random_bytes(&mut again));
        assert_eq!(again, after);
    }

    #[test]
    fn the_depth_limit_is_a_fault_at_the_call() {
        let places = places();
        let host = MemoryHost::new();
        let mut ctx = Ctx::new(&places, &host, Env::default());
        ctx.enter(0, Frame::ENTRY).expect("room");
        for _ in 1..MAX_DEPTH {
            ctx.enter(1, 0).expect("room");
        }
        let fault = ctx.enter(1, 1).expect_err("too deep");
        assert_eq!(fault.kind, FaultKind::RecursionLimit);
        assert_eq!(fault.frames.len(), MAX_DEPTH);
        assert_eq!(
            fault.site(),
            Some(Frame {
                callable: 1,
                site: 1
            })
        );
        assert_eq!(fault.kind.classification(), "recursion_limit");
    }

    #[test]
    fn an_assertion_records_its_own_frames_values_once_in_anchor_order() {
        let places = places();
        let host = MemoryHost::new();
        let mut ctx = Ctx::new(&places, &host, Env::default());
        ctx.enter(0, Frame::ENTRY).expect("room");
        ctx.assertion_begin();
        assert!(ctx.recording());
        ctx.record(0, &Value::Int(1));
        ctx.record(0, &Value::Int(2));
        ctx.enter(1, 1).expect("room");
        ctx.record(1, &Value::Int(3));
        ctx.leave();
        ctx.pause_recording();
        ctx.record(1, &Value::Int(4));
        ctx.resume_recording();
        ctx.record(1, &Value::Int(5));
        let parts: Vec<(u32, Value)> = ctx
            .assertion_end()
            .into_iter()
            .map(|part| (part.anchor, part.value))
            .collect();
        assert_eq!(parts, [(1, Value::Int(5)), (7, Value::Int(1))]);
        assert!(!ctx.recording());
    }
}

/// A socket a route test opened (area 7, "Sockets in a route test").
#[derive(Clone, Debug)]
struct TestSocket {
    id: String,
    /// The caller its upgrade signed in.
    caller: crate::socket::Kept,
    /// The channel it hears, by domain and name, and its key.
    hears: Option<(String, String)>,
    /// Where in [`Ctx::sent`] what it heard begins, as it opened, and
    /// ends, once it closed.
    from: usize,
    until: Option<usize>,
}
