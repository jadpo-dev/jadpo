//! The test database (area 13, "The test database"; docs/compiler-runtime.md
//! §2.7): each test that can touch data gets its own database at the
//! latest migration, empty except for what its fixtures create.
//!
//! The server is the one `JADPO_TEST_DATABASE_URL` names or a disposable
//! one ([`crate::postgres`]), started the first time a test needs a
//! database and kept for the rest of the process. Each store's migrations
//! build one template database, named after their digest, so a server that
//! already has it (one `JADPO_TEST_DATABASE_URL` names, across runs) builds
//! it once. Each test gets a copy (`CREATE DATABASE … TEMPLATE`), and
//! copies are prepared in the background by a few workers, a few ahead of
//! the tests that will take them, so a test seldom waits for one. A test's
//! copy is emptied when it ends (its tables truncated and its sequences
//! started again) and used for a later test, also in the background, unless
//! it failed and the run keeps failed tests' databases. A template whose
//! migrations left rows or moved a sequence can't be put back that way, so
//! its copies are dropped instead. Every name a process creates carries a
//! tag of its own ([`crate::postgres::process_tag`]), so processes sharing
//! one server never collide. A copy never given back is left like the rest
//! when the run ends, and what runs leave on a server that outlives them is
//! dropped once nothing has used it for a while ([`crate::leftovers`]).

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use jadpo_runtime::{MigrateError, Migration};

use jadpo_diag::{Diagnostic, rule};

use crate::leftovers;
use crate::postgres::{DATABASE_URL_VARIABLE, Server, ServerError};

/// How many copies are kept ready beyond the ones tests hold.
const AHEAD: usize = 4;

/// How many databases wait to be dropped before they are: drops that run at
/// once share the checkpoint each waits for.
const DROP_BATCH: usize = 16;

/// How many threads make, empty and drop copies at once: PostgreSQL makes
/// a copy in tens of milliseconds, a few at a time.
const WORKERS: usize = 4;

/// The server tests in this process use, started the first time one is
/// needed and kept until the process ends.
pub fn server() -> Result<Arc<Server>, ServerError> {
    static SERVER: OnceLock<Result<Arc<Server>, ServerError>> = OnceLock::new();
    SERVER.get_or_init(|| Server::start().map(Arc::new)).clone()
}

/// [`server`], or for a run whose migrations create TimescaleDB (area 5,
/// "Time-series entities on TimescaleDB"; chunk TS1) a disposable server
/// of its own loading it as it starts, when the machine has it: kept
/// apart so the rest of the process's tests keep the server they had.
pub fn server_for(timescaledb: bool) -> Result<Arc<Server>, ServerError> {
    if !timescaledb {
        return server();
    }
    static SERIES: OnceLock<Result<Arc<Server>, ServerError>> = OnceLock::new();
    SERIES
        .get_or_init(|| Server::start_preloading(true).map(Arc::new))
        .clone()
}

/// Whether `steps` create TimescaleDB, which their server must preload.
pub fn needs_timescaledb<'s>(steps: impl IntoIterator<Item = &'s Migration>) -> bool {
    steps
        .into_iter()
        .any(|step| step.extensions().iter().any(|e| e == "timescaledb"))
}

/// The digest naming a store's template: its migrations' names and
/// digests, in order.
pub fn template_digest(steps: &[Migration]) -> String {
    let mut hasher = blake3::Hasher::new();
    for step in steps {
        hasher.update(step.name.as_bytes());
        hasher.update(b"\0");
        hasher.update(step.digest.as_bytes());
        hasher.update(b"\0");
    }
    hasher.finalize().to_hex()[..16].to_string()
}

/// Why a store's template couldn't be built.
#[derive(Clone, Debug)]
enum Unmade {
    /// Its migrations were refused: an extension the server lacks, say.
    Refused(MigrateError),
    /// Anything else: the server can't be used, which stops the run
    /// ([`TestDatabases::unavailable`]).
    Failed(ServerError),
}

impl From<String> for Unmade {
    fn from(error: String) -> Unmade {
        Unmade::Failed(ServerError::Failed {
            step: "making the test database".to_string(),
            detail: error,
        })
    }
}

impl From<ServerError> for Unmade {
    fn from(error: ServerError) -> Unmade {
        Unmade::Failed(error)
    }
}

impl std::fmt::Display for Unmade {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unmade::Refused(error) => write!(f, "applying the migrations failed: {error:?}"),
            Unmade::Failed(error) => write!(f, "{error}"),
        }
    }
}

/// The templates built so far, by their server and name.
type Built = BTreeMap<(String, String), (Instant, Result<String, Unmade>)>;

/// The template of one store: built once per process, server and digest,
/// and looked for again by a process that has run for an hour, such as
/// `jadpo test --watch`, since a later run may have dropped it.
fn template(server: &Server, store: &str, steps: &[Migration]) -> Result<String, Unmade> {
    static BUILT: OnceLock<Mutex<Built>> = OnceLock::new();
    let name = format!("jadpo_tpl_{}_{}", short(store), template_digest(steps));
    // A process may make copies on more than one server (chunk 8.2e).
    let key = (server.url(crate::postgres::ADMIN_DATABASE), name.clone());
    let built = BUILT.get_or_init(|| Mutex::new(BTreeMap::new()));
    let mut built = built
        .lock()
        .map_err(|_| Unmade::from("the template lock was poisoned".to_string()))?;
    if let Some((at, done)) = built.get(&key)
        && at.elapsed() < Duration::from_secs(leftovers::STAMPED_FOR)
    {
        return done.clone();
    }
    let done = build_template(server, &name, steps);
    if done.is_ok() {
        leftovers::stamp(server, &name);
    }
    built.insert(key, (Instant::now(), done.clone()));
    done
}

/// A store's name as part of a database's name.
fn short(store: &str) -> String {
    store
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .take(20)
        .collect()
}

