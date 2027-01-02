//! What the platform gives the runtime (docs/compiler-runtime.md §2.6):
//! one trait per capability, behind a [`Host`], so the interpreter,
//! compiled code, native hosts, Workers and test fakes all reach a store
//! the same way, and drivers classify their own errors into one fixed set.
//!
//! Built so far: the seams the action boundary needs, a store's
//! transactions, with [`MemoryHost`], which holds no store (chunk 2.10);
//! since chunk 3.1 a transaction runs SQL with [`SqlValue`] parameters and
//! rows, and a host gives each store by its connection's name, so the
//! PostgreSQL driver in `jadpo-drivers` plugs in; since chunk 3.12 a host
//! gives random bytes for a deployable's new identities; since chunk 4.10
//! its wall clock and rate limits are capabilities too; since chunk 6.1a
//! it runs work after a response is sent ([`Host::defer`]), which
//! replaced delivering a committed action's events in the request; since
//! chunk 6.7 it gives each invocation of background work its budget
//! ([`Host::budget_ms`]), says when it is shutting down
//! ([`Host::stopping`]), and runs work handed on ([`Host::hand_on`]); since
//! chunk 7.0c it gives the driver of each outside capability a connection
//! fills ([`Host::capability`]), which only the capability seam calls.

use std::cell::Cell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use jadpo_std::Isolation;
use jadpo_value::Value;

/// A future that stays on the thread that made it: the runtime is
/// single-threaded by design (§2.6), so nothing it awaits needs `Send`.
pub type LocalFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// Work a host may run on another thread ([`Host::aside`]).
pub type Aside = Box<dyn FnOnce() + Send>;

/// The future `make` makes, made in this function's own frame and boxed,
/// so the async function awaiting it keeps a pointer in its frame rather
/// than the future whole. Unoptimised, as tests are built, each future an
/// async function makes takes room of its own in that function's frame,
/// held for as long as anything below it runs, so a route's or a
/// delivery's deepest work would sit on megabytes of such frames.
/// `Box::pin(f(..))` in an async function doesn't help, as `f(..)`'s
/// future is made in its frame first. What a route and a delivery run is
/// held to 1 MiB of stack by the settle test
/// (`crates/jadpo-cli/tests/settle.rs`).
#[inline(never)]
pub fn boxed<'a, F: Future + 'a>(make: impl FnOnce() -> F) -> LocalFuture<'a, F::Output> {
    Box::pin(make())
}

/// Why a store refused, as every driver classifies it (§2.6), so
/// executors and targets agree on what happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// A unique or foreign-key constraint, by name.
    Conflict { constraint: String },
    /// Another transaction changed what this one read: the action reruns
    /// (area 6, "All-or-nothing actions and concurrent changes").
    ConcurrentChange,
    /// The store can't be reached now.
    Unavailable,
    /// The store refused a statement Jadpo wrote as malformed or as
    /// breaking a rule the plan should have kept to (a missing operator, a
    /// negative `LIMIT`, `NULL` in a required column): a mistake in Jadpo,
    /// not in the program or the database. It holds the server's code and
    /// message.
    Statement(String),
    /// Anything else the driver can't classify.
    Fault(String),
}

pub use jadpo_std::SqlType;

/// A value sent to a store or read back from one: the shared leaf's, so
/// a literal the compiler writes into a statement is the value the runtime
/// binds (area 19, chunk 5.5w3b).
pub use jadpo_std::SqlValue;

/// One row a query gave, its columns in the query's order.
pub type Row = Vec<SqlValue>;

/// The savepoint a called action whose failure its caller handles runs
/// after (area 6). Savepoints of one name stack, so actions called inside
/// such an action take their own.
pub const SAVEPOINT: &str = "SAVEPOINT \"jadpo_call\"";
/// Forgets it once the action succeeded.
pub const RELEASE_SAVEPOINT: &str = "RELEASE SAVEPOINT \"jadpo_call\"";
/// Returns to it, and forgets it, once the action failed.
pub const ROLLBACK_TO_SAVEPOINT: &str =
    "ROLLBACK TO SAVEPOINT \"jadpo_call\"; RELEASE SAVEPOINT \"jadpo_call\"";

/// One of several reads that need nothing of each other
/// ([`Transaction::query_each`]).
#[derive(Clone, Debug)]
pub struct Reading<'a> {
    pub sql: &'a str,
    pub params: Vec<SqlValue>,
    /// The table whose rows it loads and which of its columns, from 0, is
    /// their `id`, for [`Transaction::query_loading`]; `None` for
    /// [`Transaction::query`].
    pub loads: Option<(&'a str, u32)>,
    /// What [`Transaction::variants`] is told of it, on a watched store.
    pub variants: Vec<u32>,
}

/// What [`Transaction::query_each`] gives: each read's rows in order, as
/// far as the first one refused, whose error is the last.
pub type Readings = Vec<Result<Vec<Row>, StoreError>>;

/// A store's open transaction. Nothing a statement leaves on the server
/// outlives it where a pooler lends connections by transaction, as
/// Hyperdrive does (§2.6).
pub trait Transaction {
    /// Runs one statement with `params` bound to `$1`, `$2`…, giving its
    /// rows.
    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>>;

    /// Runs one statement with `params`, giving how many rows it changed.
    fn execute<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<u64, StoreError>>;

    /// Runs statements without parameters, one after another, as a
    /// migration's SQL is written.
    fn batch<'a>(&'a mut self, sql: &'a str) -> LocalFuture<'a, Result<(), StoreError>>;

