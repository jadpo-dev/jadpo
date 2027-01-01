//! The action boundary (docs/compiler-runtime.md §2.5), which the runtime
//! owns rather than either executor: every action is all-or-nothing (areas
//! 3 and 6). The outermost action opens the boundary; the body, which the
//! executor supplies, runs; the transaction is begun at the body's first
//! store operation ([`Ctx::transaction`]), at the isolation level the body
//! names (area 6, "Counters and other one-step updates"); when another
//! transaction changed what it read, the whole body runs again within the
//! budget; then it commits, or rolls back when the body failed, and only
//! after a commit are the events it emitted left for the runner, to be
//! delivered after the response (chunk 6.1a). An action called
//! inside another joins its transaction (area 1, "Cross-domain writes"),
//! at the caller's level, which already counts what every action it calls
//! does; so does a fixture's, since a fixture is a test-only action (area
//! 13); a test, or a fixture's caller, opens a boundary per action it
//! calls, so each commits on its own. A called action whose failure its
//! caller handles (an outcome `match`) runs inside a savepoint: when it
//! fails, what it wrote and emitted is undone and the caller carries on,
//! since the action is all-or-nothing whoever calls it (area 6).
//!
//! An action's transaction is in its own store, the one its plan names
//! (the store it writes, counting what it calls), or, with none, the first
//! store it uses. It may read another store, outside that transaction
//! (area 6, "One store per action"; chunk Q5): each other store it reads
//! is read in a read-only snapshot of that store's own, begun at its first
//! read there, which every read of that store shares and which is rolled
//! back when the action ends or an outside call goes out.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_std::policy::Gate;
use jadpo_std::read::RowVersions;
use jadpo_std::write::RowCheck;

use crate::Database as _;
use crate::ctx::{Binding, Capabilities, EmitRefused, Held, SessionEffect};
use crate::{
    Ctx, Event, Failure, Isolation, LocalFuture, Outcome, SqlType, SqlValue, StoreError, Stored,
    Transaction,
};

/// A row by its entity's table and its `id`.
type RowKey = (String, SqlValue);

/// A keyed batch run's identity: its store, its batch, its tenant and its
/// `key:` as kept (area 12, "Starting a run, and `key:`"; chunk Q20e).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeyedRun {
    pub(crate) store: String,
    pub(crate) batch: String,
    pub(crate) tenant: [u8; 16],
    pub(crate) key: String,
}

/// An action's boundary while its body runs: opened when the outermost
/// action starts, joined by every action it calls (area 6). Only this
/// module reads and writes what it holds; the context keeps it
/// ([`Ctx::open_boundary`]).
#[derive(Default)]
pub(crate) struct Boundary {
    /// The level its transaction begins at: the outermost action's.
    isolation: Isolation,
    /// Begun at the first store operation.
    transaction: Option<Box<dyn Transaction>>,
    /// The store it was begun in.
    store: Option<String>,
    /// The store its transaction is in, as the outermost action's plan
    /// says: the one it writes, counting the actions it calls, else the
    /// one its events or its record are kept in. `None` for a body with no
    /// such plan, whose transaction is in the first store it uses.
    own: Option<String>,
    /// A read-only snapshot of each other store it has read, by store,
    /// begun at its first read there (area 6, "One store per action";
    /// chunk Q5): nothing in one commits with the action, and none is
    /// open while an outside call is out.
    outside: BTreeMap<String, Box<dyn Transaction>>,
    /// What the action emitted, for after it commits.
    outbox: Vec<Event>,
    /// What it sent to channels, sent with `NOTIFY` in its transaction as
    /// it seals and kept for a test once it commits (area 12, "Sending to
    /// a channel"; chunk WS2).
    sends: Vec<crate::channel::Sent>,
    /// The runs it asked to stop, when the application keeps its runs in
    /// several stores: kept as its events are, in the store its
    /// transaction is in as it commits (area 12, "Cancelling"; chunk J2).
    cancels: Vec<[u8; 16]>,
    /// The later runs it asked for and withdrew, in order, written in the
    /// store its events are kept in as it commits (area 12, "Running an
    /// action later"; chunk SC1).
    laters: Vec<crate::later::Later>,
    /// The keyed batch runs it started in a store that holds its writes
    /// for its commit (D1), each by its store, batch, tenant and key: what
    /// a later start with the same key finds, its insert not yet sent
    /// (area 5, "Actions on D1"; chunk Q20e).
    started: Vec<(KeyedRun, [u8; 16])>,
    /// Where in `outbox` the running action's own events begin, which its
    /// allowance of [`crate::outbox::MAX_EVENTS`] counts from: 0, but for
    /// each item of a batch, an action of its own whose events join its
    /// page's (chunk 6.6a).
    allowance: usize,
    /// Its events' deliveries, once written to the outbox in its
    /// transaction as it commits (chunk 6.1b), for the runner after it
    /// commits.
    sealed: Vec<crate::outbox::Delivery>,
    /// How many events it wrote to the outbox as it sealed (chunk 6.2).
    kept: u32,
    /// The people it erased: what holds only if it commits.
    erased: Vec<Erased>,
    /// In a test, each event it kept in the outbox as it sealed, by its
    /// type's identity key: what `assert emitted` reads once it commits
    /// (area 13, "Events and query cost").
    emitted: Vec<(String, jadpo_value::Value)>,
    /// A store operation found another transaction had changed what this
    /// one read, so the body is run again.
    concurrent_change: bool,
    /// What the body did to the request's session, for its response once
    /// it commits (area 8).
    session: Option<SessionEffect>,
    /// Whether the body issued an API token or a service key, whose
    /// response is never kept for an idempotent repeat (area 8).
    issued: bool,
    /// What the body did to a `same_browser:` magic link's cookie, whose
    /// response is never kept for a repeat either (chunk 7.3b3).
    binding: Option<Binding>,
    /// Whether the body asked for a magic link, whose row its transaction
    /// holds: using one in the same action would wait on itself.
    asked: bool,
    /// Whether its open transaction has run anything but reads. One that
    /// has only read is a snapshot, which an outside call closes before
    /// it goes out (area 6, "Outside calls hold no transaction"; chunk
    /// 7.4); one that has written can't be closed, and a call is refused.
    wrote: bool,
    /// Counts the transactions it has begun and ended, so a savepoint
    /// taken in one is never sought in another ([`Undo`]).
    generation: u32,
    /// The rows its open transaction loaded while it had only read, by
    /// table: the statement reading their versions, and their ids.
    loaded: BTreeMap<String, (String, Vec<SqlValue>)>,
    /// The rows loaded in a snapshot an outside call closed, each with the
    /// version it was loaded at (the first, when two snapshots loaded it):
    /// what a write after the call holds it to.
    versions: BTreeMap<RowKey, String>,
    /// Of `versions`, the rows its open transaction checked and locked,
    /// which stay checked while their locks survive, including savepoints.
    checked: BTreeSet<RowKey>,
    /// Whether it runs what a `GET` runs (area 7, "What a route runs"; chunk
    /// G2): the graph proved it writes nothing, so its transaction is begun
    /// `READ ONLY` and asking to write is a fault, never a write.
    read_only: bool,
    /// Whether one statement is all its body asks of its read-only
    /// transaction ([`ActionBody::one_read`]).
    one_read: bool,
    /// Whether its transaction sends each write as it comes: a fixture's
    /// ([`ActionBody::each_alone`]).
    each_alone: bool,
    /// Whether it answers a `HEAD`, which serves nothing, so it keeps none
    /// of the events it emits (area 7, "A `GET` that runs an action"; chunk
    /// Q16).
    serves_nothing: bool,
    /// Whether its open transaction has updated or deleted a record, which
    /// may have left a stored file held by none (area 16, "Deleting and
    /// erasing"; chunk B3): then, in a store keeping the record of held
    /// files, the commit leaves the events that delete their bytes.
    releases: bool,
    /// The cached entries its writes may have changed, cleared once it
    /// commits (area 5, "Caches"; chunk Q9).
    clears: Vec<jadpo_std::caches::Clear>,
    /// What it has read and written of each Redis store's entities,
    /// committed as it commits (area 5, "Entities in Redis"; chunk Q10).
    redis: BTreeMap<String, crate::redis::Pending>,
}

impl Boundary {
    /// A boundary whose transaction begins at `isolation`, in `own` when
    /// its plan names the store, otherwise in the first store it uses.
    pub(crate) fn new(isolation: Isolation, own: Option<String>) -> Boundary {
        Boundary {
            isolation,
            own,
            ..Default::default()
        }
    }

    pub(crate) fn isolation(&self) -> Isolation {
        self.isolation
    }

    /// Runs what a `GET` runs from here on.
    pub(crate) fn set_each_alone(&mut self) {
        self.each_alone = true;
    }

    pub(crate) fn set_read_only(&mut self) {
        self.read_only = true;
    }

    pub(crate) fn read_only(&self) -> bool {
        self.read_only
    }

    /// Whether the statement its body is about to run, once what admits
    /// its caller has been read, ends its transaction.
    pub(crate) fn one_read(&self) -> bool {
        self.one_read
    }

    /// Answers a `HEAD` from here on: what it emits is dropped.
    pub(crate) fn set_serves_nothing(&mut self) {
        self.serves_nothing = true;
    }

    /// Its transaction in `store`, begun at the first store operation at
    /// its isolation level in the store `capabilities` give (area 6), or
    /// again after an outside call closed the last ([`Boundary::close_snapshot`]).
    /// A read of another store than its own runs outside it, in that
    /// store's snapshot ([`Boundary::outside`]). An action writes one store
    /// (area 5), so asking to write a second is a fault. `writes` when what
    /// runs in it may write: then an outside call can't close it.
    pub(crate) async fn transaction(
        &mut self,
        capabilities: &Capabilities<'_>,
        store: &str,
        writes: bool,
    ) -> Result<&mut dyn Transaction, StoreError> {
        if self.read_only && writes {
            return Err(StoreError::Fault(READ_ONLY_WRITE.into()));
        }
        let own = self.own.as_deref().or(self.store.as_deref());
        if let Some(own) = own
            && own != store
        {
            if !writes {
                return self.outside(capabilities, store).await;
            }
            return Err(StoreError::Fault(format!(
                "an action writes one store, and this one writes `{own}`, not `{store}`"
            )));
        }
        if self.transaction.is_none() {
            let Some(database) = capabilities.database(store) else {
                return Err(StoreError::Fault(format!("no store called `{store}`")));
            };
            // Beside the snapshots of other stores it has open, and what an
            // action that waits for this one has.
            let held = capabilities.held().here();
            let alone = self.each_alone && !self.read_only && database.speaks_sqlite();
            self.transaction = Some(capabilities.watched(if alone {
                database.begin_each_alone(self.isolation).await?
            } else {
                database
                    .begin_holding(self.isolation, self.read_only, &held)
                    .await?
            }));
            self.store = Some(store.to_string());
            self.generation = self.generation.wrapping_add(1);
            self.wrote = false;
            self.releases = false;
            self.loaded.clear();
            self.checked.clear();
        }
        self.wrote |= writes;
        match &mut self.transaction {
            Some(transaction) => Ok(transaction.as_mut()),
            None => Err(StoreError::Fault("no transaction".into())),
        }
    }

    /// The snapshot of `store`, another store than its own, begun now at
    /// its first read there: read-only at repeatable read, so every read of
    /// that store in the action sees one state of it (area 6, "One store
    /// per action"; chunk Q5).
    async fn outside(
        &mut self,
        capabilities: &Capabilities<'_>,
        store: &str,
    ) -> Result<&mut dyn Transaction, StoreError> {
        if !self.outside.contains_key(store) {
            let Some(database) = capabilities.database(store) else {
                return Err(StoreError::Fault(format!("no store called `{store}`")));
            };
            // Beside its own transaction and each other store's snapshot.
            let held = capabilities.held().here();
            let snapshot = capabilities.watched(
                database
                    .begin_holding(Isolation::RepeatableRead, true, &held)
                    .await?,
            );
            self.outside.insert(store.to_string(), snapshot);
        }
        match self.outside.get_mut(store) {
            Some(snapshot) => Ok(snapshot.as_mut()),
            None => Err(StoreError::Fault("no snapshot".into())),
        }
    }

    /// Rolls back the snapshot of each other store it read, having written
    /// nothing there: as it ends, and before an outside call goes out. A
    /// store that can't roll one back loses its connection, which ends it.
    pub(crate) async fn end_outside(&mut self) {
        for (_, snapshot) in std::mem::take(&mut self.outside) {
            let _ = snapshot.rollback().await;
        }
    }

    /// Ends a transaction that only reads, and each other store's snapshot,
    /// once its body is done with them.
    async fn end_read(&mut self) -> Result<(), StoreError> {
        self.end_outside().await;
        match self.transaction.take() {
            Some(transaction) => transaction.commit().await,
            None => Ok(()),
        }
    }