fn build_template(server: &Server, name: &str, steps: &[Migration]) -> Result<String, Unmade> {
    if exists(server, name)? {
        return Ok(name.to_string());
    }
    // Built under a name of its own, then renamed: a server shared across
    // runs never holds half a template under the real name.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let building = format!(
        "jadpo_build_{}_{}",
        crate::postgres::process_tag(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    server.admin(&format!("CREATE DATABASE \"{building}\""))?;
    let migrated = migrate(&server.url(&building), steps);
    if let Err(error) = migrated {
        let _ = drop_database(server, &building);
        return Err(error);
    }
    match rename(server, &building, name) {
        Ok(()) => Ok(name.to_string()),
        Err(error) => {
            let _ = drop_database(server, &building);
            // Another run built it meanwhile.
            if exists(server, name).unwrap_or(false) {
                Ok(name.to_string())
            } else {
                Err(error.into())
            }
        }
    }
}

/// Applies `steps` to the database at `url`, on a runtime of its own that
/// is gone, with its connections, when this returns.
fn migrate(url: &str, steps: &[Migration]) -> Result<(), Unmade> {
    let url = url.to_string();
    let migrations = steps.to_vec();
    std::thread::spawn(move || -> Result<(), Unmade> {
        let runtime = jadpo_host_native::Runtime::new().map_err(|e| Unmade::from(e.to_string()))?;
        let store =
            jadpo_host_native::postgres(&url).map_err(|e| Unmade::from(format!("{e:?}")))?;
        runtime
            .block_on(jadpo_runtime::migrate(&store, &migrations))
            .map(|_| ())
            .map_err(Unmade::Refused)
    })
    .join()
    .map_err(|_| Unmade::from("the migrating thread panicked".to_string()))?
}

/// Whether the server has a database called `name`.
fn exists(server: &Server, name: &str) -> Result<bool, String> {
    let url = server.url(crate::postgres::ADMIN_DATABASE);
    let name = name.to_string();
    std::thread::spawn(move || -> Result<bool, String> {
        let runtime = jadpo_host_native::Runtime::new().map_err(|e| e.to_string())?;
        let store = jadpo_host_native::postgres(&url).map_err(|e| format!("{e:?}"))?;
        runtime.block_on(async {
            use jadpo_runtime::{Database, SqlValue};
            let mut transaction = store.begin().await.map_err(|e| format!("{e:?}"))?;
            let rows = transaction
                .query(
                    "SELECT count(*)::int4 FROM pg_database WHERE datname = $1",
                    &[SqlValue::Text(name)],
                )
                .await
                .map_err(|e| format!("{e:?}"))?;
            let _ = transaction.rollback().await;
            Ok(matches!(rows.first().and_then(|r| r.first()), Some(SqlValue::Int4(n)) if *n > 0))
        })
    })
    .join()
    .map_err(|_| "a server query's thread panicked".to_string())?
}

/// The names of the server's databases that start with `prefix`.
fn databases_starting(server: &Server, prefix: &str) -> Result<Vec<String>, String> {
    let url = server.url(crate::postgres::ADMIN_DATABASE);
    let prefix = prefix.to_string();
    std::thread::spawn(move || -> Result<Vec<String>, String> {
        let runtime = jadpo_host_native::Runtime::new().map_err(|e| e.to_string())?;
        let store = jadpo_host_native::postgres(&url).map_err(|e| format!("{e:?}"))?;
        runtime.block_on(async {
            use jadpo_runtime::{Database, SqlValue};
            let mut transaction = store.begin().await.map_err(|e| format!("{e:?}"))?;
            let rows = transaction
                .query(
                    "SELECT datname::text FROM pg_database WHERE starts_with(datname, $1) ORDER BY 1",
                    &[SqlValue::Text(prefix)],
                )
                .await
                .map_err(|e| format!("{e:?}"))?;
            let _ = transaction.rollback().await;
            Ok(rows
                .into_iter()
                .filter_map(|row| match row.into_iter().next() {
                    Some(SqlValue::Text(name)) => Some(name),
                    _ => None,
                })
                .collect())
        })
    })
    .join()
    .map_err(|_| "a server query's thread panicked".to_string())?
}

/// Runs an admin statement, waiting out a template another session is
/// still leaving: PostgreSQL refuses to copy a database anyone is
/// connected to, and a connection just closed can take a moment to go.
fn admin_retrying(server: &Server, sql: &str) -> Result<(), String> {
    let mut wait = std::time::Duration::from_millis(10);
    for _ in 0..12 {
        match server.admin(sql) {
            Ok(()) => return Ok(()),
            Err(ServerError::Failed { detail, .. })
                if detail.contains("is being accessed by other users") =>
            {
                std::thread::sleep(wait);
                wait = (wait * 2).min(std::time::Duration::from_millis(500));
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    server.admin(sql).map_err(|e| e.to_string())
}

fn rename(server: &Server, from: &str, to: &str) -> Result<(), String> {
    admin_retrying(
        server,
        &format!("ALTER DATABASE \"{from}\" RENAME TO \"{to}\""),
    )
}

fn drop_database(server: &Server, name: &str) -> Result<(), String> {
    admin_retrying(
        server,
        &format!("DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)"),
    )
}

/// One test's databases: a copy of each store's template.
#[derive(Clone, Debug)]
pub struct Copy {
    /// Each store's database name and URL.
    pub stores: BTreeMap<String, (String, String)>,
}

impl Copy {
    fn names(self) -> impl Iterator<Item = String> {
        self.stores.into_values().map(|(name, _)| name)
    }

    /// Whether `other` is the same databases.
    fn is(&self, other: &Copy) -> bool {
        self.stores == other.stores
    }
}

/// The stores on D1 among `connections`, a plan's, with their tables
/// (chunk Q20).
pub fn d1_stores(
    connections: &[jadpo_std::connections::Connection],
) -> BTreeMap<String, jadpo_std::sqlite::Tables> {
    connections
        .iter()
        .filter_map(|connection| match &connection.driver {
            jadpo_std::connections::ConnectionDriver::D1 { tables } => {
                Some((connection.name.clone(), tables.clone()))
            }
            _ => None,
        })
        .collect()
}

/// The test databases of one run.
pub struct TestDatabases {
    shared: Arc<Shared>,
    worker: Mutex<Option<JoinHandle<()>>>,
    /// Its stores on D1 (chunk Q20), each test's a database of its own on
    /// workerd's local D1, migrated when the test takes it.
    sqlite: Option<Sqlite>,
}

/// A run's stores on D1: each store's tables and migrations, and the local
/// D1 every test's databases are on, started the first time a test asks
/// and stopped with the run.
struct Sqlite {
    stores: BTreeMap<String, (jadpo_std::sqlite::Tables, Vec<Migration>)>,
    local: Mutex<Option<Result<Arc<crate::local_d1::LocalD1>, String>>>,
    made: AtomicU64,
}

impl Sqlite {
    /// A database of each store's, migrated, for one test: each store's
    /// database name and URL.
    fn databases(&self) -> Result<BTreeMap<String, (String, String)>, String> {
        let local = {
            let mut local = self.local.lock().map_err(|_| poisoned())?;
            local
                .get_or_insert_with(|| crate::local_d1::LocalD1::start(None).map(Arc::new))
                .clone()?
        };
        let mut out = BTreeMap::new();
        for (store, (tables, steps)) in &self.stores {
            let name = format!(
                "test-{}-{store}-{}",
                std::process::id(),
                self.made.fetch_add(1, Ordering::Relaxed)
            );
            let url = local.url(&name);
            // Migrated on a thread of its own, since a test asks from
            // inside its runtime.
            let migrated = std::thread::scope(|scope| {
                scope
                    .spawn(|| -> Result<(), String> {
                        let runtime =
                            jadpo_host_native::Runtime::new().map_err(|error| error.to_string())?;
                        let database = jadpo_drivers::d1::D1::new(
                            crate::local_d1::client(&url),
                            tables.clone(),
                        );
                        runtime
                            .block_on(jadpo_runtime::migrate(&database, steps))
                            .map(|_| ())
                            .map_err(|error| {
                                format!(
                                    "the test database for `{store}` wasn't migrated: {error:?}"
                                )
                            })
                    })
                    .join()
                    .map_err(|_| "migrating a test's D1 database panicked".to_string())?
            });
            migrated?;
            out.insert(store.clone(), (name, url));
        }
        Ok(out)
    }
}

impl std::fmt::Debug for TestDatabases {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestDatabases").finish_non_exhaustive()
    }
}

struct Shared {
    steps: BTreeMap<String, Vec<Migration>>,
    /// The server the copies are made on, when not the process's.
    server: Option<Arc<Server>>,
    keep_failed: bool,
    state: Mutex<State>,
    changed: Condvar,
}

/// One store's template, and how to empty a copy of it again, when one
/// can be: the statements that put it back as the template has it.
#[derive(Clone)]
struct Template {
    name: String,
    reset: Option<String>,
}

impl Template {
    /// The start of the names of the emptied copies of this template that
    /// runs leave on the server for later runs to take.
    fn free(&self) -> String {
        let hash = blake3::hash(self.name.as_bytes()).to_hex();
        format!("jadpo_free_{}_", &hash[..12])
    }
}

/// The server and each store's template, by store.
type Started = (Arc<Server>, BTreeMap<String, Template>);

#[derive(Default)]
struct State {
    /// The server and each store's template, once the first test asked.
    ready: Option<Result<Started, String>>,
    /// The store whose migrations the server refused, and why, when that
    /// is why `ready` failed.
    refused: Option<(String, MigrateError)>,
    /// Why the server can't be used, when that is why `ready` failed.
    unavailable: Option<ServerError>,
    /// Copies prepared and not yet taken.
    pool: VecDeque<Copy>,
    /// How many copies tests want ready.
    wanted: usize,
    /// How many copies workers are making or emptying for the pool.
    making: usize,
    /// Copies tests hold.
    held: Vec<Copy>,
    /// Copies tests gave back, to empty and use again.
    used: VecDeque<Copy>,
    /// Databases to drop.
    drop: Vec<String>,
    /// How many tests may still ask for a copy: no more are prepared.
    remaining: usize,
    /// How many copies this run has made or taken from earlier runs.
    copies: usize,
    /// Whether copies can be emptied and used again: every template's
    /// migrations left its tables empty.
    reusable: bool,
    /// The run is over: the workers leave what is left for later runs, or
    /// drop it, and stop.
    done: bool,
}

impl State {
    /// Whether the pool, with what is on its way, has fewer copies than
    /// the tests waiting and the few kept ahead of them.
    fn short(&self) -> bool {
        let target = (self.wanted + AHEAD).min(self.remaining).max(self.wanted);
        !self.done && self.pool.len() + self.making < target
    }
}

impl TestDatabases {
    /// The databases for a run whose stores have `steps`; nothing starts
    /// until a test asks for its database.
    pub fn new(steps: BTreeMap<String, Vec<Migration>>, keep_failed: bool) -> TestDatabases {
        TestDatabases::made(steps, keep_failed, None)
    }

    /// The databases for a run whose stores have `steps`, made on `server`
    /// rather than the process's: one a Worker reaches over TCP (chunk
    /// 8.2e).
    pub fn on(steps: BTreeMap<String, Vec<Migration>>, server: Arc<Server>) -> TestDatabases {
        TestDatabases::made(steps, false, Some(server))
    }

    fn made(
        steps: BTreeMap<String, Vec<Migration>>,
        keep_failed: bool,
        server: Option<Arc<Server>>,
    ) -> TestDatabases {
        TestDatabases {
            shared: Arc::new(Shared {
                steps,
                server,
                keep_failed,
                state: Mutex::new(State {
                    remaining: usize::MAX,
                    ..State::default()
                }),
                changed: Condvar::new(),
            }),
            worker: Mutex::new(None),
            sqlite: None,
        }
    }

    /// The same databases, the stores `d1` names on D1 with their tables
    /// (chunk Q20): those take a database of their own on workerd's local
    /// D1 for each test, and no PostgreSQL server starts for them.
    pub fn with_d1(mut self, d1: BTreeMap<String, jadpo_std::sqlite::Tables>) -> TestDatabases {
        let mut stores = BTreeMap::new();
        // Before any test takes one, nothing else holds the shared part.
        if let Some(shared) = Arc::get_mut(&mut self.shared) {
            for (store, tables) in d1 {
                if let Some(steps) = shared.steps.remove(&store) {
                    stores.insert(store, (tables, steps));
                }
            }
        }
        if !stores.is_empty() {
            self.sqlite = Some(Sqlite {
                stores,
                local: Mutex::new(None),
                made: AtomicU64::new(0),
            });
        }
        self
    }

    /// Whether `store` is on D1.
    pub fn is_d1(&self, store: &str) -> bool {
        self.sqlite
            .as_ref()
            .is_some_and(|sqlite| sqlite.stores.contains_key(store))
    }

    /// The tables of `store` on D1.
    fn d1_tables(&self, store: &str) -> Option<&jadpo_std::sqlite::Tables> {
        Some(&self.sqlite.as_ref()?.stores.get(store)?.0)
    }

    /// The databases for a run of `tests` tests that may use a store: no
    /// copies are prepared beyond what they can use.
    pub fn for_tests(self, tests: usize) -> TestDatabases {
        if let Ok(mut state) = self.shared.state.lock() {
            state.remaining = tests;
        }
        self
    }

    /// How many copies the run has made, or taken from earlier runs, so
    /// far.
    pub fn copies(&self) -> usize {
        self.shared.state.lock().map_or(0, |state| state.copies)
    }

    /// The stores the databases are for.
    pub fn stores(&self) -> Vec<String> {
        self.shared.steps.keys().cloned().collect()
    }

    /// A copy of each store's template for one test, prepared in the
    /// background where it can be. It waits, the first time, for the
    /// server and the templates.
    pub fn acquire(&self) -> Result<Copy, String> {
        let mut copy = if self.shared.steps.is_empty() {
            Copy {
                stores: BTreeMap::new(),
            }
        } else {
            self.acquire_postgres()?
        };
        if let Some(sqlite) = &self.sqlite {
            copy.stores.extend(sqlite.databases()?);
        }
        Ok(copy)
    }

    fn acquire_postgres(&self) -> Result<Copy, String> {
        self.start_workers();
        let shared = &self.shared;
        let mut state = shared.state.lock().map_err(|_| poisoned())?;
        state.wanted += 1;
        shared.changed.notify_all();
        loop {
            if let Some(Err(error)) = &state.ready {
                return Err(error.clone());
            }
            if let Some(copy) = state.pool.pop_front() {
                state.wanted = state.wanted.saturating_sub(1);
                state.remaining = state.remaining.saturating_sub(1);
                state.held.push(copy.clone());
                shared.changed.notify_all();
                return Ok(copy);
            }
            state = shared.changed.wait(state).map_err(|_| poisoned())?;
        }
    }

    /// Gives a test's copy back: emptied in the background and used again
    /// where its templates allow, otherwise dropped; unless the test
    /// failed and the run keeps failed tests' databases, when its names
    /// are given back to report.
    pub fn release(&self, mut copy: Copy, failed: bool) -> Vec<String> {
        let kept = (failed && self.shared.keep_failed).then(|| copy.clone());
        // A test's D1 databases go with the local D1, at the end of the
        // run.
        copy.stores.retain(|store, _| !self.is_d1(store));
        if let Ok(mut state) = self.shared.state.lock() {
            state.held.retain(|held| !held.is(&copy));
        }
        if let Some(kept) = kept {
            return kept.names().collect();
        }
        if copy.stores.is_empty() {
            return Vec::new();
        }
        if let Ok(mut state) = self.shared.state.lock() {
            if state.reusable {
                state.used.push_back(copy);
            } else {
                state.drop.extend(copy.names());
            }
            self.shared.changed.notify_all();
        }
        Vec::new()
    }

    /// Starts the server and builds each store's template, unless a test
    /// already has, and gives the store whose migrations the server
    /// refused, and why: `jadpo test` stops on that before any test runs,
    /// as `jadpo migrate apply` does (areas 20 and 21). A server that can't
    /// be used is [`TestDatabases::unavailable`]'s; any other trouble is
    /// left for the tests that need a database to report.
    pub fn refused(&self) -> Option<(String, MigrateError)> {
        if self.shared.steps.is_empty() {
            return None;
        }
        self.start_workers();
        let mut state = self.shared.state.lock().ok()?;
        while state.ready.is_none() {
            state = self.shared.changed.wait(state).ok()?;
        }
        state.refused.clone()
    }

    /// Starts the server and builds each store's template, as
    /// [`TestDatabases::refused`] does, and gives why the server can't be
    /// used, if it can't: `jadpo test` says so once, before any test runs,
    /// rather than every test faulting on it (chunk A13).
    pub fn unavailable(&self) -> Option<ServerError> {
        if self.shared.steps.is_empty() {
            return None;
        }
        self.start_workers();
        let mut state = self.shared.state.lock().ok()?;
        while state.ready.is_none() {
            state = self.shared.changed.wait(state).ok()?;
        }
        state.unavailable.clone()
    }

    fn start_workers(&self) {
        let Ok(mut worker) = self.worker.lock() else {
            return;
        };
        if worker.is_some() {
            return;
        }
        let shared = Arc::clone(&self.shared);
        *worker = std::thread::Builder::new()
            .name("jadpo-test-databases".into())
            .spawn(move || prepare(&shared))
            .ok();
    }
}

impl Drop for TestDatabases {
    fn drop(&mut self) {
        if let Ok(mut state) = self.shared.state.lock() {
            state.done = true;
            // A copy its test never gave back goes with the others.
            let held = std::mem::take(&mut state.held);
            if state.reusable {
                state.used.extend(held);
            } else {
                state.drop.extend(held.into_iter().flat_map(Copy::names));
            }
            self.shared.changed.notify_all();
        }
        if let Ok(mut worker) = self.worker.lock()
            && let Some(handle) = worker.take()
        {
            let _ = handle.join();
        }
    }
}

fn poisoned() -> String {
    "the test databases' lock was poisoned".to_string()
}

/// The first worker: starts the server and builds the templates, then
/// starts the other workers and works beside them until the run is over.
fn prepare(shared: &Arc<Shared>) {
    let ready = (|| -> Result<Started, (Option<String>, Unmade)> {
        let server = match &shared.server {
            Some(server) => Arc::clone(server),
            None => server_for(needs_timescaledb(shared.steps.values().flatten()))
                .map_err(|error| (None, Unmade::Failed(error)))?,
        };
        let mut templates = BTreeMap::new();
        for (store, steps) in &shared.steps {
            let name =
                template(&server, store, steps).map_err(|error| (Some(store.clone()), error))?;
            templates.insert(store.clone(), Template { name, reset: None });
        }
        Ok((server, templates))
    })();
    let (server, mut templates) = match ready {
        Ok(started) => started,
        Err((store, error)) => {
            if let Ok(mut state) = shared.state.lock() {
                match (store, &error) {
                    (Some(store), Unmade::Refused(refused)) => {
                        state.refused = Some((store, refused.clone()));
                    }
                    (_, Unmade::Failed(failed)) => state.unavailable = Some(failed.clone()),
                    (None, Unmade::Refused(_)) => {}
                }
                state.ready = Some(Err(error.to_string()));
                shared.changed.notify_all();
            }
            return;
        }
    };
    // The first copy tells how to empty one again: a copy is the template
    // as it was migrated (or one a run left emptied, as only copies of
    // templates that empty that way are left), so it is read before any
    // test writes to it.
    let first = make_copy(&server, &templates).and_then(|copy| {
        for (store, (_, url)) in &copy.stores {
            if let Some(template) = templates.get_mut(store) {
                template.reset = how_to_reset(url)?;
            }
        }
        Ok(copy)
    });
    let Ok(mut state) = shared.state.lock() else {
        return;
    };
    match first {
        Ok(copy) => {
            state.pool.push_back(copy);
            state.copies += 1;
            state.reusable = templates.values().all(|template| template.reset.is_some());
            state.ready = Some(Ok((Arc::clone(&server), templates.clone())));
        }
        Err(error) => {
            state.unavailable = Some(ServerError::Failed {
                step: "copying a template".to_string(),
                detail: error.clone(),
            });
            state.ready = Some(Err(format!("copying a template failed: {error}")));
            shared.changed.notify_all();
            return;
        }
    }
    shared.changed.notify_all();
    drop(state);
    leftovers::sweep_once(&server);
    let others: Vec<JoinHandle<()>> = (1..WORKERS)
        .filter_map(|_| {
            let shared = Arc::clone(shared);
            let server = Arc::clone(&server);
            let templates = templates.clone();
            std::thread::Builder::new()
                .name("jadpo-test-databases".into())
                .spawn(move || work(&shared, &server, &templates))
                .ok()
        })
        .collect();
    work(shared, &server, &templates);
    for other in others {
        let _ = other.join();
    }
}

/// What a worker does next.
enum Job {
    Drop(String),
    Make,
    Empty(Copy),
    /// Leaves a copy for later runs, emptying it first if a test used it.
    Leave(Copy, bool),
    Stop,
}

/// One worker: keeps copies ready, emptying the ones tests gave back
/// before making new ones, and drops what is no longer wanted; once the
/// run is over, leaves the copies left, emptied, for later runs (or drops
/// them, where they can't be emptied) and stops.
fn work(shared: &Shared, server: &Server, templates: &BTreeMap<String, Template>) {
    // Emptying a copy runs on this worker's own runtime.
    let runtime = jadpo_host_native::Runtime::new().ok();
    loop {
        let job = {
            let Ok(mut state) = shared.state.lock() else {
                return;
            };
            loop {
                // Every drop waits for a checkpoint of the whole server,
                // so drops wait until there are several, or the run is
                // over, and go together.
                if (state.done || state.drop.len() >= DROP_BATCH)
                    && let Some(name) = state.drop.pop()
                {
                    break Job::Drop(name);
                }
                if state.done {
                    if let Some(copy) = state.pool.pop_front() {
                        break Job::Leave(copy, false);
                    }
                    if let Some(copy) = state.used.pop_front() {
                        break Job::Leave(copy, true);
                    }
                    break Job::Stop;
                }
                if state.short() {
                    state.making += 1;
                    match state.used.pop_front() {
                        Some(copy) if runtime.is_some() => break Job::Empty(copy),
                        Some(copy) => {
                            state.drop.extend(copy.names());
                            break Job::Make;
                        }
                        None => break Job::Make,
                    }
                }
                state = match shared.changed.wait(state) {
                    Ok(state) => state,
                    Err(_) => return,
                };
            }
        };
        // The copy for the pool, and whether it is a new one.
        let (made, new) = match job {
            Job::Stop => return,
            Job::Drop(name) => {
                let _ = drop_database(server, &name);
                continue;
            }
            Job::Leave(copy, used) => {
                let clean = !used
                    || runtime
                        .as_ref()
                        .is_some_and(|runtime| empty(runtime, &copy, templates).is_ok());
                // A copy no test used is the template as it was migrated,
                // whatever its migrations did, so it can be left too.
                if clean && (!used || state_reusable(shared)) {
                    leave(server, copy, templates);
                } else {
                    for name in copy.names() {
                        let _ = drop_database(server, &name);
                    }
                }
                continue;
            }
            Job::Make => (
                make_copy(server, templates)
                    .map_err(|error| format!("copying a template failed: {error}")),
                true,
            ),
            Job::Empty(copy) => match runtime
                .as_ref()
                .map(|runtime| empty(runtime, &copy, templates))
            {
                Some(Ok(())) => (Ok(copy), false),
                // A copy that won't empty is dropped, and a new one made
                // in its place.
                _ => {
                    let made = make_copy(server, templates)
                        .map_err(|error| format!("copying a template failed: {error}"));
                    if let Ok(mut state) = shared.state.lock() {
                        state.drop.extend(copy.names());
                    }
                    (made, true)
                }
            },
        };
        let Ok(mut state) = shared.state.lock() else {
            return;
        };
        state.making = state.making.saturating_sub(1);
        match made {
            Ok(copy) => {
                state.copies += usize::from(new);
                state.pool.push_back(copy);
            }
            Err(error) => state.ready = Some(Err(error)),
        }
        shared.changed.notify_all();
    }
}

fn state_reusable(shared: &Shared) -> bool {
    shared.state.lock().is_ok_and(|state| state.reusable)
}

/// A name for a database this process creates or takes, which no other
/// process sharing the server uses.
fn own_name(stem: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "jadpo_{stem}_{}_{}",
        crate::postgres::process_tag(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// A statement ending every other session connected to `database` (an
/// SQL expression giving its name).
fn others_ended(database: &str) -> String {
    format!(
        "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
         WHERE datname = {database} AND pid <> pg_backend_pid()"
    )
}

/// Leaves an emptied copy on the server for a later run to take, renamed
/// as its template's free copies are; one that can't be renamed is
/// dropped. Renaming waits for every session on it to end, and the run is
/// over, so any still connected is ended.
fn leave(server: &Server, copy: Copy, templates: &BTreeMap<String, Template>) {
    for (store, (name, _)) in copy.stores {
        let left = templates.get(&store).is_some_and(|template| {
            let free = format!("{}{}", template.free(), own_name("left"));
            let _ = server.admin(&others_ended(&format!("'{name}'")));
            rename(server, &name, &free).is_ok()
        });
        if !left {
            let _ = drop_database(server, &name);
        }
    }
}

/// One of `template`'s free copies, taken under a name of this process's
/// own: renaming it succeeds for one process only.
fn take_free(server: &Server, template: &Template, name: &str) -> bool {
    let Ok(free) = databases_starting(server, &template.free()) else {
        return false;
    };
    free.iter().any(|left| {
        server
            .admin(&format!("ALTER DATABASE \"{left}\" RENAME TO \"{name}\""))
            .is_ok()
    })
}

/// A copy of each store's template, under names no other process sharing
/// the server uses: one an earlier run left emptied where there is one,
/// else a new one.
fn make_copy(server: &Server, templates: &BTreeMap<String, Template>) -> Result<Copy, String> {
    let mut stores: BTreeMap<String, (String, String)> = BTreeMap::new();
    for (store, template) in templates {
        let name = own_name("test");
        if take_free(server, template, &name) {
            stores.insert(store.clone(), (name.clone(), server.url(&name)));
            continue;
        }
        if let Err(error) = admin_retrying(
            server,
            &format!("CREATE DATABASE \"{name}\" TEMPLATE \"{}\"", template.name),
        ) {
            for (made, _) in stores.into_values() {
                let _ = drop_database(server, &made);
            }
            return Err(error);
        }
        stores.insert(store.clone(), (name.clone(), server.url(&name)));
    }
    Ok(Copy { stores })
}

/// Puts a used copy back as its templates have it.
fn empty(
    runtime: &jadpo_host_native::Runtime,
    copy: &Copy,
    templates: &BTreeMap<String, Template>,
) -> Result<(), String> {
    for (store, (_, url)) in &copy.stores {
        let Some(reset) = templates.get(store).and_then(|t| t.reset.as_ref()) else {
            return Err(format!("no way to reset `{store}`"));
        };
        // A connection the test left open (its runtime no longer drives
        // it, say) is ended first, so nothing holds a lock the reset needs;
        // a lock still held after a while gives the copy up.
        let sql = format!(
            "SET LOCAL lock_timeout = '10s';\n{};\n{reset}",
            others_ended("current_database()")
        );
        let database = jadpo_host_native::postgres(url).map_err(|e| format!("{e:?}"))?;
        runtime.block_on(async {
            use jadpo_runtime::Database;
            let mut transaction = database.begin().await.map_err(|e| format!("{e:?}"))?;
            transaction
                .batch(&sql)
                .await
                .map_err(|e| format!("{e:?}"))?;
            transaction.commit().await.map_err(|e| format!("{e:?}"))
        })?;
    }
    Ok(())
}

/// How to put a used copy back as the fresh copy at `url` is: empty its
/// tables (all but the migrations' record) and start its sequences again.
/// `None` when that wouldn't give the template back: a table the
/// migrations put rows in, a sequence they moved on, or a materialized
/// view; such copies are dropped after each test instead.
fn how_to_reset(url: &str) -> Result<Option<String>, String> {
    let url = url.to_string();
    std::thread::spawn(move || -> Result<Option<String>, String> {
        let runtime = jadpo_host_native::Runtime::new().map_err(|e| e.to_string())?;
        let store = jadpo_host_native::postgres(&url).map_err(|e| format!("{e:?}"))?;
        runtime.block_on(async {
            use jadpo_runtime::{Database, SqlValue};
            let mut transaction = store.begin().await.map_err(|e| format!("{e:?}"))?;
            let mut read = async |sql: &str| -> Result<Vec<Vec<SqlValue>>, String> {
                transaction
                    .query(sql, &[])
                    .await
                    .map_err(|e| format!("{e:?}"))
            };
            let user = "schemaname NOT IN ('pg_catalog', 'information_schema')";
            let tables = read(&format!(
                "SELECT format('%I.%I', schemaname, tablename) FROM pg_tables \
                 WHERE {user} AND tablename <> '{}' ORDER BY 1",
                jadpo_runtime::MIGRATIONS_TABLE
            ))
            .await?;
            let sequences = read(&format!(
                "SELECT format('%I.%I', schemaname, sequencename), last_value IS NULL \
                 FROM pg_sequences WHERE {user} ORDER BY 1"
            ))
            .await?;
            let views = read(&format!(
                "SELECT count(*)::int4 FROM pg_matviews WHERE {user}"
            ))
            .await?;
            let text = |row: &Vec<SqlValue>| match row.first() {
                Some(SqlValue::Text(name)) => Ok(name.clone()),
                other => Err(format!("a catalogue query gave {other:?}")),
            };
            let tables = tables
                .iter()
                .map(text)
                .collect::<Result<Vec<String>, String>>()?;
            if !matches!(
                views.first().and_then(|row| row.first()),
                Some(SqlValue::Int4(0))
            ) {
                return Ok(None);
            }
            for table in &tables {
                let rows = read(&format!("SELECT 1 FROM {table} LIMIT 1")).await?;
                if !rows.is_empty() {
                    return Ok(None);
                }
            }
            let mut reset = Vec::new();
            if !tables.is_empty() {
                reset.push(format!(
                    "TRUNCATE {} RESTART IDENTITY CASCADE",
                    tables.join(", ")
                ));
            }
            for row in &sequences {
                if !matches!(row.get(1), Some(SqlValue::Bool(true))) {
                    return Ok(None);
                }
                reset.push(format!("ALTER SEQUENCE {} RESTART", text(row)?));
            }
            drop(read);
            let _ = transaction.rollback().await;
            Ok(Some(reset.join(";\n")))
        })
    })
    .join()
    .map_err(|_| "a server query's thread panicked".to_string())?
}

/// The host an action test runs on when the project has tables: its own
/// copy of each store's template, taken from the run's [`TestDatabases`]
/// the first time the test uses a store, and given back when it ends.
#[allow(missing_debug_implementations)]
pub struct TestHost<'d> {
    databases: &'d TestDatabases,
    held: std::cell::OnceCell<Held>,
    /// The in-memory store every `files` connection is in a test, and
    /// every email a test sends, caught rather than sent
    /// ([`jadpo_runtime::test_run::Caught`]).
    caught: jadpo_runtime::test_run::Caught,
    /// The authenticators `test_passkeys.register` made, each holding one
    /// passkey, by number (area 8, "In development and tests").
    authenticators: jadpo_runtime::test_authenticator::SoftwareAuthenticators,
    /// The record its stores keep each statement in, when the run keeps
    /// one (chunk 8.1c).
    record: Option<std::rc::Rc<jadpo_runtime::record::Record>>,
    /// The local issuer in the configured external-token issuer's place
    /// (area 8, "External tokens in tests and `jadpo dev`"), its key made
    /// for the test the first time it is asked for.
    issuer: std::cell::OnceCell<Option<jadpo_runtime::http::local_issuer::LocalIssuer>>,
}

enum Held {
    Holding {
        copy: Copy,
        stores: BTreeMap<String, Store>,
    },
    /// No database could be had: every store says why.
    Failed(Unready),
}

/// One of a test's stores: its own copy, whose statements are kept in the
/// run's record when it keeps one (chunk 8.1c); or its own database on
/// the local D1 (chunk Q20).
enum Store {
    Plain(jadpo_host_native::Postgres),
    Recorded(jadpo_runtime::record::Recorded<jadpo_host_native::Postgres>),
    D1(jadpo_drivers::d1::D1),
    RecordedD1(jadpo_runtime::record::Recorded<jadpo_drivers::d1::D1>),
}

impl Store {
    fn database(&self) -> &dyn jadpo_runtime::Database {
        match self {
            Store::Plain(database) => database,
            Store::Recorded(recorded) => recorded,
            Store::D1(database) => database,
            Store::RecordedD1(recorded) => recorded,
        }
    }

    /// The copy itself, whose statements no record keeps.
    fn raw(&self) -> &dyn jadpo_runtime::Database {
        match self {
            Store::Plain(database) => database,
            Store::Recorded(recorded) => recorded.inner(),
            Store::D1(database) => database,
            Store::RecordedD1(recorded) => recorded.inner(),
        }
    }
}

/// A store that refuses with the reason the test's database couldn't be
/// had, so the test reports it as a fault at the place that used it.
struct Unready(String);

impl jadpo_runtime::Database for Unready {
    fn begin_at(
        &self,
        _isolation: jadpo_runtime::Isolation,
    ) -> jadpo_runtime::LocalFuture<
        '_,
        Result<Box<dyn jadpo_runtime::Transaction>, jadpo_runtime::StoreError>,
    > {
        let reason = self.0.clone();
        Box::pin(async move { Err(jadpo_runtime::StoreError::Fault(reason)) })
    }
}

impl<'d> TestHost<'d> {
    pub fn new(databases: &'d TestDatabases) -> TestHost<'d> {
        TestHost {
            databases,
            held: std::cell::OnceCell::new(),
            caught: jadpo_runtime::test_run::Caught::default(),
            authenticators: jadpo_runtime::test_authenticator::SoftwareAuthenticators::default(),
            record: None,
            issuer: std::cell::OnceCell::new(),
        }
    }

    /// Keeps each statement its stores run in `record` (chunk 8.1c).
    pub fn with_record(
        mut self,
        record: Option<std::rc::Rc<jadpo_runtime::record::Record>>,
    ) -> TestHost<'d> {
        self.record = record;
        self
    }

    /// The rows its stores hold now, each `<store>.<table> <row as
    /// JSON>`, tables in name order and each table's rows in order (chunk
    /// 8.1c); none when the test used no store. A store that can't be read
    /// says why in a row of its own.
    pub fn rows(&self, runtime: &jadpo_host_native::Runtime) -> Vec<String> {
        let Some(Held::Holding { stores, .. }) = self.held.get() else {
            return self.caught.files_kept();
        };
        let mut rows = runtime.block_on(jadpo_runtime::test_run::all_rows(
            stores
                .iter()
                .map(|(name, store)| (name.as_str(), store.raw())),
        ));
        // The bytes its stores of files keep, after the rows (chunk B3).
        rows.extend(self.caught.files_kept());
        rows
    }

    /// Gives it what a test's host gives besides its stores: its stores of
    /// files and the email connection's mail caught (chunks 7.1c and 7.3).
    pub fn with_caught(mut self, caught: jadpo_runtime::test_run::Caught) -> TestHost<'d> {
        self.caught = caught;
        self
    }

    fn held(&self) -> &Held {
        self.held.get_or_init(|| match self.databases.acquire() {
            Ok(copy) => {
                let mut stores = BTreeMap::new();
                for (store, (_, url)) in &copy.stores {
                    if let Some(tables) = self.databases.d1_tables(store) {
                        let database = jadpo_drivers::d1::D1::new(
                            crate::local_d1::client(url),
                            tables.clone(),
                        );
                        stores.insert(
                            store.clone(),
                            match &self.record {
                                Some(record) => {
                                    Store::RecordedD1(jadpo_runtime::record::Recorded::new(
                                        database,
                                        std::rc::Rc::clone(record),
                                    ))
                                }
                                None => Store::D1(database),
                            },
                        );
                        continue;
                    }
                    match jadpo_host_native::postgres(url) {
                        Ok(database) => {
                            let database = match &self.record {
                                Some(record) => {
                                    Store::Recorded(jadpo_runtime::record::Recorded::new(
                                        database,
                                        std::rc::Rc::clone(record),
                                    ))
                                }
                                None => Store::Plain(database),
                            };
                            stores.insert(store.clone(), database);
                        }
                        Err(error) => {
                            return Held::Failed(Unready(format!(
                                "the test database for `{store}` can't be used: {error:?}"
                            )));
                        }
                    }
                }
                Held::Holding { copy, stores }
            }
            Err(error) => Held::Failed(Unready(format!(
                "the test database couldn't be made: {error}"
            ))),
        })
    }

    /// Ends the test: its copy goes back, and the names of the databases
    /// kept for a failed test come back to report.
    pub fn finish(self, failed: bool) -> Vec<String> {
        match self.held.into_inner() {
            Some(Held::Holding { copy, stores }) => {
                drop(stores);
                self.databases.release(copy, failed)
            }
            _ => Vec::new(),
        }
    }
}

impl jadpo_runtime::Host for TestHost<'_> {
    /// The ceremonies a native host's requests run (area 8, "Passkeys").
    fn passkeys(&self) -> Option<&dyn jadpo_runtime::Passkeys> {
        Some(&jadpo_host_native::PASSKEYS)
    }

    /// The authenticators `test_passkeys` makes (chunk 5.5z2).
    fn test_authenticators(&self) -> Option<&dyn jadpo_runtime::TestAuthenticators> {
        Some(&self.authenticators)
    }

    /// The test's local issuer, its key from the machine's randomness: a
    /// token holds no seed's draw, and a record holds no token.
    fn local_issuer(&self) -> Option<&jadpo_runtime::http::local_issuer::LocalIssuer> {
        self.issuer
            .get_or_init(|| {
                jadpo_runtime::http::local_issuer::LocalIssuer::new(&|bytes: &mut [u8]| {
                    jadpo_host_native::NativeHost::new().random(bytes)
                })
            })
            .as_ref()
    }

    fn database(&self, store: &str) -> Option<&dyn jadpo_runtime::Database> {
        match self.held() {
            Held::Holding { stores, .. } => stores.get(store).map(Store::database),
            Held::Failed(unready) => Some(unready),
        }
    }

    /// None: a test runs under its seed, so it reproduces.
    fn random(&self, _bytes: &mut [u8]) -> bool {
        false
    }

    /// A store of files' connection in memory (chunk 6.4b), and only
    /// one (chunk 7.1c), and the email connection's mail caught (chunk
    /// 7.3): nothing in a test leaves the process, and a package's
    /// connection has no driver until provider calls are built (chunk
    /// 7.2c), where a test fakes it.
    fn capability(&self, connection: &str) -> Option<&dyn jadpo_runtime::capability::Capability> {
        self.caught.capability(connection)
    }

    /// Two items a batch, so every run a test starts resumes between
    /// batches (area 13, "Batches").
    fn rows_per_batch(&self) -> u32 {
        jadpo_runtime::test_run::ROWS_PER_BATCH
    }

    fn items_per_batch(&self) -> u32 {
        jadpo_runtime::test_run::ROWS_PER_BATCH
    }
}

/// The one diagnostic for a server that can't be used (chunk A13), for a
/// run where `waiting` of its tests need a database, and `others` don't.
/// Nothing in the project is wrong and no test ran, so it is a person's to
/// act on: a sandbox, say, which no command should step out of on its own.
/// PostgreSQL's words are cut to the line that says why, and `full` keeps
/// them all.
pub(crate) fn unavailable_diagnostic(
    error: &ServerError,
    waiting: usize,
    others: usize,
    full: bool,
) -> Diagnostic {
    let own_server = std::env::var(DATABASE_URL_VARIABLE).is_ok_and(|url| !url.trim().is_empty());
    let tests = if waiting == 1 {
        "1 test"
    } else {
        &format!("{waiting} tests")
    };
    let need = if waiting == 1 { "needs" } else { "need" };
    let not_run =
        format!("Nothing in the project is wrong; the {tests} that {need} a database didn't run.");
    let problem = match error {
        ServerError::NotFound => Diagnostic::new(
            &rule::TEST_DATABASE_UNAVAILABLE,
            "No PostgreSQL for the tests",
        )
        .reason(format!(
            "`jadpo test` starts a disposable server from PostgreSQL's own tools, and none is installed where it looks. {not_run}"
        ))
        .next(format!(
            "Install PostgreSQL, or set `{DATABASE_URL_VARIABLE}` to a server's admin URL"
        )),
        ServerError::Failed { step, detail } => {
            let step = match step.as_str() {
                "initdb" | "pg_ctl start" => format!("`{step}`"),
                step => step.to_string(),
            };
            let reason = if full {
                format!("{step} failed: {}\n{not_run}", detail.trim_end())
            } else {
                format!(
                    "{step} failed: {}. {not_run} `jadpo test --full` shows all it said.",
                    what_it_said(detail)
                )
            };
            let sandboxed =
                detail.contains("shared memory") || detail.contains("Operation not permitted");
            let next = if own_server {
                format!(
                    "Check that the server `{DATABASE_URL_VARIABLE}` names takes connections, then run `jadpo test` again"
                )
            } else if sandboxed {
                format!(
                    "Run `jadpo test` outside the sandbox, where PostgreSQL can start, or set `{DATABASE_URL_VARIABLE}` to a server's admin URL"
                )
            } else {
                format!(
                    "Check PostgreSQL on this machine, or set `{DATABASE_URL_VARIABLE}` to a server's admin URL, then run `jadpo test` again"
                )
            };
            Diagnostic::new(
                &rule::TEST_DATABASE_UNAVAILABLE,
                if own_server {
                    "The PostgreSQL server for the tests can't be used"
                } else {
                    "PostgreSQL for the tests couldn't start"
                },
            )
            .reason(reason)
            .next(next)
        }
    };
    if others == 0 {
        return problem;
    }
    problem.impact("`jadpo test --kind pure` runs the tests that need no database.")
}

/// The longest of PostgreSQL's lines a shortened report keeps.
const SAID_LENGTH: usize = 200;

/// The line that says why, of everything PostgreSQL printed: its `FATAL`,
/// else its `ERROR`, else its last line. Without the time and process that
/// start each of its log lines.
fn what_it_said(detail: &str) -> String {
    let lines = || {
        detail
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
    };
    let marked = |mark: &str| {
        lines().find_map(|line| {
            line.split_once(mark)
                .map(|(_, said)| said.trim().to_string())
        })
    };
    let said = marked("FATAL:")
        .or_else(|| marked("ERROR:"))
        .or_else(|| lines().next_back().map(str::to_string))
        .unwrap_or_else(|| "it gave no reason".to_string());
    let said = said.trim_end_matches('.');
    match said.char_indices().nth(SAID_LENGTH) {
        Some((end, _)) => format!("{}…", &said[..end]),
        None => said.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_postgresql_said_is_cut_to_the_line_that_says_why() {
        let initdb = "selecting default max_connections ... 20\nrunning bootstrap script ... 2026-11-01 21:54:11.133 GMT [20904] FATAL:  could not create shared memory segment: Operation not permitted\nDETAIL: more\n";
        assert_eq!(
            what_it_said(initdb),
            "could not create shared memory segment: Operation not permitted"
        );
        assert_eq!(what_it_said("first\nsecond.\n\n"), "second");
        assert_eq!(what_it_said(""), "it gave no reason");
        assert!(what_it_said(&"x".repeat(500)).ends_with('…'));
    }

    #[test]
    fn a_machine_with_no_postgresql_is_told_to_install_it() {
        let diagnostic = unavailable_diagnostic(&ServerError::NotFound, 2, 1, false);
        assert_eq!(diagnostic.rule.id, "test.database_unavailable");
        assert_eq!(
            diagnostic.next.as_ref().map(|next| next.decides),
            Some(jadpo_diag::Decider::Human)
        );
        assert!(
            diagnostic
                .reason
                .as_deref()
                .is_some_and(|reason| reason.contains("the 2 tests that need a database"))
        );
        assert!(diagnostic.impact.is_some());
    }
}