    /// Runs a read that loads rows of `table`, each row's `id` its column
    /// `id` from 0, so an action may write them after. A store with no
    /// snapshot to read versions from later, D1, reads each row's version
    /// now and holds the action's writes to it (area 5, "Actions on D1");
    /// one with a snapshot runs it as [`Transaction::query`].
    fn query_loading<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
        _table: &'a str,
        _id: u32,
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        self.query(sql, params)
    }

    /// Runs a read as [`Transaction::query`] does, but on a store that
    /// holds an action's writes for its commit (D1) it reads what is
    /// committed even of a table the action holds a write to: for a caller
    /// that accounts for its own held writes there itself, as a batch's
    /// start knows the runs its action started (area 5, "Actions on D1";
    /// chunk Q20e). A store that writes as it goes runs it as
    /// [`Transaction::query`].
    fn query_beside_held<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        self.query(sql, params)
    }

    /// Runs reads that need nothing of each other, stopping at the first
    /// one refused: an include's and its siblings'. A store that can sends
    /// them in one round trip; this runs one after another, as any store
    /// may. A wrapper that doesn't forward it loses only that.
    fn query_each<'a>(&'a mut self, reads: &'a [Reading<'a>]) -> LocalFuture<'a, Readings> {
        Box::pin(async move {
            let mut read = Vec::with_capacity(reads.len());
            for reading in reads {
                if !reading.variants.is_empty() {
                    self.variants(&reading.variants);
                }
                let rows = match reading.loads {
                    Some((table, id)) => {
                        self.query_loading(reading.sql, &reading.params, table, id)
                            .await
                    }
                    None => self.query(reading.sql, &reading.params).await,
                };
                let refused = rows.is_err();
                read.push(rows);
                if refused {
                    break;
                }
            }
            read
        })
    }

    /// The version the row of `table` whose `id` this is was first loaded
    /// at by [`Transaction::query_loading`], as text, when the store keeps
    /// it; a store with a snapshot keeps none.
    fn version_read(&self, _table: &str, _id: &SqlValue) -> Option<String> {
        None
    }

    /// Marks where the transaction returns to if the action about to run
    /// fails: one whose failure its caller handles and carries on from
    /// (area 6). A store runs [`SAVEPOINT`] and keeps whatever bookkeeping
    /// of its own a savepoint needs; a wrapper forwards all three savepoint
    /// methods to what it wraps, never running the statements itself, or
    /// the wrapped store's bookkeeping is skipped. None has a default, so
    /// every implementor says which it does.
    fn savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>>;

    /// Forgets the latest savepoint: what ran after it stands
    /// ([`RELEASE_SAVEPOINT`]).
    fn release_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>>;

    /// Returns to the latest savepoint and forgets it: everything after
    /// it, a refused statement among them, is undone, and the transaction
    /// carries on ([`ROLLBACK_TO_SAVEPOINT`]).
    fn rollback_to_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>>;

    fn commit(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>>;
    fn rollback(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>>;

    /// Whether what its statements are sent is kept, as a development
    /// timeline keeps it ([`crate::timeline`]): only then is it told which
    /// parameters hold an enum's variant. A store keeps nothing.
    fn watched(&self) -> bool {
        false
    }

    /// Says the next statement's parameters at `at`, from 0, each hold an
    /// enum's variant by the name its column stores, which a development
    /// timeline shows as it is rather than hashed as text is (area 17,
    /// "What the SQL shows"; chunk E2). A store ignores it.
    fn variants(&mut self, _at: &[u32]) {}

    /// Says the next statement is the last this transaction, begun by
    /// [`Database::begin_read_only`], is asked to run: a store may send its
    /// `COMMIT` along with it, so ending it waits on nothing more, and then
    /// refuses any other. Having only read, it has nothing a later rollback
    /// would undo. One that may write ignores it, as does a store that
    /// gains nothing by it.
    fn last(&mut self) {}
}

/// Why [`Database::write_all`] didn't say its writes were kept.
#[derive(Debug)]
pub struct Unwritten {
    pub error: StoreError,
    /// Whether they may have been all the same: the store stopped answering
    /// as it kept them.
    pub perhaps: bool,
}

/// A store that runs transactions: PostgreSQL from chunk 3.1.
pub trait Database {
    /// Begins a transaction at `isolation`: an action's own, decided from
    /// what it does (area 6, "Counters and other one-step updates"). The
    /// level is set by the transaction's own `BEGIN`, never for the
    /// session, so nothing outlives the transaction (§2.6).
    fn begin_at(
        &self,
        isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>>;

    /// Begins a transaction at `isolation` that the store itself keeps
    /// from writing: what a `GET` runs in (area 7, "What a route runs";
    /// chunk G2), beside the graph's proof that it writes nothing. A store
    /// with no such mode begins an ordinary one, the boundary refusing a
    /// write all the same.
    fn begin_read_only(
        &self,
        isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        self.begin_at(isolation)
    }

    /// Begins a transaction at `isolation`, one that only reads when
    /// `read_only`, for work that has `held` open already, here or in
    /// other stores. A store with a set number of connections weighs that,
    /// so that pieces of work which each hold what another needs never wait
    /// on one another, and counts the one it gives in `held` while it is
    /// open (chunk 9.8a); any other ignores it.
    fn begin_holding(
        &self,
        isolation: Isolation,
        read_only: bool,
        held: &Holding,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        let _ = held;
        if read_only {
            self.begin_read_only(isolation)
        } else {
            self.begin_at(isolation)
        }
    }

    /// Begins a transaction for a fixture, which sets up a test's database
    /// and so needn't commit whole: on a store with no interactive
    /// transaction, D1, each write is sent as it comes and commits on its
    /// own (area 5, "Actions on D1"); elsewhere an ordinary transaction.
    fn begin_each_alone(
        &self,
        isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        self.begin_at(isolation)
    }

    /// Whether it speaks SQLite rather than PostgreSQL: a D1 store (area
    /// 5, "Actions on D1"; chunk Q20), which takes migrations written for
    /// SQLite and translates every other statement itself.
    fn speaks_sqlite(&self) -> bool {
        false
    }

    /// Begins a transaction at repeatable read: what runs outside an
    /// action, such as migrations, purge and tools.
    fn begin(&self) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        self.begin_at(Isolation::RepeatableRead)
    }

    /// Runs `writes` in order, keeping all of them or none, for a caller
    /// that needs neither their rows nor how many they changed: counts
    /// added up, as analytics are (area 16). A store that sends an action's
    /// writes at its end, D1, sends these at once with nothing read first.
    fn write_all<'a>(
        &'a self,
        writes: &'a [(&'a str, Vec<SqlValue>)],
    ) -> LocalFuture<'a, Result<(), Unwritten>> {
        Box::pin(async move {
            let nothing = |error| Unwritten {
                error,
                perhaps: false,
            };
            let mut transaction = self
                .begin_at(Isolation::ReadCommitted)
                .await
                .map_err(nothing)?;
            for (sql, params) in writes {
                if let Err(error) = transaction.execute(sql, params).await {
                    let _ = transaction.rollback().await;
                    return Err(nothing(error));
                }
            }
            transaction.commit().await.map_err(|error| Unwritten {
                perhaps: !matches!(error, StoreError::ConcurrentChange),
                error,
            })
        })
    }

    /// Runs one statement on its own, outside any transaction, so the store
    /// keeps what it did as it runs: one round trip, with no `BEGIN` or
    /// `COMMIT` to wait on. What the runtime's own short steps use, each a
    /// single statement already: the sign-in lookup, claiming and giving
    /// up an idempotency key, the response a failed action keeps, and the
    /// readiness check (chunk 4.10). A driver that can't run a statement
    /// on its own runs it in a transaction of its own, as this does.
    fn query_once<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        Box::pin(async move {
            let mut transaction = self.begin_at(Isolation::ReadCommitted).await?;
            match transaction.query(sql, params).await {
                Ok(rows) => {
                    transaction.commit().await?;
                    Ok(rows)
                }
                Err(error) => {
                    let _ = transaction.rollback().await;
                    Err(error)
                }
            }
        })
    }

    /// [`Database::query_once`] for work that has `held` transactions open
    /// already, as [`Database::begin_holding`] begins one more.
    fn query_once_holding<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
        held: &'a Holding,
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        let _ = held;
        self.query_once(sql, params)
    }

    /// Takes the lock `key` for as long as what it gives is kept: on
    /// PostgreSQL an advisory lock on a session of its own, released when
    /// that session ends, so a server that is lost lets go of it (area 11,
    /// "The WebSocket driver"; chunk WS4). `None` while another session
    /// holds it. A store that keeps no such locks, a test's, holds each at
    /// once.
    fn hold(&self, key: i64) -> LocalFuture<'_, Result<Option<Box<dyn HeldLock>>, StoreError>> {
        let _ = key;
        Box::pin(async { Ok(Some(Box::new(HeldHere) as Box<dyn HeldLock>)) })
    }
}

