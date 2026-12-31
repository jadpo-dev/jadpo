//! The one host the runtime's Rust tests run on (chunk 7.0c, from the
//! Phase 6 architecture review, which counted twenty hand-written hosts in
//! `crates/jadpo-cli/tests`): a [`Harness`] over one store, whose clock,
//! randomness, timers, budget and background work a test sets. Fakes of
//! outside capabilities wrap it, as they wrap any host
//! ([`jadpo_runtime::capability::Faked`]).
//!
//! It is the runtime's, not a test project's: `jadpo test` runs each test
//! on [`crate::database::TestHost`], and a Rust test that drives the
//! runtime directly runs on a harness.

use std::cell::{Cell, RefCell};

use jadpo_runtime::budget::Invocation;
use jadpo_runtime::{Clock, Ctx, Database, Env, Executor, Host, LocalFuture, Row, SqlValue};

/// What a timer of some length does on a [`Harness`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timer {
    /// Never finishes, so nothing runs out of time: every timer's default.
    Never,
    /// Has finished when it is first looked at.
    Now,
    /// Hasn't finished the first time it is looked at, and has every time
    /// after: a limit that passes while what it races runs.
    Later,
    /// Finishes once its time has passed on tokio's timer: what a test of
    /// a socket held open against a server of its own waits with (chunk
    /// WS4), inside [`jadpo_host_native::Runtime::block_on`].
    Real,
}

/// A host over one store, `database`, given for every store name, whose
/// clock, randomness, timers, monotonic clock and budget a test sets. It
/// keeps the work it is given to run after a response and to hand on,
/// for the test to run or drop.
pub struct Harness<D = jadpo_host_native::Postgres> {
    database: D,
    /// The wall clock, when it has one, and how far it moves on each time
    /// it is read.
    clock: Option<Cell<i64>>,
    step: Cell<i64>,
    /// How many random draws it has given, when it gives random bytes.
    random: Option<Cell<u64>>,
    /// How many contexts it has made, each with a seed of its own.
    seeds: Cell<u64>,
    /// The monotonic clock and how far it moves on each time it is read.
    monotonic: Option<(Cell<u64>, u64)>,
    budget: Option<u64>,
    /// How many of a file's rows a batch reads, when not the runtime's.
    rows_per_batch: Option<u32>,
    timers: RefCell<Vec<(u64, Timer)>>,
    deferred: RefCell<Vec<LocalFuture<'static, ()>>>,
    handed: RefCell<Vec<LocalFuture<'static, ()>>>,
    /// What the runtime fetches on its own account, when the test gives
    /// it (chunk 7.7b).
    outbound: Option<std::rc::Rc<dyn jadpo_runtime::Outbound>>,
    /// Each connection's calls at once, the harness's own (chunk 7.6c).
    slots: jadpo_runtime::slots::Slots,
    reported: jadpo_runtime::recording::Reported,
    /// The development call log, when the test gives one (chunk 7.5f).
    call_log: Option<std::rc::Rc<dyn jadpo_runtime::call_log::CallLog>>,
    /// Its environment's variables, which a test sets (chunk E1b).
    variables: Vec<(String, String)>,
    /// Each event the runtime logged on it, in order.
    logged: RefCell<Vec<(String, serde_json::Map<String, serde_json::Value>)>>,
    /// What a page's calls are answered with in place of being run, where
    /// a browser's report is replayed (chunk PG17).
    stands_in: Option<StandsIn>,
}

/// What a route, by its number, answers a page.
type StandsIn = Box<dyn Fn(u32) -> Option<jadpo_runtime::http::StoodIn>>;

impl<D> std::fmt::Debug for Harness<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Harness")
            .field("clock", &self.clock)
            .field("random", &self.random)
            .field("seeds", &self.seeds)
            .field("budget", &self.budget)
            .finish_non_exhaustive()
    }
}

