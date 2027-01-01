//! What a running Jadpo program needs from its context
//! (docs/compiler-runtime.md §2.5 and §2.6), shared by the interpreter and
//! compiled code so both name the same places, stop the same way and end
//! in the same outcomes.
//!
//! - [`Ctx`]: the per-invocation context an executor is handed.
//!   `enter(callable, site)` and `leave` keep a shadow stack of
//!   [`Frame`]s, `fail` and `fault` capture it, so nothing depends on
//!   unwinding or on debug information; an `assert` records its parts
//!   through it (`assertion_begin`, `record`, `assertion_end`), so both
//!   executors feed one recorder.
//! - [`action`]: the action boundary, which the runtime owns: the
//!   transaction opened at the first store operation, at the
//!   [`Isolation`] the body's plan names (chunk 3.7), the body (an
//!   [`ActionBody`] either executor supplies) rerun on a concurrent change
//!   within [`RERUN_ATTEMPTS`] and [`RERUN_WINDOW_MS`], the commit, then
//!   the events delivered.
//! - [`Host`] and the capability traits ([`Database`], [`Transaction`]),
//!   with [`MemoryHost`], which holds no store, until the drivers come.
//! - [`Env`]: what one invocation runs under: its seed and clock.
//! - [`Outcome`]: how a call ends, and [`Report`], what a person reads
//!   for it, rendered from [`Places`] and the sources alone.
//! - [`Executor`]: what the test runner calls, and [`block_on`], which
//!   drives one invocation on its thread.
//! - [`Failure`], [`Fault`] and [`MAX_DEPTH`]: declared failures, what
//!   the runtime raises itself, and its limits.
//! - [`store`]: the one entry point for a query's or an entity's read
//!   (chunk 3.2) and a `create`, `update` or `delete` (chunk 3.3), run from
//!   their plans in the action's transaction or a boundary of its own, and
//!   giving the value, the failure its plan names, or the `conflict:` arm
//!   its site maps a refusal to (chunk 3.12); [`purge`], a lifecycle's
//!   permanent deletion of hidden records (chunk 3.4), and
//!   [`purge_all`], an entity's purge schedule's run with its retentions
//!   (area 15; chunk P2), outside any action.
//!
//! - [`http`]: the HTTP component (chunk 4.1): a request routed by the
//!   route table, its placeholders and input decoded, what the route runs
//!   run, and the output or the failure envelope written, with the default
//!   rate limits ([`RateLimits`]).
//! - [`effects`]: the one entry point for operations with effects
//!   (chunk 7.0b): `clock.now`, `random`, `crypto` with its key,
//!   `json.read` and `json.write` with the plan's codec, and `emit`, which
//!   both executors call; and since chunk 7.0c a call that leaves the
//!   process ([`effects::call`]), through the [`capability`] seam.
//! - `outside`: the one outside-call path (chunk 7.9d) every call kind
//!   takes: where its answer comes from, the one retrying send, and the
//!   one exchange through the seam, with its connection's
//!   `max_concurrent:` slots and never waiting past the invocation's time.
//! - [`runner`]: the runner (chunk 6.1a), which drives an executor for
//!   work no request waits on, as the system ([`System`]): deferred until
//!   after a response, while a route waits for it, or once per item of a
//!   batch, each invocation within the [`budget`] its host gives it and
//!   each claim it takes a [`lease`] of the same length (chunk 6.7).
//! - [`serve`]: what every host does with a request and a tick (chunk
//!   6.9), which a host's server handler wraps.
//! - [`deployable`]: what a deployable's generated code hands its host,
//!   natively or on Workers: the program, its build stamp and each
//!   store's migrations (chunks 8.1o and 8.2b).
//! - [`calls`]: one entry point each for a body's sites of areas 10, 11,
//!   16 and 21 (chunk 8.1i), which both executors call: a translation, a
//!   prompt rendered, a template's value escaped, a store's `put` and
//!   `read`, a provider's operation and how an `attempt` maps its failure
//!   by code, a model's call, and a test's fakes of them.
//! - [`files`]: the `files` capability on the seam (chunk 6.4b): a store's
//!   `put` and ranged `read` of a `File`, with an in-memory fake, and
//!   [`rows`], a stored file's CSV, TSV and JSON Lines rows, which a file
//!   helper's batch run reads a page at a time.
//!
//! - The `testing` feature (chunk 8.1e): the fakes ([`fakes`],
//!   [`capability::Faked`], the `ai` fake), the recordings ([`recorded`],
//!   [`prompt_recordings`]), the crash points ([`crashes`]), the
//!   outcome-and-effect record ([`record`]), the delivery between a test's
//!   steps ([`test_steps`]), one run of one test ([`test_run`], chunk 8.2e)
//!   and the plan's dev and test section, which only `jadpo test`, `jadpo
//!   dev` and a test Worker build in: a deployable holds none of them.
//!
//! Built so far: pure execution (chunk 2.1) and the executor shape Phase 3
//! plugs into (chunk 2.10). Drivers, hosts and the components of §2.6 come
//! with their areas.

// A panic aborts a Workers instance, so runtime code reports faults as
// values (docs/compiler-runtime.md §2.6); tests may still unwrap.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        clippy::unreachable,
        clippy::unimplemented
    )
)]

mod access;
mod background;
mod boundary;
pub mod calls;
pub mod capability;
pub mod channel;
mod ctx;
mod data;
pub mod effects;
mod env;
mod errors;
mod executor;
mod host;
pub mod http;
mod integrations;
mod limits;
mod llm;
mod observability;
mod program;
pub mod runner;
pub mod socket;
mod testing;