/// The connections one piece of work has open, in all its stores: a request,
/// a delivery, one run of a schedule. A store that weighs them counts each
/// it gives ([`Holding::one`]) until it has it back.
///
/// Work that never has two open is not counted, and costs nothing: only a
/// host that says some work may ([`Host::at_once`]) has one that counts. A
/// debug or test build always counts, and knows which was given when, so
/// that work which breaks a rule the stores rest on is found where it asks
/// ([`Holding::broken`]).
#[derive(Clone, Default)]
pub struct Holding {
    open: Option<Rc<Cell<usize>>>,
    #[cfg(debug_assertions)]
    seen: Seen,
}

/// What a debug build knows of a [`Holding`] besides its count.
#[cfg(debug_assertions)]
#[derive(Clone, Default)]
struct Seen {
    /// The place of each open one: one more than were open when it was
    /// given.
    places: Rc<std::cell::RefCell<Vec<usize>>>,
    /// Where the work asked.
    asked: Option<&'static std::panic::Location<'static>>,
}

impl Holding {
    /// What work on `host` has open, which is nothing yet.
    pub fn of(host: &dyn Host) -> Holding {
        if cfg!(debug_assertions) || host.at_once() > 1 {
            Holding {
                open: Some(Rc::default()),
                ..Holding::default()
            }
        } else {
            Holding::default()
        }
    }

    /// The same, for the place that calls this, which a debug build names
    /// when the work has broken a rule.
    #[track_caller]
    pub fn here(&self) -> Holding {
        Holding {
            open: self.open.clone(),
            #[cfg(debug_assertions)]
            seen: Seen {
                places: Rc::clone(&self.seen.places),
                asked: Some(std::panic::Location::caller()),
            },
        }
    }

    /// How many are open.
    pub fn open(&self) -> usize {
        self.open.as_ref().map_or(0, |open| open.get())
    }

    /// Counts one more, until what this gives is dropped.
    pub fn one(&self) -> HeldConnection {
        if let Some(open) = &self.open {
            open.set(open.get() + 1);
            #[cfg(debug_assertions)]
            self.seen.places.borrow_mut().push(open.get());
        }
        HeldConnection {
            #[cfg(debug_assertions)]
            place: self.open(),
            held: self.clone(),
        }
    }

    /// What a debug build finds wrong with asking for one more, where work
    /// was said to have at most `at_once` open: that it has that many, or
    /// that it kept a later one when it gave an earlier one back. Either
    /// could leave it waiting for itself. Nothing in a release build.
    pub fn broken(&self, at_once: usize) -> Option<String> {
        #[cfg(debug_assertions)]
        {
            let at = self
                .seen
                .asked
                .map_or_else(|| "a place not known".to_string(), ToString::to_string);
            let open = self.open();
            if open >= at_once {
                return Some(format!(
                    "work with {open} database connections open asked for another at {at}, and `serve::at_once` says it has at most {at_once}"
                ));
            }
            if self.seen.places.borrow().iter().any(|place| *place > open) {
                return Some(format!(
                    "work that asked for a database connection at {at} had given one back before a later one, and gives back the last it was given first"
                ));
            }
        }
        #[cfg(not(debug_assertions))]
        let _ = at_once;
        None
    }
}

/// One connection counted among those its work has open.
#[derive(Debug)]
pub struct HeldConnection {
    held: Holding,
    #[cfg(debug_assertions)]
    place: usize,
}

impl std::fmt::Debug for Holding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Holding")
            .field("open", &self.open())
            .finish_non_exhaustive()
    }
}

impl HeldConnection {
    /// Counts it no longer, and gives what its work has open besides: for a
    /// store that is about to put another in its place.
    pub fn back(&mut self) -> Holding {
        let held = std::mem::take(&mut self.held);
        if let Some(open) = &held.open {
            open.set(open.get().saturating_sub(1));
            #[cfg(debug_assertions)]
            {
                let mut places = held.seen.places.borrow_mut();
                if let Some(at) = places.iter().rposition(|place| *place == self.place) {
                    places.remove(at);
                }
            }
        }
        held
    }
}

impl Drop for HeldConnection {
    fn drop(&mut self) {
        self.back();
    }
}

/// A store as work that has other transactions open uses it: each one it
/// begins, and each statement of its own, says what those are, so the store
/// can weigh it (chunk 9.8a). [`crate::Ctx::beside`] gives one.
#[derive(Clone)]
pub struct Beside<'h> {
    database: &'h dyn Database,
    held: Holding,
}

impl std::fmt::Debug for Beside<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Beside")
            .field("held", &self.held)
            .finish_non_exhaustive()
    }
}

impl<'h> Beside<'h> {
    /// `database`, for work that has `held` open.
    pub fn new(database: &'h dyn Database, held: Holding) -> Beside<'h> {
        Beside { database, held }
    }
}

impl Database for Beside<'_> {
    fn begin_at(
        &self,
        isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        self.database.begin_holding(isolation, false, &self.held)
    }

    fn begin_read_only(
        &self,
        isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        self.database.begin_holding(isolation, true, &self.held)
    }

    fn begin_each_alone(
        &self,
        isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        self.database.begin_each_alone(isolation)
    }

    fn speaks_sqlite(&self) -> bool {
        self.database.speaks_sqlite()
    }

    fn query_once<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        self.database.query_once_holding(sql, params, &self.held)
    }

    fn hold(&self, key: i64) -> LocalFuture<'_, Result<Option<Box<dyn HeldLock>>, StoreError>> {
        self.database.hold(key)
    }
}

/// A lock [`Database::hold`] took, let go of when it is dropped.
pub trait HeldLock {
    /// Whether it is still held: on PostgreSQL, whether its session is
    /// still open, since the lock ends with it.
    fn still_held(&self) -> LocalFuture<'_, bool>;
}

/// A lock a store that keeps none holds: always.
struct HeldHere;

impl HeldLock for HeldHere {
    fn still_held(&self) -> LocalFuture<'_, bool> {
        Box::pin(async { true })
    }
}

/// An event an action emitted, waiting in its outbox until the action
/// commits (area 12), when it is written to the outbox with a delivery
/// record for each of its subscribers (chunk 6.1b).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// The event type's identity key.
    pub key: String,
    pub value: Value,
    /// Its payload, its type's contract JSON (area 12, "A payload is the
    /// contract's JSON"), as the outbox keeps it.
    pub payload: String,
    /// The identity keys of its subscribers, each delivered to on its own.
    pub subscribers: Vec<String>,
}

/// What is kept of a passkey for its ceremonies (area 8, "Passkeys"):
/// `WebAuthnCredential`'s parts that checking an answer reads (area 19),
/// never a secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasskeyParts {
    pub credential_id: Vec<u8>,
    /// The COSE_Key (RFC 9052 §7) in CBOR.
    pub public_key: Vec<u8>,
    pub sign_count: u32,
    /// WebAuthn's names: `usb`, `nfc`, `ble`, `internal`, `hybrid`.
    pub transports: Vec<String>,
    pub backup_eligible: bool,
    pub backed_up: bool,
}

/// What an answer from a device says before it is checked: the challenge
/// it answers, the passkey it is from, and on signing in the user handle
/// it gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasskeyAnswer {
    pub challenge: Vec<u8>,
    pub credential_id: Vec<u8>,
    pub user_handle: Option<Vec<u8>>,
}

/// Why a passkey ceremony couldn't go on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasskeyError {
    /// The answer doesn't check: origin, relying party, presence,
    /// verification, signature or counter. Which isn't said.
    Rejected,
    /// The origin can't be a relying party, or the state kept is no
    /// longer readable.
    Misconfigured,
}