impl Harness<jadpo_host_native::Postgres> {
    /// A harness over the PostgreSQL database at `url`.
    pub fn postgres(url: &str) -> Harness<jadpo_host_native::Postgres> {
        Harness::new(
            jadpo_host_native::postgres(url)
                .unwrap_or_else(|error| panic!("the store at {url}: {error:?}")),
        )
    }
}

/// Each PostgreSQL store of `plan`'s at its URL in `urls`, with the fewest
/// connections its work can run with (chunk 9.8a). Work that has more of
/// them open at once than [`jadpo_runtime::serve::at_once`] says is refused
/// where it asks.
pub fn on_the_fewest_connections<'u>(
    plan: jadpo_runtime::Plan<'_>,
    urls: impl IntoIterator<Item = (&'u str, &'u str)>,
) -> std::collections::BTreeMap<String, jadpo_host_native::Postgres> {
    let fewest = jadpo_runtime::serve::at_once(plan);
    urls.into_iter()
        .map(|(name, url)| {
            let store = jadpo_host_native::postgres(url)
                .unwrap_or_else(|error| panic!("the store `{name}`: {error:?}"));
            (name.to_string(), store.sized(fewest, fewest))
        })
        .collect()
}

impl<D: Database> Harness<D> {
    /// A harness over `database` with no clock and no randomness, as a
    /// test's host has, so each context runs under its seed and the test
    /// clock; timers that never finish; the default budget; and no
    /// monotonic clock.
    pub fn new(database: D) -> Harness<D> {
        Harness {
            database,
            clock: None,
            step: Cell::new(0),
            random: None,
            seeds: Cell::new(0),
            monotonic: None,
            budget: None,
            rows_per_batch: None,
            timers: RefCell::new(Vec::new()),
            deferred: RefCell::new(Vec::new()),
            handed: RefCell::new(Vec::new()),
            outbound: None,
            call_log: None,
            slots: jadpo_runtime::slots::Slots::new(),
            reported: jadpo_runtime::recording::Reported::default(),
            variables: Vec::new(),
            logged: RefCell::new(Vec::new()),
            stands_in: None,
        }
    }

    /// Answers each route a page calls with what `stands_in` gives.
    pub(crate) fn standing_in(mut self, stands_in: StandsIn) -> Harness<D> {
        self.stands_in = Some(stands_in);
        self
    }

    /// Gives its environment the variable `name` with `value`, as a
    /// deployment's (chunk E1b).
    pub fn variable(mut self, name: &str, value: &str) -> Harness<D> {
        self.variables.push((name.to_string(), value.to_string()));
        self
    }

    /// Each event the runtime logged on it, in order, each as a deployable
    /// logs it: its fields with `event` among them.
    pub fn logged(&self) -> Vec<serde_json::Value> {
        self.logged
            .borrow()
            .iter()
            .map(|(event, fields)| {
                let mut line = fields.clone();
                line.insert("event".to_string(), serde_json::Value::from(event.as_str()));
                serde_json::Value::Object(line)
            })
            .collect()
    }

    /// Gives it `outbound` for what the runtime fetches on its own
    /// account: a test's server standing in for AWS's (chunk 7.7b).
    pub fn outbound(mut self, outbound: std::rc::Rc<dyn jadpo_runtime::Outbound>) -> Harness<D> {
        self.outbound = Some(outbound);
        self
    }

    /// Gives it `log` for its development call log, as `jadpo dev`'s host
    /// has one (chunk 7.5f).
    pub fn with_call_log(
        mut self,
        log: std::rc::Rc<dyn jadpo_runtime::call_log::CallLog>,
    ) -> Harness<D> {
        self.call_log = Some(log);
        self
    }

    /// Gives it a wall clock reading `now`, milliseconds since the epoch,
    /// which the test moves.
    pub fn at(mut self, now: i64) -> Harness<D> {
        self.clock = Some(Cell::new(now));
        self
    }