    /// Keeps `ids`, rows of `versions`' table its open transaction just
    /// loaded in `store`, while it has only read: the rows whose versions
    /// an outside call reads before it closes the transaction (chunk 7.4).
    /// Rows read in another store's snapshot are held to nothing.
    pub(crate) fn loaded(&mut self, store: &str, versions: &RowVersions, ids: Vec<SqlValue>) {
        if self.transaction.is_none()
            || self.wrote
            || ids.is_empty()
            || self.store.as_deref() != Some(store)
        {
            return;
        }
        let (_, kept) = self
            .loaded
            .entry(versions.table.clone())
            .or_insert_with(|| (versions.sql.clone(), Vec::new()));
        kept.extend(ids);
    }

    /// Closes its open transaction when it has only read, before an
    /// outside call goes out (area 6, "Outside calls hold no
    /// transaction"; chunk 7.4) or a password is hashed or checked (chunk
    /// 9.2b): the snapshot reads the versions of the
    /// rows it loaded, which a write after the call is held to, and rolls
    /// back, having written nothing. A transaction that has written is
    /// left open, and the call refused, though a password isn't. Each other
    /// store's snapshot is rolled back too (chunk Q5), unless that one stays
    /// open: a store gives connections on the understanding that work gives
    /// back the last it was given first (chunk 9.8a).
    pub(crate) async fn close_snapshot(&mut self) -> Result<(), StoreError> {
        if self.wrote && self.transaction.is_some() {
            return Ok(());
        }
        let closed = self.close_own_snapshot().await;
        self.end_outside().await;
        closed
    }

    /// [`Boundary::close_snapshot`] of its own transaction.
    async fn close_own_snapshot(&mut self) -> Result<(), StoreError> {
        if self.wrote {
            return Ok(());
        }
        let Some(mut transaction) = self.transaction.take() else {
            return Ok(());
        };
        self.generation = self.generation.wrapping_add(1);
        let loaded = std::mem::take(&mut self.loaded);
        for (table, (sql, mut ids)) in loaded {
            ids.sort();
            ids.dedup();
            let rows = match transaction
                .query(&sql, &[SqlValue::Array(SqlType::Uuid, ids)])
                .await
            {
                Ok(rows) => rows,
                Err(error) => {
                    let _ = transaction.rollback().await;
                    return Err(error);
                }
            };
            for row in rows {
                if let [id, SqlValue::Text(version)] = row.as_slice() {
                    // A store with no snapshot kept the version each row
                    // was loaded at, which may be older than it is now.
                    let version = transaction
                        .version_read(&table, id)
                        .unwrap_or_else(|| version.clone());
                    self.versions
                        .entry((table.clone(), id.clone()))
                        .or_insert(version);
                }
            }
        }
        transaction.rollback().await
    }

    /// Whether it loaded rows in a snapshot an outside call closed.
    pub(crate) fn loaded_before_call(&self) -> bool {
        !self.versions.is_empty()
    }

    /// Expected version for a write in the current transaction. Its
    /// caller opens the transaction first, clearing obsolete checked keys.
    pub(crate) fn expected(&self, row: &RowCheck, id: &SqlValue) -> Option<String> {
        let key = (row.table.clone(), id.clone());
        if self.checked.contains(&key) {
            None
        } else {
            self.versions.get(&key).cloned()
        }
    }

    /// A successful mutation checked and locked this row in its own WHERE.
    /// Later writes in the same transaction must accept our own new xmin.
    pub(crate) fn checked(&mut self, row: &RowCheck, id: SqlValue) {
        self.checked.insert((row.table.clone(), id));
    }

    /// Holds the row `row` names, `id`, to the version a snapshot an
    /// outside call closed loaded it at, when a mutation changed no row:
    /// read and locked in its transaction in `store`, before classifying
    /// the ordinary refusal. A row changed or gone is a concurrent change.
    pub(crate) async fn check(
        &mut self,
        capabilities: &Capabilities<'_>,
        store: &str,
        row: &RowCheck,
        id: SqlValue,
    ) -> Result<(), StoreError> {
        let key = (row.table.clone(), id);
        let Some(loaded) = self.versions.get(&key).cloned() else {
            return Ok(());
        };
        if self.checked.contains(&key) {
            return Ok(());
        }
        let transaction = self.transaction(capabilities, store, true).await?;
        let rows = transaction
            .query(&row.sql, std::slice::from_ref(&key.1))
            .await?;
        match rows.first().and_then(|found| found.first()) {
            Some(SqlValue::Text(version)) if *version == loaded => {
                self.checked.insert(key);
                Ok(())
            }
            _ => Err(StoreError::ConcurrentChange),
        }
    }

    /// Its open transaction updated or deleted a record.
    pub(crate) fn may_release(&mut self) {
        self.releases = true;
    }

    /// The store its transaction is open in, once begun.
    pub(crate) fn open_store(&self) -> Option<&str> {
        self.transaction.as_ref().and(self.store.as_deref())
    }

    /// Keeps a cancel of run `id` for its commit ([`seal`]).
    pub(crate) fn cancel(&mut self, id: [u8; 16]) {
        self.cancels.push(id);
    }

    /// Keeps a later run asked for or withdrawn for its commit (chunk
    /// SC1).
    pub(crate) fn later(&mut self, later: crate::later::Later) {
        self.laters.push(later);
    }

    /// The run it started with `keyed`'s key, its insert held for its
    /// commit (chunk Q20e).
    pub(crate) fn started_run(&self, keyed: &KeyedRun) -> Option<[u8; 16]> {
        self.started
            .iter()
            .find(|(started, _)| started == keyed)
            .map(|(_, run)| *run)
    }

    /// Keeps run `run`, started with `keyed`'s key, its insert held for
    /// its commit (chunk Q20e).
    pub(crate) fn note_started(&mut self, keyed: KeyedRun, run: [u8; 16]) {
        self.started.push((keyed, run));
    }

    /// Whether it has begun its transaction.
    pub(crate) fn has_transaction(&self) -> bool {
        self.transaction.is_some()
    }

    /// Its transaction, when it has begun one.
    pub(crate) fn open_transaction(&mut self) -> Option<&mut dyn Transaction> {
        match &mut self.transaction {
            Some(transaction) => Some(transaction.as_mut()),
            None => None,
        }
    }

    /// Queues `event`, refused past the limits of one action's events.
    pub(crate) fn emit(&mut self, event: Event) -> Result<(), EmitRefused> {
        if self.outbox.len().saturating_sub(self.allowance) >= crate::outbox::MAX_EVENTS {
            return Err(EmitRefused::TooMany);
        }
        if event.payload.len() > crate::outbox::MAX_EVENT_BYTES {
            return Err(EmitRefused::TooLarge);
        }
        self.outbox.push(event);
        Ok(())
    }

    /// Keeps `sent`, refused past one action's 1,000 messages.
    pub(crate) fn send(&mut self, sent: crate::channel::Sent) -> Result<(), EmitRefused> {
        if self.sends.len() >= jadpo_std::channel::MAX_SENDS {
            return Err(EmitRefused::TooMany);
        }
        self.sends.push(sent);
        Ok(())
    }

    /// The next action counts its events from here: an item of a batch, an
    /// action of its own whose events join its page's (chunk 6.6a).
    pub(crate) fn own_allowance(&mut self) {
        self.allowance = self.outbox.len();
    }

    pub(crate) fn set_session(&mut self, effect: SessionEffect) {
        self.session = Some(effect);
    }

    pub(crate) fn set_issued(&mut self) {
        self.issued = true;
    }

    pub(crate) fn set_binding(&mut self, binding: Binding) {
        self.binding = Some(binding);
    }

    pub(crate) fn ask_sign_in(&mut self) {
        self.asked = true;
    }

    pub(crate) fn asked_sign_in(&self) -> bool {
        self.asked
    }

    /// Another transaction changed what this one read.
    pub(crate) fn mark_changed(&mut self) {
        self.concurrent_change = true;
    }

    pub(crate) fn changed(&self) -> bool {
        self.concurrent_change
    }

    /// What it has read and written in Redis, by store (chunk Q10).
    pub(crate) fn redis_mut(&mut self) -> &mut BTreeMap<String, crate::redis::Pending> {
        &mut self.redis
    }

    pub(crate) fn take_transaction(&mut self) -> Option<Box<dyn Transaction>> {
        self.transaction.take()
    }

    /// Keeps what a write may have changed in a cache, to clear once it
    /// commits.
    pub(crate) fn clearing(&mut self, clears: &[jadpo_std::caches::Clear]) {
        self.clears.extend(clears.iter().cloned());
    }

    /// What its writes may have changed in a cache, to clear once it
    /// commits.
    pub(crate) fn take_clears(&mut self) -> Vec<jadpo_std::caches::Clear> {
        std::mem::take(&mut self.clears)
    }

    /// Keeps a person it erased, to report only once it commits.
    pub(crate) fn erased_on_commit(&mut self, erased: Erased) {
        self.erased.push(erased);
    }

    /// The people it erased.
    pub(crate) fn take_erased(&mut self) -> Vec<Erased> {
        std::mem::take(&mut self.erased)
    }

    /// In a test, the events it kept as it sealed.
    pub(crate) fn take_emitted(&mut self) -> Vec<(String, jadpo_value::Value)> {
        std::mem::take(&mut self.emitted)
    }

    /// What it sent to channels, once it has committed.
    pub(crate) fn take_sends(&mut self) -> Vec<crate::channel::Sent> {
        std::mem::take(&mut self.sends)
    }

    /// The deliveries of what it kept in the outbox as it sealed.
    pub(crate) fn take_sealed(&mut self) -> Vec<crate::outbox::Delivery> {
        std::mem::take(&mut self.sealed)
    }
}

/// How many times a body runs before a concurrent change gives up with
/// `unavailable` (area 6: "after three attempts within a second, the
/// retry budget"); [`RERUN_WINDOW_MS`] is the second.
pub const RERUN_ATTEMPTS: u32 = 3;

/// How long after its first attempt began an action may still be run
/// again after a concurrent change, on the host's monotonic clock (area
/// 6): the second of "three attempts within a second".
pub const RERUN_WINDOW_MS: u64 = 1_000;

/// When an action's first attempt begins, on the host's monotonic clock,
/// for [`may_rerun`]; `None` on a host with no clock, as a test's.
pub(crate) fn rerun_began(ctx: &Ctx<'_>) -> Option<u64> {
    ctx.host().monotonic_ms()
}

/// Whether a concurrent change found after `attempt` attempts runs the
/// action again: fewer than [`RERUN_ATTEMPTS`], and less than
/// [`RERUN_WINDOW_MS`] since the first began. A host with no clock holds
/// only the count.
pub(crate) fn may_rerun(ctx: &Ctx<'_>, attempt: u32, began: Option<u64>) -> bool {
    attempt < RERUN_ATTEMPTS
        && match (began, ctx.host().monotonic_ms()) {
            (Some(began), Some(now)) => now.saturating_sub(began) < RERUN_WINDOW_MS,
            _ => true,
        }
}

/// What a `GET`'s action asking to write is reported as. The graph proves
/// it never does (`route.run_kind`), so meeting it is a defect in Jadpo.
pub(crate) const READ_ONLY_WRITE: &str =
    "what a `GET` runs asked to write, which the compiler proved it doesn't";

/// The same for a changing call.
pub(crate) const READ_ONLY_CHANGE: &str =
    "what a `GET` runs made a changing call, which the compiler proved it doesn't";

/// An action's body, as an executor runs it; the boundary may run it more
/// than once, each time from the start.
pub trait ActionBody<'p> {
    fn run<'c>(&'c mut self, ctx: &'c mut Ctx<'p>) -> LocalFuture<'c, Outcome>;

    /// The level a boundary of its own begins its transaction at: read
    /// committed when the action loads no record, itself or through any
    /// action it calls, repeatable read otherwise, as its plan says (area
    /// 6). Joining a running action's boundary, it takes that action's.
    fn isolation(&self) -> Isolation;

    /// Whether the caller handles this action's failure (an outcome
    /// `match` or `assert … fails` on the call) rather than passing it on:
    /// then, inside a running action, it runs in a savepoint its failure
    /// returns to.
    fn caught(&self) -> bool {
        false
    }

    /// Who may call it, for an action whose line under root `policy {
    /// actions: }` needs no record (area 9, "Actions"), as its plan says:
    /// checked as it starts, before its body runs, however it is called.
    fn gate(&self) -> Option<&Gate> {
        None
    }

    /// The arguments it was called with, which a gate asking for a role
    /// in the record one of them names reads (chunk 10.13b).
    fn args(&self) -> &[jadpo_value::Value] {
        &[]
    }

    /// The site it is called from, in the frame on top of the context:
    /// where its gate's refusal is raised.
    fn site(&self) -> u32 {
        crate::Frame::ENTRY
    }

    /// The program's action it runs, by its callable's number, which its
    /// span names (chunk 10.3c); `None` for a body the runtime runs as an
    /// action of its own (a store operation alone, a route's guarantees),
    /// which keeps no span.
    fn callable(&self) -> Option<u32> {
        None
    }

    /// Whether it is one read of a store made by one statement, after which
    /// nothing is asked of its transaction: then, run as a `GET` runs, that
    /// statement takes the transaction's `COMMIT` with it
    /// ([`Transaction::last`]).
    fn one_read(&self) -> bool {
        false
    }

    /// Whether it is a fixture, which sets up a test's database: on D1
    /// its writes are sent as they come rather than as one batch at its
    /// end (area 5, "Actions on D1"; chunk Q20b).
    fn each_alone(&self) -> bool {
        false
    }

    /// The store its events are kept in when it began no transaction: the
    /// one it writes, or the one `events: { store: }` names, as its plan
    /// says (area 12, chunk 6.1b).
    fn outbox(&self) -> Option<&str> {
        None
    }

    /// The store a boundary of its own begins its transaction in, as its
    /// plan says: the one it writes, counting the actions it calls, else
    /// the one its events or its record are kept in. A read of any other
    /// store runs outside the transaction (area 6, "One store per action";
    /// chunk Q5). `None` begins it in the first store it uses.
    fn store(&self) -> Option<&str> {
        None
    }

    /// For an action whose longest way makes several changing calls, run
    /// where its key survives a retry: where the record of its steps is
    /// kept, its step shape, and the key its answers are sealed with, as
    /// its plan says (area 12; chunk 7.5b). Only a boundary of its own
    /// keeps one, and only for a runner that set [`Ctx::set_resumable`].
    fn record(&self) -> Option<crate::steps::Spec<'_>> {
        None
    }

    /// The program's JSON table, which the records it writes in Redis are
    /// written by as it commits (area 5, "Entities in Redis"; chunk Q10).
    fn json(&self) -> crate::JsonCodecs<'_> {
        crate::JsonCodecs::NONE
    }
}