/// The passkey ceremonies (area 8, "Passkeys"): the runtime's own on every
/// host ([`crate::webauthn::WebAuthn`]), each host giving it the generator
/// its challenges are drawn from, and `webauthn-rs` behind the same seam
/// in the tests that hold the two to the same answers. `origin` is the
/// browser session's configured origin, whose host is the relying-party
/// ID; nothing here reads the request. A ceremony's state is JSON the
/// runtime keeps server-side, used once.
pub trait Passkeys {
    /// The options for adding a passkey, as WebAuthn's
    /// `PublicKeyCredentialCreationOptionsJSON` inside `publicKey`, and
    /// the state to check the answer with: a discoverable passkey that
    /// verifies the person, with no attestation, none of `exclude` again.
    fn start_registration(
        &self,
        origin: &str,
        timeout_ms: u32,
        user_handle: [u8; 16],
        account: &str,
        exclude: &[Vec<u8>],
    ) -> Result<(String, String), PasskeyError>;

    /// The new passkey, once its answer checks against `state`.
    fn finish_registration(
        &self,
        origin: &str,
        timeout_ms: u32,
        state: &str,
        credential: &str,
    ) -> Result<PasskeyParts, PasskeyError>;

    /// The options for signing in with any of the person's discoverable
    /// passkeys, and the state to check the answer with.
    fn start_sign_in(
        &self,
        origin: &str,
        timeout_ms: u32,
    ) -> Result<(String, String), PasskeyError>;

    /// What `credential`, a device's answer as WebAuthn's `toJSON()`
    /// writes it, says before it is checked; `None` when it can't be read.
    fn read_answer(&self, credential: &str) -> Option<PasskeyAnswer>;

    /// `stored` after signing in with it: the answer checked against
    /// `state`, the user handle `user_handle` and the stored key, its
    /// counter, backup state and eligibility updated. A counter that
    /// didn't go up, when either is above zero, is `Rejected`.
    ///
    /// The answer names `origin`, as a browser's does. Where `apps` names
    /// any, it is an app's in place of a browser's, and names one of those.
    #[allow(clippy::too_many_arguments)]
    fn finish_sign_in(
        &self,
        origin: &str,
        apps: &[String],
        timeout_ms: u32,
        state: &str,
        credential: &str,
        stored: &PasskeyParts,
        user_handle: [u8; 16],
    ) -> Result<PasskeyParts, PasskeyError>;

    /// The options for confirming one request with one of `allow`, the
    /// signed-in person's passkeys (area 8, "Confirm one request with a
    /// passkey"), as WebAuthn's `PublicKeyCredentialRequestOptionsJSON`
    /// inside `publicKey`, listing them in `allowCredentials`, and the
    /// state to check the answer with: `webauthn-rs`'s passkey
    /// authentication, the person verified. No passkey to allow is
    /// `Misconfigured`, since options listing none would let any passkey
    /// answer.
    fn start_confirmation(
        &self,
        origin: &str,
        timeout_ms: u32,
        allow: &[PasskeyParts],
    ) -> Result<(String, String), PasskeyError>;

    /// `stored` after confirming with it: the answer checked against
    /// `state`, which must allow it, and the stored key, its counter,
    /// backup state and eligibility updated as `webauthn-rs` updates a
    /// passkey it authenticated. A counter that didn't go up, when either
    /// is above zero, is `Rejected`.
    fn finish_confirmation(
        &self,
        origin: &str,
        timeout_ms: u32,
        state: &str,
        credential: &str,
        stored: &PasskeyParts,
    ) -> Result<PasskeyParts, PasskeyError>;
}

/// A software authenticator (area 8, "In development and tests"; chunk
/// 5.5z2): what a browser and a device do between a passkey route's
/// options and the answer posted back, so `test_passkeys` drives the
/// generated routes for real. Only a test's host has one
/// (`test_authenticator::SoftwareAuthenticators`, natively and on workerd):
/// a `TestPasskey` exists nowhere else.
pub trait TestAuthenticators {
    /// A new device in a browser at `origin`, making a passkey from the
    /// registration `options` (`navigator.credentials.create`): the
    /// device's number and its answer, as WebAuthn's `toJSON()` writes it.
    fn create(&self, origin: &str, options: &str) -> Result<(u32, String), String>;

    /// Device `device`'s answer to the sign-in `options`
    /// (`navigator.credentials.get`).
    fn get(&self, device: u32, options: &str) -> Result<String, String>;
}

/// A document [`Outbound::get_document`] read: its status, its headers,
/// each named in lower case, and its body.
pub type Document = (u16, Vec<(String, String)>, Vec<u8>);

/// What the runtime fetches from outside on its own account (area 11,
/// "Receiving from outside"; chunk 7.7b): AWS SNS's signing certificate
/// and its subscription confirmation. The runtime decides which addresses
/// it asks for; the host keeps every request from reaching a private
/// address.
pub trait Outbound {
    /// `GET`s `url`, an HTTPS address the runtime has checked, and gives
    /// its status and body: no redirect followed, no connection made to a
    /// loopback, private, link-local or otherwise non-public address, at
    /// most `limit` bytes read and `timeout_ms` waited. Why not, for the
    /// host's log, when it can't.
    fn get<'a>(
        &'a self,
        url: &'a str,
        limit: usize,
        timeout_ms: u64,
    ) -> LocalFuture<'a, Result<(u16, Vec<u8>), String>>;

    /// `GET`s `url` as [`Outbound::get`] does, asking for JSON, and gives
    /// the answer's headers too, each named in lower case: what a client's
    /// metadata document is read with, whose `Cache-Control` says how long
    /// it is kept (area 8, "Clients named by a metadata document"; chunk
    /// V9b). A host that doesn't say gives none, and the document is kept
    /// the least time.
    fn get_document<'a>(
        &'a self,
        url: &'a str,
        limit: usize,
        timeout_ms: u64,
    ) -> LocalFuture<'a, Result<Document, String>> {
        Box::pin(async move {
            let (status, body) = self.get(url, limit, timeout_ms).await?;
            Ok((status, Vec::new(), body))
        })
    }

    /// `POST`s `form`, `application/x-www-form-urlencoded`, to `url`, an
    /// HTTPS address the runtime has checked, under the same guards as
    /// [`Outbound::get`], never repeated: what a sign-in provider's token
    /// endpoint is sent (area 8, "Providers"; chunk A7b). A host that
    /// sends none says so.
    fn post_form<'a>(
        &'a self,
        url: &'a str,
        form: &'a str,
        limit: usize,
        timeout_ms: u64,
    ) -> LocalFuture<'a, Result<(u16, Vec<u8>), String>> {
        let _ = (url, form, limit, timeout_ms);
        Box::pin(async { Err("this host posts to no provider".to_string()) })
    }

    /// `GET`s `url` as [`Outbound::get`] does, sending `headers`, which
    /// the runtime chose, besides: what GitHub's API is asked with a
    /// sign-in's access token (area 8, "Providers"; chunk N1). Neither the
    /// headers nor their values reach a log. A host that sends none says
    /// so.
    fn get_with<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(&'a str, String)],
        limit: usize,
        timeout_ms: u64,
    ) -> LocalFuture<'a, Result<(u16, Vec<u8>), String>> {
        let _ = (url, headers, limit, timeout_ms);
        Box::pin(async { Err("this host asks no provider's API".to_string()) })
    }

    /// `POST`s `form` as [`Outbound::post_form`] does, sending `headers`,
    /// which the runtime chose, besides: what an OAuth grant's token and
    /// revocation endpoints are sent, the client authenticating with HTTP
    /// Basic as RFC 6749 §2.3.1 says every provider takes (area 11,
    /// "Connecting"; chunk K12). Neither the headers, the form nor their
    /// values reach a log. A host that sends none says so.
    fn post_form_with<'a>(
        &'a self,
        url: &'a str,
        form: &'a str,
        headers: &'a [(&'a str, String)],
        limit: usize,
        timeout_ms: u64,
    ) -> LocalFuture<'a, Result<(u16, Vec<u8>), String>> {
        let _ = (url, form, headers, limit, timeout_ms);
        Box::pin(async { Err("this host posts to no provider".to_string()) })
    }
}