    /// Gives it random bytes, drawn from a counter starting after `drawn`
    /// draws: the same bytes every run, and different benches different
    /// bytes when they start apart.
    pub fn random_from(mut self, drawn: u64) -> Harness<D> {
        self.random = Some(Cell::new(drawn));
        self
    }

    /// Gives it a monotonic clock reading `start`, moving on `step` each
    /// time it is read.
    pub fn monotonic(mut self, start: u64, step: u64) -> Harness<D> {
        self.monotonic = Some((Cell::new(start), step));
        self
    }

    /// Gives each invocation of background work `ms` milliseconds.
    pub fn budget(mut self, ms: u64) -> Harness<D> {
        self.budget = Some(ms);
        self
    }

    /// Has a file helper's run read `rows` of a file's rows into each
    /// batch (chunk 6.4b).
    pub fn rows_per_batch(mut self, rows: u32) -> Harness<D> {
        self.rows_per_batch = Some(rows);
        self
    }

    /// Its store, as the test made it.
    pub fn store(&self) -> &D {
        &self.database
    }

    /// Its clock's time, or the test clock's without one.
    pub fn now(&self) -> i64 {
        self.clock
            .as_ref()
            .map_or_else(|| Clock::TEST.now(), Cell::get)
    }

    /// Sets its clock, which [`Harness::at`] gave it, to `now`.
    pub fn set_now(&self, now: i64) {
        self.clock
            .as_ref()
            .expect("a harness with a clock: give it one with `at`")
            .set(now);
    }

    /// Moves its clock on by `ms`.
    pub fn advance(&self, ms: i64) {
        self.set_now(self.now() + ms);
    }

    /// Moves its clock on by `ms` each time the host's time is read, as
    /// work that takes time would.
    pub fn step(&self, ms: i64) {
        self.step.set(ms);
    }

    /// Sets what a timer of `millis` does, from its next start.
    pub fn set_timer(&self, millis: u64, timer: Timer) {
        let mut timers = self.timers.borrow_mut();
        timers.retain(|(length, _)| *length != millis);
        if timer != Timer::Never {
            timers.push((millis, timer));
        }
    }

    /// A context for one invocation of `executor`'s program on it, under a
    /// seed of its own and its clock's time.
    pub fn ctx<'p>(&'p self, executor: &'p dyn Executor) -> Ctx<'p> {
        self.ctx_on(executor, self)
    }

    /// A context for one invocation of `executor`'s program on `host`, a
    /// wrapper of it (fakes in some capabilities' place), as
    /// [`Harness::ctx`] makes one: made from the executor ([`Ctx::of`]).
    pub fn ctx_on<'p>(&self, executor: &'p dyn Executor, host: &'p dyn Host) -> Ctx<'p> {
        self.seeds.set(self.seeds.get() + 1);
        let env = Env {
            seed: Some(self.seeds.get()),
            clock: Clock::fixed(self.now()),
        };
        Ctx::of(executor, host, env)
    }

    /// The work it was given to run after a response, in order.
    pub fn take_deferred(&self) -> Vec<LocalFuture<'static, ()>> {
        std::mem::take(&mut *self.deferred.borrow_mut())
    }

    /// The rows `sql` gives, run on its own.
    pub async fn rows(&self, sql: &str) -> Vec<Row> {
        self.database
            .query_once(sql, &[])
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error:?}"))
    }

    /// The count `sql`, a `SELECT count(*)`, gives.
    pub async fn count(&self, sql: &str) -> i64 {
        match self.rows(sql).await.first().and_then(|row| row.first()) {
            Some(SqlValue::Int8(n)) => *n,
            Some(SqlValue::Int4(n)) => i64::from(*n),
            other => panic!("not a count: {other:?}"),
        }
    }
}

/// A future that is pending the first time it is polled, asking to be
/// polled again, and finished after.
struct Later(bool);

impl std::future::Future for Later {
    type Output = ();

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<()> {
        if self.0 {
            return std::task::Poll::Ready(());
        }
        self.0 = true;
        cx.waker().wake_by_ref();
        std::task::Poll::Pending
    }
}