/// Runs `body` once, its gate checked first, so a caller the gate refuses
/// never reaches the body, whichever executor supplies it.
async fn gated<'p>(ctx: &mut Ctx<'p>, body: &mut dyn ActionBody<'p>) -> Outcome {
    if let Some(gate) = body.gate() {
        match crate::policy::admit_with(ctx, gate, body.args(), body.site()).await {
            Stored::Value(_) => {}
            Stored::Failed(failure) | Stored::Conflict { cause: failure, .. } => {
                return Outcome::Failed(failure);
            }
            Stored::Fault(fault) => return Outcome::Fault(fault),
        }
    }
    body.run(ctx).await
}

/// What the runtime raises when an action can't finish because its store
/// can't (area 4: `unavailable`, 503, "a dependency is temporarily
/// unavailable"; raised by the runtime).
pub fn unavailable() -> Failure {
    let mut failure = Failure::new("runtime unavailable", "Unavailable", "unavailable");
    failure.kind = Some("unavailable".to_string());
    failure.status = Some(503);
    failure
}

/// [`unavailable`] for a call the provider refused, with the wait its
/// `Retry-After` asked for, in milliseconds, when it gave one: what a
/// delivery's next attempt honours (area 12, "How long between tries").
pub fn refused(wait_asked: Option<u64>) -> Failure {
    let mut failure = unavailable();
    failure.wait_asked = wait_asked;
    failure
}

/// What the runtime raises when an outside call may have acted and
/// sending it again could act twice (area 4: `outcome_unknown`, 500, "the
/// change may or may not have happened, so retrying blindly is unsafe";
/// raised by the runtime; chunk 7.0c).
pub fn outcome_unknown() -> Failure {
    let mut failure = Failure::new(
        "runtime outcome_unknown",
        "OutcomeUnknown",
        "outcome_unknown",
    );
    failure.kind = Some("outcome_unknown".to_string());
    failure.status = Some(500);
    failure
}

/// What the runtime raises when a connection can't be used as deployed:
/// no driver fills it, or its credential was refused (area 4:
/// `misconfigured`, 500; area 11; chunk 7.0c).
pub fn misconfigured() -> Failure {
    let mut failure = Failure::new("runtime misconfigured", "Misconfigured", "misconfigured");
    failure.kind = Some("misconfigured".to_string());
    failure.status = Some(500);
    failure
}

/// How a run of the body ended at the store.
enum Ended {
    Committed,
    RolledBack,
    /// Another transaction changed what it read: run it again.
    Changed,
    /// The store couldn't finish.
    Unavailable,
}

/// Runs `body` as an action: inside the running action's boundary when
/// there is one, otherwise in a boundary of its own, which commits or
/// rolls back, reruns on a concurrent change, and once it commits leaves
/// what the body emitted for the runner ([`Ctx::defer`]). Asked to hold
/// ([`Ctx::hold`]), a boundary of its own leaves a succeeding body's
/// transaction and outbox open for [`commit_held`] instead.
pub async fn action<'p>(ctx: &mut Ctx<'p>, body: &mut dyn ActionBody<'p>) -> Outcome {
    // Its span, from the start of its first run to the end of its last
    // (chunk 10.3c).
    let Some(callable) = body.callable() else {
        return bounded(ctx, body).await;
    };
    let frame = crate::Frame {
        callable,
        site: crate::Frame::ENTRY,
    };
    let begun = ctx.span_begin(crate::spans::Kind::Action, Some(frame));
    // Its values, for `jadpo watch` (chunk E6).
    if ctx.watching() {
        ctx.timeline_input(begun, body.args());
    }
    let outcome = bounded(ctx, body).await;
    if let Outcome::Value(value) = &outcome
        && ctx.watching()
    {
        ctx.timeline_output(begun, value);
    }
    ctx.span_end(begun, None, ended(&outcome));
    outcome
}

/// How `outcome` ends a span.
pub(crate) fn ended(outcome: &Outcome) -> crate::spans::Ended {
    use crate::spans::Ended;
    match outcome {
        Outcome::Value(_) => Ended::Value,
        Outcome::Failed(failure) => Ended::failed(failure),
        Outcome::Fault(fault) => Ended::fault(fault),
        // A test's own assertion, from a body a test runs as an action.
        Outcome::Assertion(_) => Ended::Fault("assertion"),
    }
}

/// [`action`], its span kept by the caller.
async fn bounded<'p>(ctx: &mut Ctx<'p>, body: &mut dyn ActionBody<'p>) -> Outcome {
    if ctx.in_action() {
        return if body.caught() {
            caught(ctx, body).await
        } else {
            gated(ctx, body).await
        };
    }
    // The record of its steps, kept where its key survives a retry
    // (chunk 7.5b): opened before its first run, closed after its last.
    match crate::steps::open(ctx, body.record()).await {
        Ok(_) => {}
        Err(unanswered) => {
            return match unanswered {
                crate::effects::Unanswered::Fault(kind) => {
                    Outcome::Fault(ctx.fault(kind, crate::Frame::ENTRY))
                }
                crate::effects::Unanswered::Failure(failure) => {
                    Outcome::Failed(Box::new(Failure {
                        frames: ctx.frames(),
                        ..*failure
                    }))
                }
                crate::effects::Unanswered::Failed(_) => Outcome::Failed(Box::new(Failure {
                    frames: ctx.frames(),
                    ..unavailable()
                })),
            };
        }
    }
    let outcome = own(ctx, body).await;
    crate::steps::close(ctx);
    outcome
}

/// [`action`] in a boundary of its own.
async fn own<'p>(ctx: &mut Ctx<'p>, body: &mut dyn ActionBody<'p>) -> Outcome {
    let read_only = ctx.take_read_only();
    let serves_nothing = ctx.take_serves_nothing();
    let hold = ctx.own_boundary();
    let isolation = body.isolation();
    let own_store = body.store().map(str::to_string);
    let mut attempt = 1;
    // Run again after a concurrent change, its keyed calls take the same
    // steps, so each sends the same key (area 12, "Keys"; chunk 7.2c).
    let steps = ctx.steps();
    // Where its calls start in the invocation's log: an unkeyed change
    // among them that went out is never sent again (chunk 7.9a).
    let mark = ctx.capabilities().calls().len();
    let began = rerun_began(ctx);
    loop {
        ctx.set_steps(steps);
        crate::steps::rewind(ctx);
        ctx.open_boundary(isolation, own_store.clone());
        if read_only && let Some(boundary) = ctx.boundary_mut() {
            boundary.set_read_only();
            // One held open is ended by whoever takes it.
            boundary.one_read = body.one_read() && !hold;
        }
        if serves_nothing && let Some(boundary) = ctx.boundary_mut() {
            boundary.set_serves_nothing();
        }
        if body.each_alone()
            && let Some(boundary) = ctx.boundary_mut()
        {
            boundary.set_each_alone();
        }
        let mut outcome = gated(ctx, body).await;
        // A run that ends before replaying every recorded step no longer
        // runs as the record's did (chunk 7.5b).
        if matches!(outcome, Outcome::Value(_))
            && let Err(kind) = crate::steps::finished(ctx).await
        {
            outcome = Outcome::Fault(ctx.fault(kind, crate::Frame::ENTRY));
        }
        if matches!(outcome, Outcome::Value(_)) {
            outcome = sealed(ctx, body.outbox(), outcome).await;
        }
        let mut boundary = ctx.close_boundary();
        boundary.end_outside().await;
        let succeeded = matches!(outcome, Outcome::Value(_));
        // What it wrote in Redis commits first, all of it or none (area
        // 5, "Entities in Redis"; chunk Q10): an action writing there
        // writes nothing in a database, so its transaction, if any, only
        // read.
        let mut redis_down = false;
        // `jadpo call --rollback` (chunk E0d): nothing is kept, in Redis or
        // the database, and nothing it emitted is delivered.
        if ctx.rolls_back() {
            if let Some(transaction) = boundary.transaction {
                let _ = transaction.rollback().await;
            }
            return outcome;
        }
        if succeeded && !boundary.concurrent_change {
            let pending = std::mem::take(&mut boundary.redis);
            match crate::redis::commit_all(ctx, pending, body.json()).await {
                crate::redis::Committed::Made => {}
                crate::redis::Committed::Changed => boundary.concurrent_change = true,
                crate::redis::Committed::Unavailable => redis_down = true,
            }
        }
        if hold && succeeded && !boundary.concurrent_change && !redis_down {
            ctx.keep_held(Held {
                transaction: boundary.transaction,
                deliveries: boundary.sealed,
                erased: boundary.erased,
                emitted: boundary.emitted,
                sent: boundary.sends,
                kept: boundary.kept,
                session: boundary.session,
                issued: boundary.issued,
                binding: boundary.binding,
                clears: boundary.clears,
            });
            return outcome;
        }
        let ended = match boundary.transaction {
            _ if redis_down => {
                if let Some(transaction) = boundary.transaction {
                    let _ = transaction.rollback().await;
                }
                Ended::Unavailable
            }
            _ if boundary.concurrent_change => {
                if let Some(transaction) = boundary.transaction {
                    let _ = transaction.rollback().await;
                }
                Ended::Changed
            }
            Some(transaction) if succeeded => match transaction.commit().await {
                Ok(()) => Ended::Committed,
                Err(StoreError::ConcurrentChange) => Ended::Changed,
                Err(_) => Ended::Unavailable,
            },
            // A failed body's own outcome stands whatever the rollback
            // says: nothing it wrote is kept either way.
            Some(transaction) => {
                let _ = transaction.rollback().await;
                Ended::RolledBack
            }
            None if succeeded => Ended::Committed,
            None => Ended::RolledBack,
        };
        match ended {
            Ended::Committed => {
                ctx.background_mut().count_kept(boundary.kept);
                confirm_erased(ctx, boundary.erased);
                ctx.note_emitted(boundary.emitted);
                ctx.note_sent(boundary.sends);
                committed(ctx, boundary.sealed);
                cleared(ctx, &boundary.clears).await;
                return outcome;
            }
            Ended::RolledBack => return outcome,
            // A change with no key that went out would act again on a
            // rerun: the action stops there for an operator instead (area
            // 16, "Parked, never sent again blindly"; chunk 7.9a).
            Ended::Changed if ctx.capabilities().may_have_acted(mark) => {
                return Outcome::Failed(Box::new(Failure {
                    frames: ctx.frames(),
                    ..outcome_unknown()
                }));
            }
            Ended::Changed if may_rerun(ctx, attempt, began) => attempt += 1,
            Ended::Changed | Ended::Unavailable => {
                return Outcome::Failed(Box::new(Failure {
                    frames: ctx.frames(),
                    ..unavailable()
                }));
            }
        }
    }
}

/// Someone an action erased, reported only once it commits: for what a
/// test's erasure checks, and the access record.
#[derive(Debug)]
pub(crate) struct Erased {
    pub entity: String,
    pub id: String,
    pub fields: serde_json::Map<String, serde_json::Value>,
}

/// What a committed action's erasures leave: each person's access record,
/// and what a test's erasure checks.
pub(crate) fn confirm_erased(ctx: &mut Ctx<'_>, erased: Vec<Erased>) {
    for erased in erased {
        ctx.host().log("privacy.erased", erased.fields);
        ctx.note_erased(erased.entity, erased.id);
    }
}

/// Clears what a committed action's writes may have changed in a cache
/// (area 5, "The running app keeps caches current"; chunk Q9), before its
/// response goes.
pub(crate) async fn cleared(ctx: &Ctx<'_>, clears: &[jadpo_std::caches::Clear]) {
    if !crate::parts::CACHES || clears.is_empty() {
        return;
    }
    let now = crate::steps::wall(ctx);
    crate::boxed(|| async {
        crate::caches::clear(ctx.host(), &crate::caches::merged(clears), now).await;
    })
    .await;
}