/// Whether `ip` is an address on the public internet, what an
/// [`Outbound`] reaches: not loopback, private, link-local, shared
/// (100.64/10), reserved, documentation, benchmarking, unspecified,
/// broadcast or multicast; IPv4 inside IPv6 judged as itself: mapped
/// (`::ffff:0:0/96`), compatible, NAT64's (`64:ff9b::/96`), 6to4's
/// (`2002::/16`) and both of Teredo's (`2001::/32`, its server and its
/// client), chunk 8.4d. Site-local (`fec0::/10`), NAT64's local-use
/// prefix (`64:ff9b:1::/48`) and the rest of the IETF's protocol block
/// (`2001::/23`) are never public. One answer for every host's guard (the
/// native host's since chunk 7.7b, moved here for the Workers host's in
/// chunk 8.2a).
pub fn public_address(ip: std::net::IpAddr) -> bool {
    use std::net::{IpAddr, Ipv4Addr};
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
                || a == 0
                || a >= 240
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (18..20).contains(&b)))
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped().or_else(|| v6.to_ipv4()) {
                return public_address(IpAddr::V4(v4));
            }
            let s = v6.segments();
            let four = |high: u16, low: u16| {
                IpAddr::V4(Ipv4Addr::from((u32::from(high) << 16) | u32::from(low)))
            };
            // NAT64's well-known prefix reaches the IPv4 address in its
            // last 32 bits.
            if s[..6] == [0x0064, 0xff9b, 0, 0, 0, 0] {
                return public_address(four(s[6], s[7]));
            }
            // 6to4 carries its IPv4 address in the 32 bits after 2002.
            if s[0] == 0x2002 {
                return public_address(four(s[1], s[2]));
            }
            // Teredo carries its server's address, and its client's with
            // every bit flipped.
            if s[0] == 0x2001 && s[1] == 0 {
                return public_address(four(s[2], s[3])) && public_address(four(!s[6], !s[7]));
            }
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || s[0] & 0xfe00 == 0xfc00
                || s[0] & 0xffc0 == 0xfe80
                || s[0] & 0xffc0 == 0xfec0
                || s[0] == 0x2001 && s[1] < 0x0200
                || s[0] == 0x2001 && s[1] == 0x0db8
                || s[0] == 0x0064 && s[1] == 0xff9b)
        }
    }
}

/// The platform: the capabilities one invocation runs against.
pub trait Host {
    /// The driver of the outside capability connection `connection` fills
    /// (area 11; chunk 7.0c): sending an email, putting a file, a
    /// provider's operation. Only the capability seam calls it
    /// ([`crate::effects::call`]), which logs, records and guards every
    /// call. `None` when the host has none by that name, as every host
    /// until a capability's driver is built; a test gives fakes in their
    /// place ([`crate::capability::Faked`]).
    fn capability(&self, connection: &str) -> Option<&dyn crate::capability::Capability> {
        let _ = connection;
        None
    }

    /// The development call log (area 17; chunk 7.2d), which keeps each
    /// provider call with its values: only `jadpo dev`'s host has one.
    fn call_log(&self) -> Option<&dyn crate::call_log::CallLog> {
        None
    }

    /// The address of the service Jadpo runs for connection `connection`
    /// (area 11, "Services"; chunk K11), as the host that started it hands
    /// it over: `http://127.0.0.1:<port>` the engine published. `None`
    /// when this host started none for it.
    fn service_address(&self, connection: &str) -> Option<String> {
        let _ = connection;
        None
    }

    /// Whether every invocation keeps its timeline (area 17, "The request
    /// timeline in `jadpo dev`"; chunk E0): only `jadpo dev`'s host does.
    fn keeps_timelines(&self) -> bool {
        false
    }

    /// Keeps what answering request `request_id` did in full, as a host
    /// that keeps timelines does (chunk E0): `jadpo dev`'s hands it to the
    /// line it prints for the request.
    fn timeline_kept(&self, request_id: &str, timeline: Box<crate::timeline::Timeline>) {
        let _ = (request_id, timeline);
    }

    /// The outcome-and-effect record each outside call is kept in (chunk
    /// 8.1c): only a test's host keeps one ([`crate::capability::Faked`]),
    /// so everywhere else a call pays only this asking. Only with the
    /// `testing` feature (chunk 8.1e).
    #[cfg(feature = "testing")]
    fn record(&self) -> Option<&crate::record::Record> {
        None
    }

    /// The key a test run's hashes are made with (area 15, "Marked fields
    /// in logs"): only a test's host has one ([`crate::capability::Faked`]),
    /// with a record or without. Only with the `testing` feature.
    #[cfg(feature = "testing")]
    fn test_hash_key(&self) -> Option<crate::test_run::HashKey> {
        None
    }

    /// The passkey ceremonies (area 8, "Passkeys"): `None` on a host that
    /// carries none, such as a test's with no store, whose passkey routes
    /// answer `authentication_misconfigured`.
    fn passkeys(&self) -> Option<&dyn Passkeys> {
        None
    }

    /// The software authenticator `test_passkeys` drives the passkey
    /// routes with (chunk 5.5z2): only a test's host has one.
    fn test_authenticators(&self) -> Option<&dyn TestAuthenticators> {
        None
    }

    /// The local issuer that stands in for `external_token`'s configured
    /// issuer (area 8, "External tokens in tests and `jadpo dev`"; chunk
    /// A3): only a test's host and `jadpo dev`'s have one, so a
    /// deployable never accepts its tokens.
    #[cfg(feature = "testing")]
    fn local_issuer(&self) -> Option<&crate::http::local_issuer::LocalIssuer> {
        None
    }

    /// The store named `store` (a connection in `app.jadpo`, area 11), or
    /// `None` when the host has none by that name.
    fn database(&self, store: &str) -> Option<&dyn Database>;

    /// The most connections one piece of the program's work has open at
    /// once, in all its stores ([`crate::serve::at_once`]), as the stores
    /// were told: one unless the host says otherwise.
    fn at_once(&self) -> usize {
        1
    }

    /// What the runtime fetches from outside on its own account (chunk
    /// 7.7b): `None` on a host that reaches nothing, where an SNS webhook
    /// is answered `503` until its certificate can be fetched.
    fn outbound(&self) -> Option<&dyn Outbound> {
        None
    }

    /// The program's telemetry on this host (area 16, "Telemetry"; chunk
    /// O1): what [`crate::serve::Serving`] hands each request's trace,
    /// metrics and logs to, and the host's log hands each event. `None`
    /// on a host that sends and keeps none, as a test's.
    fn telemetry(&self) -> Option<&crate::telemetry::Telemetry> {
        None
    }