use jadpo_std::parts;

pub use access::bot_check;
pub use access::grant_calls;
use access::policy;
pub use access::ratelimit;
pub use access::webauthn;
pub use background::batches;
pub use background::breaker;
pub use background::brokers;
pub use background::budget;
pub use background::commands;
pub use background::deliveries;
pub use background::devices;
pub use background::fabric;
#[doc(hidden)]
pub use background::fuzzing;
pub(crate) use background::holding;
pub use background::instance;
pub use background::later;
pub use background::lease;
pub use background::outbox;
pub use background::polls;
pub use background::publishing;
pub use background::receiving;
pub use background::schedules;
pub use background::sockets;
pub use background::steps;
pub use background::unfinished;
use data::apart;
use data::audit;
pub use data::caches;
pub use data::documents;
pub use data::erasure;
pub use data::export;
pub use data::files;
use data::migrate;
use data::purge;
use data::read;
pub use data::redis;
pub use data::rows;
pub use data::sealed;
pub use data::search;
pub use data::statements;
use data::store;
use data::write;
use errors::failure;
use errors::fault;
use errors::outcome;
use errors::places;
use errors::report;
pub use integrations::call;
pub use integrations::email;
pub use integrations::outgoing;
use integrations::outside;
pub use integrations::provider;
pub use integrations::sigv4;
pub use integrations::slots;
pub use integrations::webhooks;
pub use llm::ai;
pub use llm::ai_budget;
pub use llm::ai_keep;
pub use llm::embed;
pub use llm::stream;
pub use observability::analytics;
pub use observability::call_log;
pub use observability::logging;
pub use observability::path_ids;
pub use observability::paths;
pub use observability::recording;
pub use observability::spans;
pub use observability::telemetry;
pub use observability::timeline;
pub use program::compiled;
pub use program::config;
pub use program::deployable;
pub use program::flags;
pub use program::operators;
use program::plan;
use program::race;
pub use program::serve;
use program::started;
#[cfg(feature = "testing")]
pub use testing::crashes;
#[cfg(feature = "testing")]
pub use testing::fakes;
#[cfg(feature = "testing")]
pub use testing::looking;
#[cfg(feature = "testing")]
pub use testing::prompt_recordings;
#[cfg(feature = "testing")]
pub use testing::record;
#[cfg(feature = "testing")]
pub use testing::recorded;
#[cfg(feature = "testing")]
pub use testing::test_authenticator;
#[cfg(feature = "testing")]
pub use testing::test_run;
#[cfg(feature = "testing")]
pub use testing::test_steps;

pub(crate) use boundary::committed as boundary_committed;
pub use boundary::{
    ActionBody, RERUN_ATTEMPTS, RERUN_WINDOW_MS, action, commit_held, misconfigured,
    outcome_unknown, refused, unavailable,
};
pub use ctx::{
    Binding, CallKey, Caller, Capabilities, Ctx, EmitRefused, Forced, Generated, Held,
    SessionEffect, SignInRefused, System, deepest_stack, reset_deepest_stack,
};
pub use env::{Clock, Env};
pub use executor::{Executor, Stalled, YieldNow, block_on, yield_now};
pub use failure::Failure;
pub use fault::{BUG_REPORT_URL, Fault, FaultKind, LOGGED_FRAMES, RUNTIME_FRAME, cut_stack};
pub use host::{
    Aside, Beside, Database, Document, Event, HeldConnection, HeldLock, Holding, Host, LocalFuture,
    MemoryHost, NoStore, Outbound, PasskeyAnswer, PasskeyError, PasskeyParts, Passkeys,
    RELEASE_SAVEPOINT, ROLLBACK_TO_SAVEPOINT, Reading, Readings, Row, SAVEPOINT, SqlType, SqlValue,
    StoreError, TestAuthenticators, Transaction, Unwritten, boxed, public_address,
};
pub use jadpo_std::Isolation;
pub use jadpo_std::geography;
pub use limits::{
    JSON_KEPT_DEPTH, JSON_KEPT_LIMIT, MAX_DEPTH, MAX_INLINE_DEPTH, STACK_BYTES, WASM_STACK_BYTES,
    WASM_STACK_RESERVE,
};
pub use migrate::{
    Backfills, Breaks, MIGRATIONS_TABLE, MigrateError, Migration, NoBackfills, Progress,
    STEPS_TABLE, Standing, Starting, Unworked, has_extensions, mark_older_builds, migrate,
    migrate_reporting, migrate_with, standing, starting,
};
pub use outcome::{
    Assertion, AssertionDetail, Got, Outcome, Part, emitted_actual, emitted_expected,
};
pub use places::{CallablePlace, Frame, Place, Places, Repeated, SitePlace};
pub use plan::{Loaded, Plan, RuntimePlan};
pub use policy::{admit, call_as};
pub use purge::{PURGE_BATCHES, Purged, purge, purge_after, purge_all};
pub use ratelimit::{Allowed, RateLimits};
pub use read::{
    JsonCodecs, PAGE, cursor, field_value, from_sql, held_to, invalid_cursor, kept_by,
    not_permitted, stored_value, to_sql, uuid_text,
};
pub use report::{Detail, Location, Report, ReportRule, Sources, fields_text};
pub use started::Started;
pub use store::{StoreOp, Stored, store};