/// Leaves the deliveries of what a committed action emitted for the
/// runner, to run after the response (area 12; chunks 6.1a and 6.1b).
pub(crate) fn committed(ctx: &mut Ctx<'_>, deliveries: Vec<crate::outbox::Delivery>) {
    if !deliveries.is_empty() {
        ctx.defer(crate::runner::Deferred::Deliveries(deliveries));
    }
}

/// `outcome`, a body's success, once what commits with its writes is
/// written in its transaction ([`seal`]); the failure the action ends in
/// when the store couldn't keep it.
async fn sealed(ctx: &mut Ctx<'_>, outbox: Option<&str>, outcome: Outcome) -> Outcome {
    match seal(ctx, outbox).await {
        Ok(()) => outcome,
        Err(StoreError::ConcurrentChange) => {
            ctx.concurrent_change();
            outcome
        }
        Err(StoreError::Fault(reason)) => {
            Outcome::Fault(ctx.fault(crate::FaultKind::Defect(reason), crate::Frame::ENTRY))
        }
        Err(_) => Outcome::Failed(Box::new(Failure {
            frames: ctx.frames(),
            ..unavailable()
        })),
    }
}

/// Writes what commits with a succeeding body's writes, in its
/// transaction (area 12, chunk 6.1b): each event it emitted in the
/// outbox, with a delivery record for each subscriber, in the store its
/// transaction is in, or, having begun none, the store `outbox` names;
/// and then, for a subscriber's delivery, its handled record in the store
/// its transaction is in once those are written, so an action that only
/// emits keeps one beside its events (chunk 6.6a).
pub(crate) async fn seal(ctx: &mut Ctx<'_>, outbox: Option<&str>) -> Result<(), StoreError> {
    // Kept for a rerun after a concurrent change; the runner clears it.
    let handled = ctx.background().handled().cloned();
    // A stored file its changes left held by none is marked as being
    // deleted, with the event that deletes its bytes, in the same commit
    // (area 16, "Deleting and erasing"; chunk B3).
    let releasing = ctx.boundary().and_then(|boundary| {
        boundary
            .store
            .clone()
            .filter(|_| boundary.releases && boundary.transaction.is_some())
    });
    if let Some(store) = releasing.filter(|store| ctx.started().files().keeps(store)) {
        let now = crate::steps::wall(ctx);
        let started = ctx.started();
        let transaction = ctx.transaction(&store).await?;
        let released = crate::files::released(transaction, now, started.files()).await?;
        if let Some(boundary) = ctx.boundary_mut() {
            boundary.releases = false;
            boundary.outbox.extend(released);
        }
    }
    // Each record searched in an engine its writes changed, with the event
    // that keeps it there, in the same commit (area 16, "An engine instead
    // of PostgreSQL"; chunk C4).
    let searched = ctx.boundary().and_then(|boundary| {
        boundary
            .store
            .clone()
            .filter(|_| boundary.wrote && !boundary.read_only && boundary.transaction.is_some())
    });
    if let Some(store) = searched.filter(|store| ctx.started().search().keeps(store)) {
        let started = ctx.started();
        let transaction = ctx.transaction(&store).await?;
        let changed = crate::search::take(transaction, started.search()).await?;
        if let Some(boundary) = ctx.boundary_mut() {
            boundary.outbox.extend(changed);
        }
    }
    // What a test's `assert emitted` reads (area 13).
    #[cfg(feature = "testing")]
    let noting = ctx.background().between_steps().is_some();
    #[cfg(not(feature = "testing"))]
    let noting = false;
    let Some(boundary) = ctx.boundary_mut() else {
        return Ok(());
    };
    let mut events = std::mem::take(&mut boundary.outbox);
    // A `HEAD` serves nothing, so a count of what a `GET` serves counts
    // only `GET`s (chunk Q16).
    if boundary.serves_nothing {
        events.clear();
    }
    let emitted: Vec<(String, jadpo_value::Value)> = if noting {
        events
            .iter()
            .map(|event| (event.key.clone(), event.value.clone()))
            .collect()
    } else {
        Vec::new()
    };
    // What a `GET` runs may emit an event, so a subscriber can count a
    // read (area 7; Richard, 2026-11-07): its transaction is `READ ONLY`,
    // so the event is kept in one of its own.
    let apart = boundary.read_only.then_some(boundary.isolation);
    if !events.is_empty() {
        let open = boundary.store.clone();
        let Some(store) = open.or_else(|| outbox.map(str::to_string)) else {
            return Err(StoreError::Fault(
                "an action emitted events with no store to keep them in".into(),
            ));
        };
        let mut sealed = crate::outbox::Sealed {
            outbox: Vec::with_capacity(events.len()),
            deliveries: Vec::new(),
        };
        // The host's time, never a record's fixed `clock.now` (chunk 7.9a).
        let emitted_at = crate::steps::wall(ctx);
        let trace = ctx.trace();
        let depth = ctx.chain();
        for event in events {
            let Some(id) = ctx.new_id() else {
                return Err(StoreError::Fault(
                    "no random bytes for an event's identity".into(),
                ));
            };
            for subscriber in &event.subscribers {
                let Some(delivery) = ctx.new_id() else {
                    return Err(StoreError::Fault(
                        "no random bytes for a delivery's identity".into(),
                    ));
                };
                sealed.deliveries.push(crate::outbox::Delivery {
                    store: store.clone(),
                    id: delivery,
                    outbox: id,
                    subscriber: subscriber.clone(),
                    event: event.key.clone(),
                    value: event.value.clone(),
                    emitted_at,
                    trace,
                    depth,
                });
            }
            sealed.outbox.push((id, event.key, event.payload));
        }
        let written = u32::try_from(sealed.outbox.len()).unwrap_or(u32::MAX);
        match apart {
            Some(isolation) => {
                let Some(database) = ctx.beside(&store) else {
                    return Err(StoreError::Fault(format!("no store called `{store}`")));
                };
                // What it read is over; that transaction ends before the
                // events' own begins, so a GET that emits uses one database
                // connection at a time.
                let read = match ctx.boundary_mut() {
                    Some(boundary) => boundary.end_read().await,
                    None => Ok(()),
                };
                let mut own = ctx
                    .capabilities()
                    .watched(database.begin_at(isolation).await?);
                if let Err(error) =
                    crate::outbox::write(own.as_mut(), &sealed, emitted_at, trace, depth).await
                {
                    let _ = own.rollback().await;
                    return Err(error);
                }
                own.commit().await?;
                // A read that couldn't end leaves its events kept and
                // itself unanswered, as one that ends last does.
                read.map_err(|error| match error {
                    StoreError::ConcurrentChange => error,
                    _ => StoreError::Unavailable,
                })?;
            }
            None => {
                let transaction = ctx.transaction(&store).await?;
                crate::outbox::write(transaction, &sealed, emitted_at, trace, depth).await?;
            }
        }
        if let Some(boundary) = ctx.boundary_mut() {
            boundary.sealed = sealed.deliveries;
            boundary.kept = written;
            boundary.emitted = emitted;
        }
    }
    // What it sent to channels goes with `NOTIFY` in the same transaction,
    // so it goes only if the action commits (area 7, "Where it runs";
    // chunk WS2), to every native server of the app on the store. A store
    // that speaks SQLite has no `NOTIFY`. A Worker also hands each message
    // to its key's Durable Object once the action commits
    // (`Host::channel_sent`, chunk WS3).
    let sends = ctx
        .boundary()
        .map(|boundary| boundary.sends.clone())
        .unwrap_or_default();
    if !sends.is_empty() {
        let open = ctx.boundary().and_then(|boundary| boundary.store.clone());
        let Some(store) = open.or_else(|| outbox.map(str::to_string)) else {
            return Err(StoreError::Fault(
                "an action sent to a channel with no store to send it from".into(),
            ));
        };
        let speaks_sqlite = ctx
            .beside(&store)
            .is_some_and(|database| database.speaks_sqlite());
        if !speaks_sqlite {
            let now = crate::steps::wall(ctx);
            let mut ids: Vec<[u8; 16]> = Vec::new();
            for message in &sends {
                if crate::channel::kept_as_row(message) {
                    let Some(id) = ctx.new_id() else {
                        return Err(StoreError::Fault(
                            "no random bytes for a channel message's identity".into(),
                        ));
                    };
                    ids.push(id);
                }
            }
            let mut ids = ids.into_iter();
            let transaction = ctx.transaction(&store).await?;
            crate::channel::notify(transaction, &sends, &mut || ids.next(), now).await?;
        }
    }
    // The runs it asked to stop, when the application keeps runs in
    // several stores, beside its events (chunk J2).
    let cancels = ctx
        .boundary_mut()
        .map(|boundary| std::mem::take(&mut boundary.cancels))
        .unwrap_or_default();
    if !cancels.is_empty() {
        let open = ctx.boundary().and_then(|boundary| boundary.store.clone());
        let Some(store) = open.or_else(|| outbox.map(str::to_string)) else {
            return Err(StoreError::Fault(
                "an action cancelled a run with no store to keep the cancel in".into(),
            ));
        };
        let now = ctx.now();
        let transaction = ctx.transaction(&store).await?;
        for id in cancels {
            transaction
                .execute(
                    crate::batches::CANCEL,
                    &[
                        crate::SqlValue::Uuid(id),
                        crate::SqlValue::Timestamp(now.saturating_mul(1000)),
                    ],
                )
                .await?;
        }
    }
    // The later runs it asked for and withdrew, beside its events (chunk
    // SC1).
    let laters = ctx
        .boundary_mut()
        .map(|boundary| std::mem::take(&mut boundary.laters))
        .unwrap_or_default();
    if !laters.is_empty() {
        let open = ctx.boundary().and_then(|boundary| boundary.store.clone());
        let Some(store) = open.or_else(|| outbox.map(str::to_string)) else {
            return Err(StoreError::Fault(
                "an action asked for a later run with no store to keep it in".into(),
            ));
        };
        let now = crate::steps::wall(ctx);
        crate::later::write(ctx, laters, &store, now).await?;
    }
    // The store the transaction is in now, the outbox's when only it
    // began one.
    let open = ctx.boundary().and_then(|boundary| boundary.store.clone());
    if let Some(handled) = handled
        && open.as_deref() == Some(handled.store.as_str())
    {
        let now = crate::steps::wall(ctx);
        let transaction = ctx.transaction(&handled.store).await?;
        transaction
            .execute(
                crate::outbox::INSERT_HANDLED,
                &[
                    crate::SqlValue::Uuid(handled.id),
                    crate::outbox::micros(now),
                ],
            )
            .await?;
    }
    // The record of its steps goes in the same commit (chunk 7.5b).
    crate::steps::seal(ctx).await
}

/// Commits what a held boundary left open, first running `then`, one
/// statement that changes one row, in its transaction, or on its own in
/// `store` when the body began none, and once it has committed leaves its
/// events for the runner. `Err` when the store couldn't commit: nothing it
/// wrote is kept, and the caller runs the action again on a concurrent
/// change and answers `unavailable` otherwise.
pub async fn commit_held(
    ctx: &mut Ctx<'_>,
    held: Held,
    then: Option<(&str, &str, &[crate::SqlValue])>,
) -> Result<(), StoreError> {
    let Held {
        transaction,
        deliveries,
        kept,
        erased,
        emitted,
        sent,
        clears,
        ..
    } = held;
    if let Some((store, sql, params)) = then {
        // A claim that lapsed and was taken by another request can't be
        // written over: nothing is kept, and a retry runs again.
        let lapsed = |changed: Result<u64, StoreError>| match changed {
            Ok(1) => Ok(()),
            Ok(_) => Err(StoreError::Unavailable),
            Err(error) => Err(error),
        };
        match transaction {
            Some(mut open) => {
                if let Err(error) = lapsed(open.execute(sql, params).await) {
                    let _ = open.rollback().await;
                    return Err(error);
                }
                open.commit().await?;
            }
            // Nothing else to keep with it: the one statement, on its own.
            None => {
                let database = ctx
                    .beside(store)
                    .ok_or_else(|| StoreError::Fault(format!("no store called `{store}`")))?;
                let changed = database.query_once(sql, params).await;
                lapsed(changed.map(|rows| rows.len() as u64))?;
            }
        }
        ctx.background_mut().count_kept(kept);
        confirm_erased(ctx, erased);
        ctx.note_emitted(emitted);
        ctx.note_sent(sent);
        committed(ctx, deliveries);
        cleared(ctx, &clears).await;
        return Ok(());
    }
    if let Some(open) = transaction {
        open.commit().await?;
    }
    ctx.background_mut().count_kept(kept);
    confirm_erased(ctx, erased);
    ctx.note_emitted(emitted);
    ctx.note_sent(sent);
    committed(ctx, deliveries);
    cleared(ctx, &clears).await;
    Ok(())
}