    /// Which release of the app this is, for its analytics (area 16): the
    /// commit it was built from, or its build.
    fn release(&self) -> String {
        "dev".to_string()
    }

    /// Runs `work` once the response being answered has been handed back,
    /// without holding that response up: what the runner gives it to run
    /// a committed action's follow-on work in the background (area 12,
    /// "Where events travel"; chunk 6.1a, [`crate::runner::after_response`]).
    /// Workers' `waitUntil`, natively a task on the worker's own thread.
    /// A host with nothing to run it on, as a test's or a tool's, drops it:
    /// what an event sets off is kept in the outbox, which the minute
    /// tick sweeps (chunk 6.1b).
    fn defer(&self, work: LocalFuture<'static, ()>) {
        drop(work);
    }

    /// How long one invocation of background work of kind `invocation`
    /// may run on this host, in milliseconds from when it starts (chunk
    /// 6.7): the runner takes no more work and gives back what it holds
    /// before it ends, and every lease it takes lasts what is left of it
    /// and a margin ([`crate::budget`], [`crate::lease`]). At most the
    /// 15-minute limit of a run. Natively and under `jadpo dev`, and on a
    /// host that says nothing, that limit; on Workers its platform's, 30
    /// seconds after a response and 15 minutes for the cron (chunk 8.2a).
    fn budget_ms(&self, invocation: crate::budget::Invocation) -> u64 {
        let _ = invocation;
        crate::budget::GENEROUS_MS
    }

    /// How many of a file's rows a file helper's run reads into one batch
    /// (area 12, "How a run is kept"; chunk 6.4b): a batch's transaction
    /// commits that many items' writes and the run's position together. A
    /// test's host gives fewer, so every run resumes between batches (area
    /// 13, "Batches").
    fn rows_per_batch(&self) -> u32 {
        crate::batches::ROWS_PER_BATCH
    }

    /// The most items of a query's page one batch holds (area 12, "Limits
    /// and runtime faults"): a page its type allows to be larger is split
    /// into batches of this many, each continuing from the last item the
    /// one before committed. A test's host gives as few as its
    /// [`Host::rows_per_batch`].
    fn items_per_batch(&self) -> u32 {
        crate::batches::MOST_ITEMS_PER_BATCH
    }