impl<D: Database> Host for Harness<D> {
    fn database(&self, _store: &str) -> Option<&dyn Database> {
        Some(&self.database)
    }

    fn variable(&self, name: &str) -> Option<String> {
        self.variables
            .iter()
            .find(|(variable, _)| variable == name)
            .map(|(_, value)| value.clone())
    }

    fn page_checks(&self) -> &'static str {
        // Over 1 where a report is done again: every time, though no socket
        // is there to hear a change from.
        if self.stands_in.is_some() {
            "2"
        } else {
            "0.05"
        }
    }

    fn stands_in(&self, route: u32) -> Option<jadpo_runtime::http::StoodIn> {
        self.stands_in.as_ref()?(route)
    }

    fn log(&self, event: &str, fields: serde_json::Map<String, serde_json::Value>) {
        self.logged.borrow_mut().push((event.to_string(), fields));
    }

    fn outbound(&self) -> Option<&dyn jadpo_runtime::Outbound> {
        self.outbound.as_deref()
    }

    fn call_log(&self) -> Option<&dyn jadpo_runtime::call_log::CallLog> {
        self.call_log.as_deref()
    }

    fn random(&self, bytes: &mut [u8]) -> bool {
        let Some(drawn) = &self.random else {
            return false;
        };
        for chunk in bytes.chunks_mut(8) {
            drawn.set(drawn.get() + 1);
            let mut z = drawn.get().wrapping_mul(0x9E37_79B9_7F4A_7C15);
            z = (z ^ (z >> 31)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            for (to, from) in chunk.iter_mut().zip(z.to_be_bytes()) {
                *to = from;
            }
        }
        true
    }

    fn now_ms(&self) -> Option<i64> {
        let clock = self.clock.as_ref()?;
        let now = clock.get();
        clock.set(now + self.step.get());
        Some(now)
    }

    fn monotonic_ms(&self) -> Option<u64> {
        let (now, step) = self.monotonic.as_ref()?;
        let then = now.get();
        now.set(then + step);
        Some(then)
    }

    fn sleep(&self, millis: u64) -> LocalFuture<'_, ()> {
        let timer = self
            .timers
            .borrow()
            .iter()
            .find(|(length, _)| *length == millis)
            .map_or(Timer::Never, |(_, timer)| *timer);
        match timer {
            Timer::Never => Box::pin(std::future::pending()),
            Timer::Now => Box::pin(async {}),
            Timer::Later => Box::pin(Later(false)),
            Timer::Real => {
                static NATIVE: jadpo_host_native::NativeTransport =
                    jadpo_host_native::NativeTransport;
                jadpo_drivers::Transport::sleep(&NATIVE, millis)
            }
        }
    }

    fn budget_ms(&self, invocation: Invocation) -> u64 {
        let _ = invocation;
        self.budget.unwrap_or(jadpo_runtime::budget::GENEROUS_MS)
    }

    fn rows_per_batch(&self) -> u32 {
        self.rows_per_batch
            .unwrap_or(jadpo_runtime::batches::ROWS_PER_BATCH)
    }

    fn items_per_batch(&self) -> u32 {
        self.rows_per_batch
            .unwrap_or(jadpo_runtime::batches::MOST_ITEMS_PER_BATCH)
    }

    fn defer(&self, work: LocalFuture<'static, ()>) {
        self.deferred.borrow_mut().push(work);
    }

    fn hand_on(&self, work: jadpo_runtime::runner::HandOn) {
        self.handed.borrow_mut().push(work.run());
    }

    /// Its own, so tests side by side never wait on each other.
    fn slots(&self) -> &jadpo_runtime::slots::Slots {
        &self.slots
    }

    /// Its own, so a test sees each of its faults reported.
    fn reported(&self) -> &jadpo_runtime::recording::Reported {
        &self.reported
    }
}