/// Runs `body`, called inside a running action by a caller that handles
/// its failure, so that a failure leaves nothing it did behind: its writes
/// are undone back to a savepoint taken before it ran (a refused statement
/// among them, so the transaction carries on), or, when it began the
/// transaction itself, the transaction is rolled back and the caller's
/// next store operation begins a fresh one; what it emitted is dropped,
/// and what it did to the request's session (a `sessions.start` or
/// `sessions.end`, or a token or key it issued) is forgotten, so the
/// response sets no cookie for a session that was never kept.
async fn caught<'p>(ctx: &mut Ctx<'p>, body: &mut dyn ActionBody<'p>) -> Outcome {
    let undo = match Undo::take(ctx).await {
        Ok(undo) => undo,
        Err(outcome) => return outcome,
    };
    let outcome = gated(ctx, body).await;
    undo.settle(ctx, outcome).await
}

/// What a call inside a running action that is undone alone when it fails
/// returns to (area 6): a savepoint when the transaction is open, and what
/// the boundary held before it. The runner runs each item of a batch the
/// same way ([`crate::runner::Batch`]).
pub(crate) struct Undo {
    open: bool,
    /// Which transaction was open: an outside call the call makes closes
    /// a snapshot, and its savepoint with it (chunk 7.4).
    generation: u32,
    emitted: usize,
    sent: usize,
    cancelled: usize,
    later: usize,
    started: usize,
    session: Option<SessionEffect>,
    issued: bool,
    binding: Option<Binding>,
    checked: BTreeSet<RowKey>,
    /// What it had read and written in Redis (chunk Q10).
    redis: BTreeMap<String, crate::redis::Pending>,
}

impl Undo {
    /// Marks where the call returns to if it fails; `Err` with the
    /// outcome the call ends in when the store couldn't.
    pub(crate) async fn take(ctx: &mut Ctx<'_>) -> Result<Undo, Outcome> {
        let undo = match ctx.boundary() {
            Some(boundary) => Undo {
                open: boundary.transaction.is_some(),
                generation: boundary.generation,
                emitted: boundary.outbox.len(),
                sent: boundary.sends.len(),
                cancelled: boundary.cancels.len(),
                later: boundary.laters.len(),
                started: boundary.started.len(),
                session: boundary.session.clone(),
                issued: boundary.issued,
                binding: boundary.binding.clone(),
                checked: boundary.checked.clone(),
                redis: boundary.redis.clone(),
            },
            None => Undo {
                open: false,
                generation: 0,
                emitted: 0,
                sent: 0,
                cancelled: 0,
                later: 0,
                started: 0,
                session: None,
                issued: false,
                binding: None,
                checked: BTreeSet::new(),
                redis: BTreeMap::new(),
            },
        };
        if undo.open
            && let Some(Err(error)) = savepoint(ctx, Mark::Take).await
        {
            return Err(lost(ctx, error));
        }
        Ok(undo)
    }

    /// The call ended in `outcome`: what it did stands when it gave its
    /// value, and is undone when it failed or faulted, so a batch's item
    /// that faulted leaves nothing behind either (chunk 6.4).
    pub(crate) async fn settle(self, ctx: &mut Ctx<'_>, outcome: Outcome) -> Outcome {
        let failed = !matches!(outcome, Outcome::Value(_));
        // An outside call the call made closed the snapshot its savepoint
        // was taken in: whatever transaction is open now is the call's own
        // (chunk 7.4).
        let same = ctx
            .boundary()
            .is_some_and(|boundary| boundary.generation == self.generation);
        if self.open && same {
            let mark = if failed { Mark::Return } else { Mark::Release };
            if let Some(Err(error)) = savepoint(ctx, mark).await {
                return lost(ctx, error);
            }
        } else if failed && let Some(boundary) = ctx.boundary_mut() {
            if !self.open {
                boundary.store = None;
            }
            if let Some(transaction) = boundary.transaction.take() {
                boundary.generation = boundary.generation.wrapping_add(1);
                let _ = transaction.rollback().await;
            }
        }
        if failed && let Some(boundary) = ctx.boundary_mut() {
            // ROLLBACK TO releases locks acquired after the savepoint.
            // Checks established before it survive; those inside do not.
            boundary.checked = if self.open && same {
                self.checked
            } else {
                BTreeSet::new()
            };
            boundary.outbox.truncate(self.emitted);
            boundary.sends.truncate(self.sent);
            boundary.cancels.truncate(self.cancelled);
            boundary.laters.truncate(self.later);
            boundary.started.truncate(self.started);
            boundary.session = self.session;
            boundary.issued = self.issued;
            boundary.binding = self.binding;
            boundary.redis = self.redis;
        }
        outcome
    }
}

/// What [`caught`] does with its savepoint.
enum Mark {
    Take,
    Release,
    Return,
}

async fn savepoint(ctx: &mut Ctx<'_>, mark: Mark) -> Option<Result<(), StoreError>> {
    let transaction = ctx.boundary_mut()?.open_transaction()?;
    Some(match mark {
        Mark::Take => transaction.savepoint().await,
        Mark::Release => transaction.release_savepoint().await,
        Mark::Return => transaction.rollback_to_savepoint().await,
    })
}