    /// A future that finishes once the host begins to shut down: natively
    /// on SIGTERM, or ctrl-c under `jadpo dev` (chunk 6.7). Background
    /// work's budget ends there: the piece running is stopped and what it
    /// held given back as it was. A host that never shuts its work down so
    /// gives one that never finishes.
    fn stopping(&self) -> LocalFuture<'_, ()> {
        Box::pin(std::future::pending())
    }

    /// Runs `work` as a fresh invocation, with a budget of its own: what an
    /// invocation whose budget was spent hands on, a batch run carried on
    /// and the work it hadn't reached (chunk 6.7). Natively a task of its
    /// own on the worker's thread ([`HandOn::run`]); on Workers a fresh
    /// invocation of the Worker, a request to itself through a service
    /// binding sent [`HandOn::message`] (chunk 8.2h). A host with nothing
    /// to run it on, as a test's or a tool's, drops it: what it held was
    /// given back, and the minute tick takes it up.
    ///
    /// [`HandOn::run`]: crate::runner::HandOn::run
    /// [`HandOn::message`]: crate::runner::HandOn::message
    fn hand_on(&self, work: crate::runner::HandOn) {
        drop(work);
    }

    /// Writes the log event `event` with `fields` (area 4, "Logging"):
    /// through the deployable's log on a host that keeps one, into a test's
    /// record so both executors' events are compared, and otherwise
    /// nowhere.
    fn log(&self, event: &str, fields: serde_json::Map<String, serde_json::Value>) {
        #[cfg(feature = "testing")]
        crate::record::logged(self.record(), event, fields);
        #[cfg(not(feature = "testing"))]
        let _ = (event, fields);
    }

    /// The value of the environment variable `name` (area 10): the
    /// platform's environment, or on Workers a binding. `None` when it
    /// isn't set, or for a host with no environment, as a test's, whose
    /// settings come from `test:` values instead. Read only when the
    /// application starts ([`crate::config::load`]).
    fn variable(&self, name: &str) -> Option<String> {
        let _ = name;
        None
    }

    /// Fills `bytes` from the platform's cryptographically secure source
    /// of randomness (the operating system's, or the Web Crypto API on
    /// Workers): what a deployable's new identities take (area 5). `false`
    /// when it has none to give, as a test's host, whose invocations run
    /// under a seed instead ([`crate::Env::seed`]).
    fn random(&self, bytes: &mut [u8]) -> bool;

    /// A future that finishes `millis` milliseconds after it is made, on
    /// the platform's timer: what a route's deadline and the readiness
    /// check wait with (area 7, "Time limits" and "Health"). A host with no
    /// timer, as a test's, gives one that never finishes, so nothing runs
    /// out of time there.
    fn sleep(&self, millis: u64) -> LocalFuture<'_, ()> {
        let _ = millis;
        Box::pin(std::future::pending())
    }

    /// Gives the thread back once, so whatever else it runs (other requests
    /// a worker answers, their I/O) has a turn: what work that never waits
    /// awaits as it checks its deadline (area 7, "Time limits"). The
    /// default wakes itself at once ([`crate::yield_now`]); a host whose
    /// scheduler polls its I/O only when nothing is ready gives one that
    /// waits for that poll.
    fn yield_now(&self) -> LocalFuture<'_, ()> {
        Box::pin(crate::yield_now())
    }

    /// Runs `work`, which holds a core for as long as it takes and never
    /// waits, and finishes once it is done: a password hashed or checked
    /// ([`crate::effects::aside`]; chunk 9.2). A native host runs it off the
    /// worker's thread, so the other requests there carry on. The default
    /// runs it here, as a Worker's one thread must and a test's may.
    /// Dropped, the future gives up its result; work already begun still
    /// runs to its end.
    fn aside(&self, work: Aside) -> LocalFuture<'_, ()> {
        work();
        Box::pin(std::future::ready(()))
    }

    /// Milliseconds on the platform's monotonic clock, from any start it
    /// likes: what a route's deadline is checked against while work runs
    /// that never waits (area 7, "Time limits"), and how old the last
    /// readiness check is. `None` for a host with no timer, as a test's, so
    /// nothing runs out of time there.
    fn monotonic_ms(&self) -> Option<u64> {
        None
    }

    /// The platform's wall clock, in milliseconds since
    /// 1970-01-01T00:00:00Z: what a request a deployable answers reads as
    /// `clock.now` ([`crate::http::serve_request`]). `None` for a host with
    /// no clock, as a test's, whose clock is the test's own (area 13).
    fn now_ms(&self) -> Option<i64> {
        None
    }

    /// Counts a request against `limit` for `key` (`address <ip>`, `user
    /// <id>` or `service <id>`) at `now`, milliseconds since the epoch,
    /// and says whether it may go ahead (area 16, "Rate limits"). Natively
    /// the counters are in bounded memory, one table for all of a server's
    /// workers ([`crate::RateLimits`]; chunk 8.1l); on Workers the deployable counts in a Redis
    /// connection or Cloudflare's rate-limiting binding, and in the
    /// isolate's memory only while that can't be reached (area 16,
    /// "Rate limits"). A host that counts nothing, as a test's, lets every
    /// request through.
    fn rate_limit<'a>(
        &'a self,
        key: &'a str,
        limit: jadpo_std::http::RateLimit,
        now: i64,
    ) -> LocalFuture<'a, crate::Allowed> {
        let _ = (key, limit, now);
        Box::pin(async { crate::Allowed::Yes })
    }

    /// The slots that cap each connection's calls at once (area 11,
    /// `max_concurrent:`; chunk 7.6c): the app instance's own. Natively
    /// the process's, which every worker thread shares, and an isolate's
    /// on Workers ([`crate::slots::Slots::process`]); a test's host keeps
    /// its own, so tests side by side never wait on each other.
    fn slots(&self) -> &crate::slots::Slots {
        crate::slots::Slots::process()
    }

    /// Which share of a page's presses and updates its script checks against
    /// another copy (area 22, "When a page goes wrong"; chunk PG18): each
    /// in `jadpo dev`, and one in twenty in a deployment.
    fn page_checks(&self) -> &'static str {
        if self.keeps_timelines() { "1" } else { "0.05" }
    }

    /// What the app's route `route` answers a page with in place of being
    /// run, where a browser's report is replayed (area 17, "Replaying what
    /// the browser saw"; chunk PG17). Only that replay's host gives any.
    #[cfg(feature = "testing")]
    fn stands_in(&self, route: u32) -> Option<crate::http::StoodIn> {
        let _ = route;
        None
    }

    /// Who the app's pages are opened for where `jadpo pages check` looks at
    /// them (area 22, "Checking your own pages"; chunk PG19). Only that
    /// command's host gives any.
    #[cfg(feature = "testing")]
    fn looking(&self) -> Option<&crate::looking::Looking> {
        None
    }

    /// The page faults reported so far, each saved once (area 17, "A
    /// page's report"; chunk PG12): the app instance's own, as its slots
    /// are; a test's host keeps its own.
    fn reported(&self) -> &crate::recording::Reported {
        crate::recording::Reported::process()
    }

    /// The cache connection `connection` names (area 5, "Caches"; chunk
    /// Q9): its Redis driver, or this server's memory for `Driver.memory`;
    /// every cache in memory under `jadpo dev`, and a test's own, emptied
    /// between tests (area 13). `None` on a host with no caches, whose
    /// reads all go to the database.
    fn cache(&self, connection: &str) -> Option<std::rc::Rc<dyn crate::caches::Cache>> {
        let _ = connection;
        None
    }

    /// Whether each cache is being asked, and the clears each owes: the
    /// process's, which a server's workers share, and an isolate's on
    /// Workers ([`crate::caches::CacheHealth::process`]).
    fn cache_health(&self) -> &crate::caches::CacheHealth {
        crate::caches::CacheHealth::process()
    }

    /// The Redis connection `connection` an entity's records are kept in
    /// (area 5, "Entities in Redis"; chunk Q10): its Redis driver, this
    /// process's memory under `jadpo dev`, and a test's own, empty at the
    /// start of each test (area 13). `None` on a host that keeps none.
    fn records(&self, connection: &str) -> Option<std::rc::Rc<dyn crate::redis::Records>> {
        let _ = connection;
        None
    }

    /// The consumer of the Kafka connection `connection`, a member of its
    /// consumer group kept between ticks (area 11, "The Kafka driver";
    /// chunk L2g): a native host's driver, or a test's. `None` on a host
    /// that reads no topic, as `jadpo dev`'s.
    fn consumer(&self, connection: &str) -> Option<std::rc::Rc<dyn crate::receiving::Consumer>> {
        let _ = connection;
        None
    }

    /// The controller of the Matter connection `connection` (area 11,
    /// "Where it runs"; chunk MT1): a native host's, which holds the
    /// fabric when this server has its lock. `None` on a host that runs
    /// none, as a test's, whose fabric is simulated, or a Worker's.
    fn matter(&self, connection: &str) -> Option<std::rc::Rc<dyn crate::fabric::Controller>> {
        let _ = connection;
        None
    }

    /// The socket of the WebSocket connection `connection` (area 11, "The
    /// WebSocket driver"; chunk WS4): a native host's driver, or a test's.
    /// `None` on a host that holds no socket, as `jadpo dev`'s.
    fn socket(&self, connection: &str) -> Option<std::rc::Rc<dyn crate::sockets::Socket>> {
        let _ = connection;
        None
    }

    /// Whether what is sent to a channel is being heard now, so a socket
    /// that hears one may open: a native server waits a few seconds while
    /// it opens the connection it listens on again (area 7, "When the
    /// server stops hearing channels").
    fn channels_heard(&self) -> LocalFuture<'_, bool> {
        Box::pin(async { true })
    }

    /// Hands on what an action sent to channels, once it has committed
    /// (area 7, "Where it runs"; chunk WS3): on Workers, each message to
    /// the Durable Object holding its channel's key, in `waitUntil`. A host
    /// whose sockets hear the events store's `NOTIFY`, as a native
    /// server's do, does nothing here.
    fn channel_sent(&self, sent: &[crate::channel::Sent]) {
        let _ = sent;
    }

    /// The session of the MQTT connection `connection` (area 11, "The MQTT
    /// driver"; chunk WS5): a native host's driver, or a test's. `None` on
    /// a host that holds no session, as `jadpo dev`'s.
    fn broker(&self, connection: &str) -> Option<std::rc::Rc<dyn crate::brokers::Broker>> {
        let _ = connection;
        None
    }
}

/// A host borrowed is the host: what a wrapper such as
/// [`crate::capability::Faked`] holds when it doesn't own the host it
/// wraps.
impl<H: Host + ?Sized> Host for &H {
    fn capability(&self, connection: &str) -> Option<&dyn crate::capability::Capability> {
        (**self).capability(connection)
    }

    fn call_log(&self) -> Option<&dyn crate::call_log::CallLog> {
        (**self).call_log()
    }

    fn service_address(&self, connection: &str) -> Option<String> {
        (**self).service_address(connection)
    }

    fn keeps_timelines(&self) -> bool {
        (**self).keeps_timelines()
    }

    fn timeline_kept(&self, request_id: &str, timeline: Box<crate::timeline::Timeline>) {
        (**self).timeline_kept(request_id, timeline);
    }

    #[cfg(feature = "testing")]
    fn record(&self) -> Option<&crate::record::Record> {
        (**self).record()
    }

    #[cfg(feature = "testing")]
    fn test_hash_key(&self) -> Option<crate::test_run::HashKey> {
        (**self).test_hash_key()
    }

    fn passkeys(&self) -> Option<&dyn Passkeys> {
        (**self).passkeys()
    }

    fn test_authenticators(&self) -> Option<&dyn TestAuthenticators> {
        (**self).test_authenticators()
    }

    #[cfg(feature = "testing")]
    fn local_issuer(&self) -> Option<&crate::http::local_issuer::LocalIssuer> {
        (**self).local_issuer()
    }

    fn database(&self, store: &str) -> Option<&dyn Database> {
        (**self).database(store)
    }

    fn at_once(&self) -> usize {
        (**self).at_once()
    }

    fn outbound(&self) -> Option<&dyn Outbound> {
        (**self).outbound()
    }

    fn telemetry(&self) -> Option<&crate::telemetry::Telemetry> {
        (**self).telemetry()
    }

    fn release(&self) -> String {
        (**self).release()
    }

    fn defer(&self, work: LocalFuture<'static, ()>) {
        (**self).defer(work);
    }

    fn budget_ms(&self, invocation: crate::budget::Invocation) -> u64 {
        (**self).budget_ms(invocation)
    }

    fn rows_per_batch(&self) -> u32 {
        (**self).rows_per_batch()
    }

    fn items_per_batch(&self) -> u32 {
        (**self).items_per_batch()
    }

    fn stopping(&self) -> LocalFuture<'_, ()> {
        (**self).stopping()
    }

    fn hand_on(&self, work: crate::runner::HandOn) {
        (**self).hand_on(work);
    }

    fn log(&self, event: &str, fields: serde_json::Map<String, serde_json::Value>) {
        (**self).log(event, fields);
    }

    fn variable(&self, name: &str) -> Option<String> {
        (**self).variable(name)
    }

    fn random(&self, bytes: &mut [u8]) -> bool {
        (**self).random(bytes)
    }

    fn sleep(&self, millis: u64) -> LocalFuture<'_, ()> {
        (**self).sleep(millis)
    }

    fn yield_now(&self) -> LocalFuture<'_, ()> {
        (**self).yield_now()
    }

    fn aside(&self, work: Aside) -> LocalFuture<'_, ()> {
        (**self).aside(work)
    }

    fn monotonic_ms(&self) -> Option<u64> {
        (**self).monotonic_ms()
    }

    fn now_ms(&self) -> Option<i64> {
        (**self).now_ms()
    }

    fn rate_limit<'a>(
        &'a self,
        key: &'a str,
        limit: jadpo_std::http::RateLimit,
        now: i64,
    ) -> LocalFuture<'a, crate::Allowed> {
        (**self).rate_limit(key, limit, now)
    }

    fn slots(&self) -> &crate::slots::Slots {
        (**self).slots()
    }

    fn page_checks(&self) -> &'static str {
        (**self).page_checks()
    }

    fn reported(&self) -> &crate::recording::Reported {
        (**self).reported()
    }

    fn cache(&self, connection: &str) -> Option<std::rc::Rc<dyn crate::caches::Cache>> {
        (**self).cache(connection)
    }

    fn cache_health(&self) -> &crate::caches::CacheHealth {
        (**self).cache_health()
    }

    fn records(&self, connection: &str) -> Option<std::rc::Rc<dyn crate::redis::Records>> {
        (**self).records(connection)
    }

    fn consumer(&self, connection: &str) -> Option<std::rc::Rc<dyn crate::receiving::Consumer>> {
        (**self).consumer(connection)
    }

    fn matter(&self, connection: &str) -> Option<std::rc::Rc<dyn crate::fabric::Controller>> {
        (**self).matter(connection)
    }

    fn socket(&self, connection: &str) -> Option<std::rc::Rc<dyn crate::sockets::Socket>> {
        (**self).socket(connection)
    }

    fn channel_sent(&self, sent: &[crate::channel::Sent]) {
        (**self).channel_sent(sent);
    }

    fn channels_heard(&self) -> LocalFuture<'_, bool> {
        (**self).channels_heard()
    }

    fn broker(&self, connection: &str) -> Option<std::rc::Rc<dyn crate::brokers::Broker>> {
        (**self).broker(connection)
    }
}

/// A store that holds nothing: its transactions begin, commit and roll back
/// at once. What runs while no store is built.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoStore;

struct NoTransaction;

impl Transaction for NoTransaction {
    fn query<'a>(
        &'a mut self,
        _sql: &'a str,
        _params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
        Box::pin(async { Err(StoreError::Fault("no store holds any data".into())) })
    }

    fn execute<'a>(
        &'a mut self,
        _sql: &'a str,
        _params: &'a [SqlValue],
    ) -> LocalFuture<'a, Result<u64, StoreError>> {
        Box::pin(async { Err(StoreError::Fault("no store holds any data".into())) })
    }

    fn batch<'a>(&'a mut self, _sql: &'a str) -> LocalFuture<'a, Result<(), StoreError>> {
        Box::pin(async { Err(StoreError::Fault("no store holds any data".into())) })
    }

    fn savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.batch(SAVEPOINT)
    }

    fn release_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.batch(RELEASE_SAVEPOINT)
    }

    fn rollback_to_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
        self.batch(ROLLBACK_TO_SAVEPOINT)
    }

    fn commit(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        Box::pin(async { Ok(()) })
    }

    fn rollback(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
        Box::pin(async { Ok(()) })
    }
}

impl Database for NoStore {
    fn begin_at(
        &self,
        _isolation: Isolation,
    ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
        Box::pin(async { Ok(Box::new(NoTransaction) as Box<dyn Transaction>) })
    }
}

/// A host with no store, in memory, that runs nothing in the background:
/// what the interpreter runs a function on, and `jadpo test` a test that
/// uses no store.
#[derive(Clone, Copy, Debug, Default)]
pub struct MemoryHost {
    store: NoStore,
}

impl MemoryHost {
    pub fn new() -> MemoryHost {
        MemoryHost::default()
    }
}

impl Host for MemoryHost {
    fn database(&self, _store: &str) -> Option<&dyn Database> {
        Some(&self.store)
    }

    /// None: what runs on it runs under a seed.
    fn random(&self, _bytes: &mut [u8]) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::public_address;

    /// A host that says nothing reads a file a hundred rows a batch, and
    /// holds a query's page whole up to area 12's 1,000 items a batch,
    /// splitting a larger page into batches of 1,000.
    #[test]
    fn a_batch_holds_a_hundred_rows_of_a_file_and_a_thousand_items_of_a_page() {
        use super::Host;
        let host = super::MemoryHost::new();
        assert_eq!(host.rows_per_batch(), 100);
        assert_eq!(host.items_per_batch(), 1000);
    }

    fn public(address: &str) -> bool {
        public_address(address.parse().expect("an address"))
    }

    /// IPv4 carried inside IPv6 is judged as itself, however it is carried
    /// (chunk 8.4d).
    #[test]
    fn ipv4_inside_ipv6_is_judged_as_itself() {
        // NAT64's well-known prefix.
        assert!(public("64:ff9b::808:808"));
        assert!(public("64:ff9b::8.8.8.8"));
        assert!(!public("64:ff9b::a00:1"));
        assert!(!public("64:ff9b::127.0.0.1"));
        assert!(!public("64:ff9b::169.254.169.254"));
        assert!(!public("64:ff9b:1::808:808"), "NAT64's local-use prefix");
        // 6to4.
        assert!(public("2002:808:808::1"));
        assert!(!public("2002:a00:1::1"));
        assert!(!public("2002:7f00:1::1"));
        assert!(!public("2002:a9fe:a9fe::1"));
        // Teredo: the server's address, then the client's flipped.
        assert!(public("2001:0:808:808::f7f7:f7f7"));
        assert!(!public("2001:0:808:808::f5ff:fffe"), "a client at 10.0.0.1");
        assert!(!public("2001:0:a00:1::f7f7:f7f7"), "a server at 10.0.0.1");
        // Site-local, and the rest of the IETF's protocol block.
        assert!(!public("fec0::1"));
        assert!(!public("feff::1"));
        assert!(!public("2001:2::1"));
        assert!(!public("2001:10::1"));
        // Public IPv6 stays public.
        assert!(public("2600:1f18::1"));
        assert!(public("2001:4860:4860::8888"));
    }
}