/// The store couldn't keep the savepoint: the action can't finish.
fn lost(ctx: &mut Ctx<'_>, error: StoreError) -> Outcome {
    if matches!(error, StoreError::ConcurrentChange) {
        ctx.concurrent_change();
    }
    Outcome::Failed(Box::new(Failure {
        frames: ctx.frames(),
        ..unavailable()
    }))
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use jadpo_std::policy::Callers;
    use jadpo_value::Value;

    use super::*;
    use crate::{Database, Env, Event, Fault, FaultKind, Host, Places, Row, Transaction, block_on};

    /// A store that writes down what happens to it, and reports a
    /// concurrent change at the first `changes` commits. Its one row,
    /// [`ROW`], is at `version`: what [`VERSIONS`] reads and [`CHECK`]
    /// finds, each written down too, as are savepoints once `savepoints`.
    #[derive(Default)]
    struct Log {
        lines: RefCell<Vec<String>>,
        changes: RefCell<u32>,
        version: RefCell<String>,
        savepoints: std::cell::Cell<bool>,
        /// The host's monotonic clock, when it has one, moved on by
        /// `tick` at every begin.
        clock: std::cell::Cell<Option<u64>>,
        tick: std::cell::Cell<u64>,
    }

    const ROW: [u8; 16] = [7; 16];

    fn versions() -> RowVersions {
        RowVersions {
            table: "todo".into(),
            id: 0,
            sql: "VERSIONS".into(),
        }
    }

    fn check() -> RowCheck {
        RowCheck {
            table: "todo".into(),
            id: jadpo_std::write::WriteSource::Input(0),
            sql: "CHECK".into(),
            version: 0,
        }
    }

    struct Tx(Rc<Log>);

    impl Transaction for Tx {
        fn query<'a>(
            &'a mut self,
            sql: &'a str,
            _params: &'a [SqlValue],
        ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
            let log = Rc::clone(&self.0);
            Box::pin(async move {
                let version = SqlValue::Text(log.version.borrow().clone());
                Ok(match sql {
                    "VERSIONS" => {
                        log.lines.borrow_mut().push("versions".into());
                        vec![vec![SqlValue::Uuid(ROW), version]]
                    }
                    "CHECK" => {
                        log.lines.borrow_mut().push("check".into());
                        vec![vec![version]]
                    }
                    _ => Vec::new(),
                })
            })
        }

        fn savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
            if self.0.savepoints.get() {
                self.0.lines.borrow_mut().push("savepoint".into());
            }
            Box::pin(async { Ok(()) })
        }

        fn release_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
            if self.0.savepoints.get() {
                self.0.lines.borrow_mut().push("release".into());
            }
            Box::pin(async { Ok(()) })
        }

        fn rollback_to_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
            if self.0.savepoints.get() {
                self.0.lines.borrow_mut().push("return".into());
            }
            Box::pin(async { Ok(()) })
        }

        fn execute<'a>(
            &'a mut self,
            _sql: &'a str,
            _params: &'a [SqlValue],
        ) -> LocalFuture<'a, Result<u64, StoreError>> {
            Box::pin(async { Ok(0) })
        }

        fn batch<'a>(&'a mut self, _sql: &'a str) -> LocalFuture<'a, Result<(), StoreError>> {
            Box::pin(async { Ok(()) })
        }

        fn commit(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
            let log = Rc::clone(&self.0);
            Box::pin(async move {
                let mut changes = log.changes.borrow_mut();
                if *changes > 0 {
                    *changes -= 1;
                    log.lines.borrow_mut().push("changed".into());
                    return Err(StoreError::ConcurrentChange);
                }
                log.lines.borrow_mut().push("commit".into());
                Ok(())
            })
        }

        fn rollback(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
            let log = Rc::clone(&self.0);
            Box::pin(async move {
                log.lines.borrow_mut().push("rollback".into());
                Ok(())
            })
        }
    }

    struct Store(Rc<Log>);

    impl Database for Store {
        fn begin_at(
            &self,
            isolation: Isolation,
        ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
            let log = Rc::clone(&self.0);
            Box::pin(async move {
                let line = match isolation {
                    Isolation::RepeatableRead => "begin".to_string(),
                    other => format!("begin {}", other.word()),
                };
                log.lines.borrow_mut().push(line);
                if let Some(now) = log.clock.get() {
                    log.clock.set(Some(now + log.tick.get()));
                }
                Ok(Box::new(Tx(log)) as Box<dyn Transaction>)
            })
        }
    }

    struct Recorded {
        store: Store,
        log: Rc<Log>,
    }

    impl Recorded {
        fn new(changes: u32) -> Recorded {
            let log = Rc::new(Log::default());
            *log.changes.borrow_mut() = changes;
            Recorded {
                store: Store(Rc::clone(&log)),
                log,
            }
        }

        fn lines(&self) -> Vec<String> {
            self.log.lines.borrow().clone()
        }
    }

    impl Host for Recorded {
        fn database(&self, _store: &str) -> Option<&dyn Database> {
            Some(&self.store)
        }

        fn random(&self, _bytes: &mut [u8]) -> bool {
            false
        }

        fn monotonic_ms(&self) -> Option<u64> {
            self.log.clock.get()
        }
    }

    impl Recorded {
        /// Writes down what `ctx` left for the runner to deliver, as
        /// `deliver <event>` lines after the store's own: only a committed
        /// action leaves any (chunk 6.1a).
        fn deferred(&self, ctx: &mut Ctx<'_>) {
            for work in ctx.take_deferred() {
                let crate::runner::Deferred::Deliveries(deliveries) = work else {
                    continue;
                };
                for delivery in deliveries {
                    self.log
                        .lines
                        .borrow_mut()
                        .push(format!("deliver {}", delivery.event));
                }
            }
        }
    }

    /// A body that writes (or not), emits, then ends as `end` says, and
    /// runs `inner` as an action called inside it. Its plan says it loads a
    /// record unless `isolation` says otherwise.
    struct Write<'i> {
        writes: bool,
        end: fn() -> Outcome,
        inner: Option<&'i mut Write<'i>>,
        runs: u32,
        isolation: Isolation,
        /// The level of the transaction it found itself in.
        found: Option<Isolation>,
        /// Its caller handles its failure.
        caught: bool,
        /// What it does to the request's session, and whether it issues a
        /// token, before it ends.
        session: Option<crate::SessionEffect>,
        issues: bool,
        /// Who may call it, as its plan would say.
        gate: Option<Gate>,
    }

    impl<'i> Write<'i> {
        fn new(writes: bool, end: fn() -> Outcome) -> Write<'i> {
            Write {
                writes,
                end,
                inner: None,
                runs: 0,
                isolation: Isolation::RepeatableRead,
                found: None,
                caught: false,
                session: None,
                issues: false,
                gate: None,
            }
        }
    }

    impl<'p> ActionBody<'p> for Write<'_> {
        fn isolation(&self) -> Isolation {
            self.isolation
        }

        fn outbox(&self) -> Option<&str> {
            Some("main")
        }

        fn caught(&self) -> bool {
            self.caught
        }

        fn gate(&self) -> Option<&Gate> {
            self.gate.as_ref()
        }

        fn run<'c>(&'c mut self, ctx: &'c mut Ctx<'p>) -> LocalFuture<'c, Outcome> {
            Box::pin(async move {
                self.runs += 1;
                self.found = ctx.isolation();
                if self.writes && ctx.transaction("main").await.is_err() {
                    return Outcome::Value(Value::Unit);
                }
                let _ = ctx.emit(Event {
                    key: format!("type Ran{}", self.runs),
                    value: Value::Unit,
                    payload: "null".into(),
                    subscribers: vec!["subscriber s".into()],
                });
                if let Some(effect) = self.session.clone() {
                    ctx.session(effect);
                }
                if self.issues {
                    ctx.issued();
                }
                if let Some(inner) = self.inner.as_deref_mut() {
                    let caught = inner.caught;
                    let outcome = action(ctx, inner).await;
                    if !caught && !matches!(outcome, Outcome::Value(_)) {
                        return outcome;
                    }
                }
                (self.end)()
            })
        }
    }

    fn ok() -> Outcome {
        Outcome::Value(Value::Unit)
    }

    fn refused() -> Outcome {
        Outcome::Failed(Box::new(Failure::new("type Refused", "Refused", "refused")))
    }

    fn fault() -> Outcome {
        Outcome::Fault(Box::new(Fault {
            kind: FaultKind::IntOverflow,
            frames: Vec::new(),
        }))
    }

    fn run(host: &Recorded, body: &mut dyn for<'q> ActionBody<'q>) -> Outcome {
        let places = Places::new();
        let mut ctx = Ctx::new(&places, host, Env::default());
        let outcome = block_on(action(&mut ctx, body)).expect("nothing waits");
        host.deferred(&mut ctx);
        outcome
    }

    #[test]
    fn the_transaction_opens_at_the_first_store_operation_and_events_follow_the_commit() {
        let host = Recorded::new(0);
        let mut body = Write::new(true, ok);
        assert_eq!(run(&host, &mut body), ok());
        assert_eq!(host.lines(), ["begin", "commit", "deliver type Ran1"]);
        let host = Recorded::new(0);
        let mut reading_nothing = Write::new(false, ok);
        run(&host, &mut reading_nothing);
        assert_eq!(
            host.lines(),
            ["begin", "commit", "deliver type Ran1"],
            "no store of its own: its events begin one in its outbox's store"
        );
    }

    #[test]
    fn the_transaction_begins_at_the_level_the_body_names_and_a_called_action_joins_at_it() {
        let host = Recorded::new(0);
        let mut counter = Write::new(true, ok);
        counter.isolation = Isolation::ReadCommitted;
        assert_eq!(run(&host, &mut counter), ok());
        assert_eq!(counter.found, Some(Isolation::ReadCommitted));
        assert_eq!(
            host.lines(),
            ["begin read_committed", "commit", "deliver type Ran1"],
            "an action that loads no record"
        );
        // An action called inside another takes the caller's level, which
        // already counts what the callee does.
        let host = Recorded::new(0);
        let mut inner = Write::new(true, ok);
        inner.isolation = Isolation::ReadCommitted;
        let mut outer = Write::new(true, ok);
        outer.inner = Some(&mut inner);
        assert_eq!(run(&host, &mut outer), ok());
        assert_eq!(host.lines()[0], "begin", "at repeatable read");
        assert_eq!(outer.found, Some(Isolation::RepeatableRead));
    }

    #[test]
    fn a_body_that_fails_rolls_back_and_delivers_nothing() {
        let host = Recorded::new(0);
        let mut body = Write::new(true, fault);
        assert_eq!(run(&host, &mut body), fault());
        assert_eq!(host.lines(), ["begin", "rollback"]);
    }

    #[test]
    fn an_action_called_inside_another_joins_its_transaction() {
        let host = Recorded::new(0);
        let mut inner = Write::new(true, ok);
        let mut outer = Write::new(true, ok);
        outer.inner = Some(&mut inner);
        assert_eq!(run(&host, &mut outer), ok());
        assert_eq!(
            host.lines(),
            ["begin", "commit", "deliver type Ran1", "deliver type Ran1"],
            "one transaction, both actions' events after it commits"
        );
    }

    #[test]
    fn a_caught_failure_forgets_what_it_did_to_the_session() {
        let held = |inner_end: fn() -> Outcome| {
            let host = Recorded::new(0);
            let mut inner = Write::new(true, inner_end);
            inner.caught = true;
            inner.session = Some(crate::SessionEffect::Start {
                token: "t".into(),
                csrf: "c".into(),
            });
            inner.issues = true;
            let mut outer = Write::new(true, ok);
            outer.inner = Some(&mut inner);
            let places = Places::new();
            let mut ctx = Ctx::new(&places, &host, Env::default());
            ctx.hold();
            assert_eq!(
                block_on(action(&mut ctx, &mut outer)).expect("nothing waits"),
                ok()
            );
            let held = ctx.take_held().expect("held");
            (held.session.is_some(), held.issued)
        };
        assert_eq!(held(refused), (false, false), "undone with its writes");
        assert_eq!(held(ok), (true, true), "kept when it succeeds");
        // Ending the request's session, then failing, leaves it running.
        let host = Recorded::new(0);
        let mut inner = Write::new(true, refused);
        inner.caught = true;
        inner.session = Some(crate::SessionEffect::End);
        let mut outer = Write::new(true, ok);
        outer.inner = Some(&mut inner);
        let places = Places::new();
        let mut ctx = Ctx::new(&places, &host, Env::default());
        ctx.hold();
        block_on(action(&mut ctx, &mut outer)).expect("nothing waits");
        assert_eq!(ctx.take_held().expect("held").session, None);
    }

    #[test]
    fn the_boundary_checks_an_actions_gate_whichever_executor_supplies_it() {
        let refused = |gate: Gate, set: fn(&mut Ctx<'_>)| {
            let host = Recorded::new(0);
            let mut body = Write::new(true, ok);
            body.gate = Some(gate);
            let places = Places::new();
            let mut ctx = Ctx::new(&places, &host, Env::default());
            set(&mut ctx);
            let outcome = block_on(action(&mut ctx, &mut body)).expect("nothing waits");
            let code = match outcome {
                Outcome::Failed(failure) => Some(failure.code),
                _ => None,
            };
            (code, body.runs)
        };
        let nobody = |_: &mut Ctx<'_>| {};
        let signed_in = |ctx: &mut Ctx<'_>| {
            ctx.set_caller(Some(crate::Caller {
                value: Value::Unit,
                key: "user 1".into(),
                session: None,
                sign_in: None,
                multi_factor: false,
                scopes: None,
            }));
        };
        assert_eq!(
            refused(Gate::of(Callers::Signed), nobody),
            (Some("not_permitted".into()), 0),
            "no caller: the body never runs"
        );
        assert_eq!(refused(Gate::of(Callers::Signed), signed_in), (None, 1));
        assert_eq!(
            refused(Gate::of(Callers::Nobody), signed_in),
            (Some("not_permitted".into()), 0)
        );
        assert_eq!(
            refused(Gate::of(Callers::Nobody), |ctx| ctx.set_unpoliced()),
            (None, 1),
            "a test's call without a caller isn't checked"
        );
        // Called inside another action, and caught, it is checked too.
        let host = Recorded::new(0);
        let mut inner = Write::new(true, ok);
        inner.gate = Some(Gate::of(Callers::Nobody));
        inner.caught = true;
        let mut outer = Write::new(true, ok);
        outer.inner = Some(&mut inner);
        let places = Places::new();
        let mut ctx = Ctx::new(&places, &host, Env::default());
        assert_eq!(
            block_on(action(&mut ctx, &mut outer)).expect("nothing waits"),
            ok()
        );
        host.deferred(&mut ctx);
        assert_eq!(
            host.lines(),
            ["begin", "commit", "deliver type Ran1"],
            "only the caller's event: the refused action never ran"
        );
    }

    #[test]
    fn a_narrowed_token_passes_a_gate_only_with_a_scope_it_asks_for() {
        let ran = |gate: Gate, scopes: Option<Vec<String>>| {
            let host = Recorded::new(0);
            let mut body = Write::new(true, ok);
            body.gate = Some(gate);
            let places = Places::new();
            let mut ctx = Ctx::new(&places, &host, Env::default());
            ctx.set_caller(Some(crate::Caller {
                value: Value::Unit,
                key: "user 1".into(),
                session: None,
                sign_in: None,
                multi_factor: false,
                scopes,
            }));
            let outcome = block_on(action(&mut ctx, &mut body)).expect("nothing waits");
            let code = match outcome {
                Outcome::Failed(failure) => Some(failure.code),
                _ => None,
            };
            (code, body.runs)
        };
        let gate = |callers: Callers, scopes: Option<Vec<&str>>| Gate {
            callers,
            system: false,
            scopes: scopes.map(|scopes| scopes.into_iter().map(str::to_string).collect()),
        };
        let carrying = |scopes: &[&str]| Some(scopes.iter().map(|s| s.to_string()).collect());
        let refused = (Some("not_permitted".to_string()), 0);
        // A listed action, which no scope names, refuses every narrowed
        // token, even one anyone at all may call, and lets in the rest.
        for callers in [Callers::Anyone, Callers::Signed] {
            assert_eq!(
                ran(
                    gate(callers.clone(), Some(Vec::new())),
                    carrying(&["notes:read"])
                ),
                refused
            );
            assert_eq!(
                ran(gate(callers.clone(), Some(Vec::new())), None),
                (None, 1)
            );
        }
        // An upload slot's: one of the scopes it asks for, compared whole.
        let slot = || gate(Callers::Signed, Some(vec!["notes:write", "notes:create"]));
        assert_eq!(ran(slot(), carrying(&["notes:create"])), (None, 1));
        assert_eq!(ran(slot(), carrying(&["notes:read", "notes"])), refused);
        assert_eq!(ran(slot(), carrying(&[])), refused);
        assert_eq!(ran(slot(), None), (None, 1));
        // The scope never stands in for the callers the gate names.
        assert_eq!(
            ran(
                gate(Callers::Nobody, Some(vec!["notes:read"])),
                carrying(&["notes:read"])
            ),
            refused
        );
        // A listed query's: its statements ask for the scope themselves.
        assert_eq!(ran(gate(Callers::Signed, None), carrying(&[])), (None, 1));
    }

    #[test]
    fn the_system_passes_a_gate_only_when_its_line_names_access_system() {
        let ran = |gate: Gate, set: fn(&mut Ctx<'_>)| {
            let host = Recorded::new(0);
            let mut body = Write::new(true, ok);
            body.gate = Some(gate);
            let places = Places::new();
            let mut ctx = Ctx::new(&places, &host, Env::default());
            set(&mut ctx);
            let outcome = block_on(action(&mut ctx, &mut body)).expect("nothing waits");
            match outcome {
                Outcome::Failed(failure) => Some(failure.code),
                _ => None,
            }
        };
        let system = |ctx: &mut Ctx<'_>| ctx.become_system(crate::System::default());
        let signed_in = |ctx: &mut Ctx<'_>| {
            ctx.set_caller(Some(crate::Caller {
                value: Value::Unit,
                key: "user 1".into(),
                session: None,
                sign_in: None,
                multi_factor: false,
                scopes: None,
            }));
        };
        let only_system = Gate {
            callers: Callers::Nobody,
            system: true,
            scopes: None,
        };
        assert_eq!(ran(only_system.clone(), system), None);
        assert_eq!(
            ran(only_system, signed_in),
            Some("not_permitted".into()),
            "a line naming only Access.system lets in no request's caller"
        );
        assert_eq!(
            ran(Gate::of(Callers::Signed), system),
            Some("not_permitted".into()),
            "the system is nobody signed in"
        );
        let either = Gate {
            callers: Callers::Signed,
            system: true,
            scopes: None,
        };
        assert_eq!(ran(either.clone(), system), None);
        assert_eq!(ran(either, signed_in), None);
    }

    /// A body that reads a row, makes an outside call as the seam does
    /// (closing what it has only read), then writes the row it loaded:
    /// the first time, another request changes the row while the call is
    /// out.
    struct Called {
        runs: u32,
        changed_during_call: bool,
        /// Whether a transaction was open while each call was out.
        open_during_call: Vec<bool>,
        /// The store's, whose row the other request changes.
        log: Rc<Log>,
    }

    impl<'p> ActionBody<'p> for Called {
        fn isolation(&self) -> Isolation {
            Isolation::RepeatableRead
        }

        fn run<'c>(&'c mut self, ctx: &'c mut Ctx<'p>) -> LocalFuture<'c, Outcome> {
            Box::pin(async move {
                self.runs += 1;
                if ctx.read_transaction("main").await.is_err() {
                    return refused();
                }
                ctx.loaded("main", &versions(), vec![SqlValue::Uuid(ROW)]);
                if ctx.close_snapshot().await.is_err() {
                    return refused();
                }
                self.open_during_call.push(ctx.transaction_open());
                if self.runs == 1 && self.changed_during_call {
                    *self.log.version.borrow_mut() = "2".into();
                }
                match ctx.check_row("main", &check(), SqlValue::Uuid(ROW)).await {
                    Ok(()) => {}
                    Err(StoreError::ConcurrentChange) => {
                        ctx.concurrent_change();
                        return fault();
                    }
                    Err(_) => return refused(),
                }
                if ctx.transaction("main").await.is_err() {
                    return refused();
                }
                ok()
            })
        }
    }

    /// No transaction is open while an outside call is out (area 6,
    /// "Outside calls hold no transaction"; chunk 7.4): what the action
    /// read is a snapshot, which reads its rows' versions and closes
    /// before the call; the transaction after the call checks the row it
    /// writes against the version loaded; and a change made while the call
    /// was out runs the whole action again.
    #[test]
    fn reads_before_a_call_close_and_a_change_meanwhile_reruns_the_action() {
        let host = Recorded::new(0);
        *host.log.version.borrow_mut() = "1".into();
        let mut body = Called {
            runs: 0,
            changed_during_call: false,
            open_during_call: Vec::new(),
            log: Rc::clone(&host.log),
        };
        assert_eq!(run(&host, &mut body), ok());
        assert_eq!(body.open_during_call, [false]);
        assert_eq!(
            host.lines(),
            ["begin", "versions", "rollback", "begin", "check", "commit"],
            "a snapshot closed before the call, the write's transaction after it"
        );

        let host = Recorded::new(0);
        *host.log.version.borrow_mut() = "1".into();
        let mut body = Called {
            runs: 0,
            changed_during_call: true,
            open_during_call: Vec::new(),
            log: Rc::clone(&host.log),
        };
        assert_eq!(run(&host, &mut body), ok());
        assert_eq!(body.runs, 2, "the change while the call was out reran it");
        assert_eq!(body.open_during_call, [false, false]);
        assert_eq!(
            host.lines(),
            [
                "begin", "versions", "rollback", "begin", "check", "rollback", "begin", "versions",
                "rollback", "begin", "check", "commit"
            ]
        );
    }

    /// An action that reads, checks a password, then writes when `wrote`
    /// says it hadn't already.
    struct ChecksPassword {
        wrote: bool,
        open_after: bool,
    }

    impl<'p> ActionBody<'p> for ChecksPassword {
        fn isolation(&self) -> Isolation {
            Isolation::RepeatableRead
        }

        fn run<'c>(&'c mut self, ctx: &'c mut Ctx<'p>) -> LocalFuture<'c, Outcome> {
            Box::pin(async move {
                if ctx.read_transaction("main").await.is_err() {
                    return refused();
                }
                ctx.loaded("main", &versions(), vec![SqlValue::Uuid(ROW)]);
                if self.wrote && ctx.transaction("main").await.is_err() {
                    return refused();
                }
                let op = jadpo_std::Op::CryptoVerifyPassword;
                let values = [Value::text("a password"), Value::text("no hash")];
                if crate::effects::aside(ctx, op, &values, 0).await.is_err() {
                    return refused();
                }
                self.open_after = ctx.transaction_open();
                if ctx.transaction("main").await.is_err() {
                    return refused();
                }
                ok()
            })
        }
    }

    /// Checking a password closes what the action has only read, as an
    /// outside call does, and leaves a transaction that has written open,
    /// where a call would be refused (chunk 9.2b).
    #[test]
    fn a_password_closes_a_snapshot_and_keeps_a_transaction_that_wrote() {
        for (wrote, lines) in [
            (
                false,
                &["begin", "versions", "rollback", "begin", "commit"][..],
            ),
            (true, &["begin", "commit"][..]),
        ] {
            let host = Recorded::new(0);
            let mut body = ChecksPassword {
                wrote,
                open_after: !wrote,
            };
            assert_eq!(run(&host, &mut body), ok());
            assert_eq!(body.open_after, wrote);
            assert_eq!(host.lines(), lines);
        }
    }

    /// A caller that read handles the failure of an action it calls that
    /// made an outside call, then wrote and failed: the snapshot its
    /// savepoint was in closed with the call, so the callee's transaction
    /// is rolled back whole and the caller carries on.
    #[test]
    fn a_caught_call_that_closed_the_snapshot_rolls_its_own_transaction_back() {
        struct Callee;
        impl<'p> ActionBody<'p> for Callee {
            fn isolation(&self) -> Isolation {
                Isolation::RepeatableRead
            }
            fn caught(&self) -> bool {
                true
            }
            fn run<'c>(&'c mut self, ctx: &'c mut Ctx<'p>) -> LocalFuture<'c, Outcome> {
                Box::pin(async move {
                    let _ = ctx.close_snapshot().await;
                    let _ = ctx.transaction("main").await;
                    refused()
                })
            }
        }
        struct Caller;
        impl<'p> ActionBody<'p> for Caller {
            fn isolation(&self) -> Isolation {
                Isolation::RepeatableRead
            }
            fn run<'c>(&'c mut self, ctx: &'c mut Ctx<'p>) -> LocalFuture<'c, Outcome> {
                Box::pin(async move {
                    let _ = ctx.read_transaction("main").await;
                    let outcome = action(ctx, &mut Callee).await;
                    assert!(matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
                    let _ = ctx.transaction("main").await;
                    ok()
                })
            }
        }
        let host = Recorded::new(0);
        host.log.savepoints.set(true);
        let places = Places::new();
        let mut ctx = Ctx::new(&places, &host, Env::default());
        assert_eq!(
            block_on(action(&mut ctx, &mut Caller)).expect("nothing waits"),
            ok()
        );
        assert_eq!(
            host.lines(),
            [
                "begin",
                "savepoint",
                "rollback",
                "begin",
                "rollback",
                "begin",
                "commit"
            ],
            "the callee's transaction undone whole, never a savepoint it doesn't hold"
        );
    }

    #[test]
    fn a_failed_savepoint_restores_only_checks_whose_locks_survive() {
        let host = Recorded::new(0);
        let places = Places::new();
        let mut ctx = Ctx::new(&places, &host, Env::default());
        ctx.give_boundary(Some(Boundary::default()));
        block_on(async {
            ctx.transaction("main").await.unwrap();
            let before = ("todo".to_string(), SqlValue::Uuid([1; 16]));
            let inside = ("todo".to_string(), SqlValue::Uuid([2; 16]));
            ctx.boundary_mut().unwrap().checked.insert(before.clone());
            let undo = Undo::take(&mut ctx).await.unwrap();
            ctx.boundary_mut().unwrap().checked.insert(inside);
            let _ = undo.settle(&mut ctx, refused()).await;
            assert_eq!(ctx.boundary().unwrap().checked, BTreeSet::from([before]));
        })
        .unwrap();
    }

    #[test]
    fn a_caught_whole_transaction_rollback_requires_a_new_version_check() {
        for had_snapshot in [false, true] {
            let host = Recorded::new(0);
            let places = Places::new();
            let mut ctx = Ctx::new(&places, &host, Env::default());
            ctx.give_boundary(Some(Boundary::default()));
            block_on(async {
                let key = ("todo".to_string(), SqlValue::Uuid(ROW));
                ctx.boundary_mut()
                    .unwrap()
                    .versions
                    .insert(key.clone(), "first".into());
                if had_snapshot {
                    ctx.read_transaction("main").await.unwrap();
                }
                let undo = Undo::take(&mut ctx).await.unwrap();
                if had_snapshot {
                    ctx.close_snapshot().await.unwrap();
                }
                ctx.transaction("main").await.unwrap();
                ctx.boundary_mut().unwrap().checked.insert(key);
                let _ = undo.settle(&mut ctx, refused()).await;
                assert!(!ctx.transaction_open());
                ctx.transaction("main").await.unwrap();
                assert_eq!(
                    ctx.expected_row(&check(), &SqlValue::Uuid(ROW)),
                    Some("first".into())
                );
                assert!(ctx.boundary().unwrap().checked.is_empty());
            })
            .unwrap();
        }
    }

    #[test]
    fn a_concurrent_change_reruns_the_whole_body_within_the_budget() {
        let host = Recorded::new(1);
        let mut body = Write::new(true, ok);
        assert_eq!(run(&host, &mut body), ok());
        assert_eq!(body.runs, 2);
        assert_eq!(
            host.lines(),
            ["begin", "changed", "begin", "commit", "deliver type Ran2"],
            "the first attempt's events are thrown away with it"
        );
        let host = Recorded::new(RERUN_ATTEMPTS);
        let mut body = Write::new(true, ok);
        let Outcome::Failed(failure) = run(&host, &mut body) else {
            panic!("unavailable");
        };
        assert_eq!(body.runs, RERUN_ATTEMPTS);
        assert_eq!(
            (failure.code.as_str(), failure.status),
            ("unavailable", Some(503))
        );
    }

    #[test]
    fn reruns_stop_once_a_second_has_passed_since_the_first_attempt() {
        // Each attempt takes 600ms on the host's clock: the second begins
        // within the second, the third wouldn't, so the action fails
        // `unavailable` after two runs though the count allows three.
        let host = Recorded::new(RERUN_ATTEMPTS);
        host.log.clock.set(Some(5_000));
        host.log.tick.set(600);
        let mut body = Write::new(true, ok);
        let Outcome::Failed(failure) = run(&host, &mut body) else {
            panic!("unavailable");
        };
        assert_eq!(body.runs, 2);
        assert_eq!(failure.code.as_str(), "unavailable");
        // Quick attempts still have all three.
        let host = Recorded::new(2);
        host.log.clock.set(Some(5_000));
        host.log.tick.set(10);
        let mut body = Write::new(true, ok);
        assert_eq!(run(&host, &mut body), ok());
        assert_eq!(body.runs, 3);
    }

    // --- reads of another store (area 6, "One store per action"; chunk Q5)

    /// Two stores, `main` and `catalogue`, each writing down what happens
    /// to it, every line prefixed with its name, in one log.
    #[derive(Default)]
    struct Shared {
        lines: RefCell<Vec<String>>,
    }

    struct Named {
        name: &'static str,
        log: Rc<Shared>,
    }

    impl Named {
        fn line(&self, what: &str) {
            self.log
                .lines
                .borrow_mut()
                .push(format!("{} {what}", self.name));
        }
    }

    struct NamedTx(Named);

    impl Transaction for NamedTx {
        fn query<'a>(
            &'a mut self,
            sql: &'a str,
            _params: &'a [SqlValue],
        ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
            self.0.line(sql);
            Box::pin(async move {
                Ok(match sql {
                    "VERSIONS" => vec![vec![SqlValue::Uuid(ROW), SqlValue::Text("1".into())]],
                    _ => Vec::new(),
                })
            })
        }

        fn execute<'a>(
            &'a mut self,
            sql: &'a str,
            _params: &'a [SqlValue],
        ) -> LocalFuture<'a, Result<u64, StoreError>> {
            self.0.line(sql);
            Box::pin(async { Ok(1) })
        }

        fn batch<'a>(&'a mut self, _sql: &'a str) -> LocalFuture<'a, Result<(), StoreError>> {
            Box::pin(async { Ok(()) })
        }

        fn savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
            self.batch(crate::SAVEPOINT)
        }

        fn release_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
            self.batch(crate::RELEASE_SAVEPOINT)
        }

        fn rollback_to_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
            self.batch(crate::ROLLBACK_TO_SAVEPOINT)
        }

        fn commit(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
            self.0.line("commit");
            Box::pin(async { Ok(()) })
        }

        fn rollback(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
            self.0.line("rollback");
            Box::pin(async { Ok(()) })
        }
    }

    impl Database for Named {
        fn begin_at(
            &self,
            isolation: Isolation,
        ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
            self.line(&format!("begin {}", isolation.word()));
            let tx = NamedTx(Named {
                name: self.name,
                log: Rc::clone(&self.log),
            });
            Box::pin(async move { Ok(Box::new(tx) as Box<dyn Transaction>) })
        }

        fn begin_read_only(
            &self,
            isolation: Isolation,
        ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
            self.line(&format!("begin {} read only", isolation.word()));
            let tx = NamedTx(Named {
                name: self.name,
                log: Rc::clone(&self.log),
            });
            Box::pin(async move { Ok(Box::new(tx) as Box<dyn Transaction>) })
        }
    }

    struct TwoStores {
        main: Named,
        catalogue: Named,
        log: Rc<Shared>,
    }

    impl TwoStores {
        fn new() -> TwoStores {
            let log = Rc::new(Shared::default());
            TwoStores {
                main: Named {
                    name: "main",
                    log: Rc::clone(&log),
                },
                catalogue: Named {
                    name: "catalogue",
                    log: Rc::clone(&log),
                },
                log,
            }
        }

        fn lines(&self) -> Vec<String> {
            self.log.lines.borrow().clone()
        }
    }

    impl Host for TwoStores {
        fn database(&self, store: &str) -> Option<&dyn Database> {
            match store {
                "main" => Some(&self.main),
                "catalogue" => Some(&self.catalogue),
                _ => None,
            }
        }

        fn random(&self, _bytes: &mut [u8]) -> bool {
            false
        }
    }

    /// What a body does, step by step, against the two stores.
    #[derive(Clone, Copy, Debug)]
    enum Step {
        /// Reads `store`, loading a row of `table` there.
        Read(&'static str, &'static str),
        Write(&'static str),
        /// An outside call goes out: the snapshot closes.
        Call,
    }

    /// A body running `steps`, whose plan says its transaction is in
    /// `store`; a step the store refuses ends it with what it said.
    struct Steps {
        store: Option<&'static str>,
        steps: Vec<Step>,
        isolation: Isolation,
    }

    impl<'p> ActionBody<'p> for Steps {
        fn isolation(&self) -> Isolation {
            self.isolation
        }

        fn store(&self) -> Option<&str> {
            self.store
        }

        fn run<'c>(&'c mut self, ctx: &'c mut Ctx<'p>) -> LocalFuture<'c, Outcome> {
            Box::pin(async move {
                for step in self.steps.clone() {
                    let done = match step {
                        Step::Read(store, table) => {
                            let read = match ctx.read_transaction(store).await {
                                Ok(transaction) => transaction.query(table, &[]).await.map(|_| ()),
                                Err(error) => Err(error),
                            };
                            if read.is_ok() {
                                let versions = RowVersions {
                                    table: table.into(),
                                    id: 0,
                                    sql: "VERSIONS".into(),
                                };
                                ctx.loaded(store, &versions, vec![SqlValue::Uuid(ROW)]);
                            }
                            read
                        }
                        Step::Write(store) => match ctx.transaction(store).await {
                            Ok(transaction) => transaction.execute("WRITE", &[]).await.map(|_| ()),
                            Err(error) => Err(error),
                        },
                        Step::Call => ctx.close_snapshot().await,
                    };
                    if let Err(error) = done {
                        return Outcome::Value(Value::text(&format!("{error:?}")));
                    }
                }
                Outcome::Value(Value::Unit)
            })
        }
    }

    fn run_steps(host: &TwoStores, body: &mut Steps) -> Outcome {
        let places = Places::new();
        let mut ctx = Ctx::new(&places, host, Env::default());
        block_on(action(&mut ctx, body)).expect("nothing waits")
    }

    /// A body of one read, noting whether its boundary lets that read end
    /// the transaction.
    struct OneRead(Option<bool>);

    impl<'p> ActionBody<'p> for OneRead {
        fn isolation(&self) -> Isolation {
            Isolation::RepeatableRead
        }

        fn one_read(&self) -> bool {
            true
        }

        fn run<'c>(&'c mut self, ctx: &'c mut Ctx<'p>) -> LocalFuture<'c, Outcome> {
            self.0 = ctx.boundary().map(Boundary::one_read);
            Box::pin(async { ok() })
        }
    }

    /// A read ends its transaction only where nothing could follow it: not
    /// where the transaction may write, nor where another takes it open.
    #[test]
    fn one_read_ends_only_a_transaction_that_is_its_own_and_only_reads() {
        let host = TwoStores::new();
        let ends = |asked: fn(&mut Ctx<'_>)| {
            let places = Places::new();
            let mut ctx = Ctx::new(&places, &host, Env::default());
            asked(&mut ctx);
            let mut body = OneRead(None);
            block_on(action(&mut ctx, &mut body)).expect("nothing waits");
            body.0
        };
        assert_eq!(ends(|ctx| ctx.read_only()), Some(true));
        assert_eq!(ends(|_| ()), Some(false));
        assert_eq!(
            ends(|ctx| {
                ctx.read_only();
                ctx.hold();
            }),
            Some(false)
        );
    }

    /// A store with a single connection, so only one transaction can be
    /// open on it at a time.
    struct OneConnection {
        store: Named,
        open: Rc<Cell<bool>>,
        /// What a transaction that only reads fails to end with, and what
        /// keeping an event fails with.
        read_ends: Option<StoreError>,
        keeps: Option<StoreError>,
    }

    struct OneConnectionTx {
        tx: NamedTx,
        open: Rc<Cell<bool>>,
        ends: Option<StoreError>,
        keeps: Option<StoreError>,
    }

    impl Drop for OneConnectionTx {
        fn drop(&mut self) {
            self.open.set(false);
        }
    }

    impl Transaction for OneConnectionTx {
        fn query<'a>(
            &'a mut self,
            sql: &'a str,
            params: &'a [SqlValue],
        ) -> LocalFuture<'a, Result<Vec<Row>, StoreError>> {
            self.tx.query(sql, params)
        }

        fn execute<'a>(
            &'a mut self,
            sql: &'a str,
            _params: &'a [SqlValue],
        ) -> LocalFuture<'a, Result<u64, StoreError>> {
            let kept = sql == crate::outbox::INSERT_OUTBOX;
            self.tx.0.line(if kept { "event" } else { sql });
            let refused = self.keeps.clone().filter(|_| kept);
            Box::pin(async move { refused.map_or(Ok(1), Err) })
        }

        fn batch<'a>(&'a mut self, sql: &'a str) -> LocalFuture<'a, Result<(), StoreError>> {
            self.tx.batch(sql)
        }

        fn savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
            self.tx.savepoint()
        }

        fn release_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
            self.tx.release_savepoint()
        }

        fn rollback_to_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
            self.tx.rollback_to_savepoint()
        }

        fn commit(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
            self.tx.0.line("commit");
            let ended = self.ends.clone().map_or(Ok(()), Err);
            Box::pin(async { ended })
        }

        fn rollback(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
            self.tx.0.line("rollback");
            Box::pin(async { Ok(()) })
        }
    }

    impl OneConnection {
        fn new(read_ends: Option<StoreError>, keeps: Option<StoreError>) -> OneConnection {
            OneConnection {
                store: Named {
                    name: "main",
                    log: Rc::default(),
                },
                open: Rc::default(),
                read_ends,
                keeps,
            }
        }

        fn begin(
            &self,
            line: String,
            ends: Option<StoreError>,
        ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
            Box::pin(async move {
                std::future::poll_fn(|_| {
                    if self.open.replace(true) {
                        std::task::Poll::Pending
                    } else {
                        std::task::Poll::Ready(())
                    }
                })
                .await;
                self.store.line(&line);
                Ok(Box::new(OneConnectionTx {
                    tx: NamedTx(Named {
                        name: self.store.name,
                        log: Rc::clone(&self.store.log),
                    }),
                    open: Rc::clone(&self.open),
                    ends,
                    keeps: self.keeps.clone(),
                }) as Box<dyn Transaction>)
            })
        }
    }

    impl Database for OneConnection {
        fn begin_at(
            &self,
            isolation: Isolation,
        ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
            self.begin(format!("begin {}", isolation.word()), None)
        }

        fn begin_read_only(
            &self,
            isolation: Isolation,
        ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
            self.begin(
                format!("begin {} read only", isolation.word()),
                self.read_ends.clone(),
            )
        }
    }

    impl Host for OneConnection {
        fn database(&self, _store: &str) -> Option<&dyn Database> {
            Some(self)
        }

        fn random(&self, bytes: &mut [u8]) -> bool {
            bytes.fill(7);
            true
        }
    }

    /// A `GET`'s action that reads a row, then emits an event.
    struct Counted;

    impl<'p> ActionBody<'p> for Counted {
        fn isolation(&self) -> Isolation {
            Isolation::RepeatableRead
        }

        fn outbox(&self) -> Option<&str> {
            Some("main")
        }

        fn run<'c>(&'c mut self, ctx: &'c mut Ctx<'p>) -> LocalFuture<'c, Outcome> {
            Box::pin(async move {
                if let Ok(transaction) = ctx.read_transaction("main").await {
                    let _ = transaction.query("READ", &[]).await;
                }
                let _ = ctx.emit(Event {
                    key: "type Shown".into(),
                    value: Value::Unit,
                    payload: "null".into(),
                    subscribers: Vec::new(),
                });
                ok()
            })
        }
    }

    /// What a `GET` that emits comes to on `host`, or `None` when a second
    /// transaction cannot begin while the first is still open; and what the
    /// store saw.
    fn counted(host: &OneConnection) -> (Option<Outcome>, Vec<String>) {
        let places = Places::new();
        let mut ctx = Ctx::new(&places, host, Env::default());
        ctx.read_only();
        let outcome = block_on(action(&mut ctx, &mut Counted)).ok();
        (outcome, host.store.log.lines.borrow().clone())
    }

    const COUNTED: [&str; 6] = [
        "main begin repeatable_read read only",
        "main READ",
        "main commit",
        "main begin repeatable_read",
        "main event",
        "main commit",
    ];

    /// A `GET` keeps what it emits in a transaction of its own, begun once
    /// the one it read in has ended, so it uses a single database
    /// connection at a time.
    #[test]
    fn a_get_that_emits_ends_its_read_before_it_keeps_the_event() {
        let (outcome, lines) = counted(&OneConnection::new(None, None));
        assert_eq!(outcome, Some(ok()));
        assert_eq!(lines, COUNTED);
    }

    /// A read that couldn't end still has its event kept, and answers that
    /// the store is unavailable; an event that couldn't be kept answers so
    /// too.
    #[test]
    fn a_get_that_emits_is_unavailable_when_either_transaction_fails() {
        let lost = || Some(StoreError::Unavailable);
        let refused = |outcome: Option<Outcome>| matches!(outcome, Some(Outcome::Failed(failure)) if failure.code == unavailable().code);
        let (outcome, lines) = counted(&OneConnection::new(lost(), None));
        assert!(refused(outcome));
        assert_eq!(lines, COUNTED);
        let (outcome, lines) = counted(&OneConnection::new(None, lost()));
        assert!(refused(outcome));
        assert_eq!(lines.last().map(String::as_str), Some("main rollback"));
    }

    #[test]
    fn a_read_of_another_store_runs_in_a_read_only_snapshot_of_its_own() {
        let host = TwoStores::new();
        let mut body = Steps {
            store: Some("main"),
            steps: vec![
                Step::Read("catalogue", "product"),
                Step::Read("main", "shelf"),
                Step::Write("main"),
                Step::Read("catalogue", "product"),
            ],
            isolation: Isolation::ReadCommitted,
        };
        assert_eq!(run_steps(&host, &mut body), ok());
        assert_eq!(
            host.lines(),
            [
                // Its first read is of `catalogue`, which isn't its own
                // store: a snapshot of `catalogue`'s own, at repeatable
                // read, which every read of `catalogue` in the action
                // shares.
                "catalogue begin repeatable_read read only",
                "catalogue product",
                // Its own transaction, in the store it writes, at its level.
                "main begin read_committed",
                "main shelf",
                "main WRITE",
                "catalogue product",
                // Rolled back as the action ends, having written nothing.
                "catalogue rollback",
                "main commit",
            ]
        );
    }

    #[test]
    fn a_write_to_another_store_is_still_a_fault() {
        let host = TwoStores::new();
        let mut body = Steps {
            store: Some("main"),
            steps: vec![Step::Write("main"), Step::Write("catalogue")],
            isolation: Isolation::RepeatableRead,
        };
        let Outcome::Value(Value::Text(said)) = run_steps(&host, &mut body) else {
            panic!("refused");
        };
        assert!(said.contains("writes one store"), "{said}");
        // And from its first statement, a read of another store first.
        let host = TwoStores::new();
        let mut body = Steps {
            store: Some("main"),
            steps: vec![Step::Read("catalogue", "product"), Step::Write("catalogue")],
            isolation: Isolation::RepeatableRead,
        };
        let Outcome::Value(Value::Text(said)) = run_steps(&host, &mut body) else {
            panic!("refused");
        };
        assert!(said.contains("writes one store"), "{said}");
    }

    #[test]
    fn an_outside_call_closes_the_other_stores_snapshot_and_checks_only_its_own_rows() {
        let host = TwoStores::new();
        let mut body = Steps {
            store: Some("main"),
            steps: vec![
                Step::Read("main", "shelf"),
                Step::Read("catalogue", "product"),
                Step::Call,
                Step::Read("catalogue", "product"),
                Step::Write("main"),
            ],
            isolation: Isolation::RepeatableRead,
        };
        assert_eq!(run_steps(&host, &mut body), ok());
        assert_eq!(
            host.lines(),
            [
                "main begin repeatable_read",
                "main shelf",
                "catalogue begin repeatable_read read only",
                "catalogue product",
                // Only the rows loaded in its own store are held to their
                // versions; nothing in `catalogue` is.
                "main VERSIONS",
                "main rollback",
                "catalogue rollback",
                "catalogue begin repeatable_read read only",
                "catalogue product",
                "main begin repeatable_read",
                "main WRITE",
                "catalogue rollback",
                "main commit",
            ]
        );
    }

    /// What a password does after a write: the action's transaction stays
    /// open, and so does the other store's snapshot it read before, which a
    /// later read there sees again (area 6, "Passwords hold no snapshot").
    #[test]
    fn closing_what_was_read_after_a_write_keeps_the_other_stores_snapshot() {
        let host = TwoStores::new();
        let mut body = Steps {
            store: Some("main"),
            steps: vec![
                Step::Read("catalogue", "product"),
                Step::Write("main"),
                Step::Call,
                Step::Read("catalogue", "product"),
            ],
            isolation: Isolation::RepeatableRead,
        };
        assert_eq!(run_steps(&host, &mut body), ok());
        assert_eq!(
            host.lines(),
            [
                "catalogue begin repeatable_read read only",
                "catalogue product",
                "main begin repeatable_read",
                "main WRITE",
                "catalogue product",
                "catalogue rollback",
                "main commit",
            ]
        );
    }

    #[test]
    fn with_no_store_of_its_own_the_first_store_it_uses_holds_its_transaction() {
        let host = TwoStores::new();
        let mut body = Steps {
            store: None,
            steps: vec![
                Step::Read("catalogue", "product"),
                Step::Read("main", "shelf"),
                Step::Read("catalogue", "product"),
            ],
            isolation: Isolation::RepeatableRead,
        };
        assert_eq!(run_steps(&host, &mut body), ok());
        assert_eq!(
            host.lines(),
            [
                "catalogue begin repeatable_read",
                "catalogue product",
                "main begin repeatable_read read only",
                "main shelf",
                "catalogue product",
                "main rollback",
                "catalogue commit",
            ]
        );
    }
}
