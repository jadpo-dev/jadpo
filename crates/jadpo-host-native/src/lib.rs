//! The native host (docs/compiler-runtime.md §2.1 and §2.6): what runs a
//! Jadpo program, its tests and its tools on a machine rather than on
//! Workers.
//!
//! - [`Runtime`]: one current-thread tokio runtime with a `LocalSet`, so
//!   the runtime's futures, which are not `Send`, run on the thread that
//!   made them.
//! - [`NativeTransport`]: the drivers' [`Transport`] over tokio's TCP and
//!   Unix sockets, upgraded to TLS through rustls ([`tls`], chunk 8.1b).
//! - [`postgres`]: a PostgreSQL store over that transport.
//! - [`NativeHost`]: the runtime's `Host` for a deployable or `jadpo dev`:
//!   each connection's driver as the factory built it from the plan
//!   ([`supplies`], chunk 8.1d), the operating system's
//!   randomness, tokio's timer and the monotonic clock for deadlines
//!   (chunks 4.2 and 4.9), the system clock, rate limits counted in
//!   bounded memory (chunk 4.10), one table for all of a server's workers
//!   (chunk 8.1l), and the work a response leaves, run as a task on the
//!   worker's thread once the response is handed back (chunk 6.1a); it
//!   drains when the server stops, its background work giving back what
//!   it holds (chunk 6.7).
//! - [`http`]: the acceptor and its worker threads, each a current-thread
//!   runtime answering with its own handler (chunk 4.1), the acceptor
//!   handing them connections in turn (chunk 8.1l).
//! - [`files`]: the disk driver, which keeps a deployable's stores of files
//!   at their `path:` (chunk B2) and `jadpo dev`'s under `.jadpo/files/`
//!   (chunk 6.4b).
//! - [`fetch`]: HTTP out of the process (chunks 7.2c and 8.1m), the
//!   package driver's and the runtime's own: hyper's client on the
//!   worker's thread, its connections kept per host, HTTPS through rustls.
//! - [`tls`]: rustls with Mozilla's roots, the one TLS stack on the
//!   request path (chunk 8.1b); the SMTP driver's conversation runs over
//!   the transport's upgrade, in `jadpo-drivers`.
//! - [`dns`]: `TXT` lookups for `jadpo email check-domain` (chunk 7.3c2).
//! - [`spamassassin`]: SpamAssassin on this machine, its network tests
//!   off, for the dev inbox's health score (chunk 7.3c3).
//! - [`stop_signals`]: SIGTERM and ctrl-c, which stop a server so that it
//!   drains (chunk 6.7).
//! - [`name_instance`]: the process's name as an instance of the app,
//!   kept with each schedule lease it takes (area 12, "Watching
//!   schedules").
//! - [`deployable`]: a compiled deployable from its `main` to its last
//!   log line: its settings read, its databases' migrations checked, its
//!   workers serving and ticking until a stop drains them (chunk 8.1o).
//!
//! Built so far: the runtime and the transport the PostgreSQL driver needs
//! (chunk 3.1), serving HTTP (chunk 4.1), running a response's
//! follow-on work in the background (chunk 6.1a), the timer that ticks
//! the runtime's schedules and sweeps (chunk 6.2), and draining on a stop
//! (chunk 6.7), files on the local disk (chunk 6.4b), SMTP (chunk 7.3)
//! and TLS over the transport (chunk 8.1b).

// A panic aborts a Workers instance, so runtime code reports faults as
// values (docs/compiler-runtime.md §2.6); the native host holds itself to
// the same rule. Tests may still unwrap.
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

mod aside;
pub mod channels;
pub mod connections;
pub mod control;
pub mod deployable;
mod deployable_services;
pub mod dns;
pub mod fetch;
pub mod files;
pub mod http;
mod instance;
pub mod lines;
#[cfg(feature = "matter")]
pub mod matter;
/// What a deployable whose plan doesn't reach Matter has in the Matter
/// controller's place: nothing, and a start refused if the plan does.
#[cfg(not(feature = "matter"))]
#[path = "matter_absent.rs"]
pub mod matter;
#[cfg(all(unix, feature = "radio"))]
mod radio;
#[cfg(all(unix, feature = "radio"))]
#[doc(hidden)]
pub use radio::over as over_radio;
/// What a deployable whose Matter connection has no Thread radio of its
/// own has in the radio's place: nothing, and a start refused if the plan
/// names one.
#[cfg(all(feature = "matter", not(all(unix, feature = "radio"))))]
#[path = "radio_absent.rs"]
mod radio;
pub mod services;
mod signals;
mod socket;
pub mod spamassassin;
pub mod supervisor;
pub mod tls;
mod tracked;
pub mod unsent;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::future::Future;
use std::io;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use jadpo_drivers::{Endpoint, Stream, Transport, Trust};
use jadpo_runtime::ratelimit::{self, StoreHealth};
use jadpo_runtime::{Allowed, Database, Host, LocalFuture, RateLimits, StoreError};
use jadpo_std::http::RateLimit;
use tokio::task::LocalSet;

pub use instance::name_instance;
pub use signals::stop_signals;

pub use jadpo_drivers::factory::{Drivers, Supplies};
pub use jadpo_drivers::package::JsonHttp;
pub use jadpo_drivers::postgres::{Postgres, Security};

/// One current-thread tokio runtime and the `LocalSet` its tasks run in.
/// Everything a store connects is driven by [`Runtime::block_on`], so a
/// store is used inside it, on the thread that made it.
#[derive(Debug)]
pub struct Runtime {
    runtime: tokio::runtime::Runtime,
    local: LocalSet,
}

impl Runtime {
    /// A runtime with tokio's I/O driver and timer, on this thread.
    pub fn new() -> io::Result<Runtime> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()?;
        Ok(Runtime {
            runtime,
            local: LocalSet::new(),
        })
    }

    /// Runs `future` to its end on this thread, with every task the
    /// transport spawned running alongside it.
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        self.local.block_on(&self.runtime, future)
    }
}

/// The drivers' transport over tokio's sockets: TCP with Nagle's algorithm
/// off, and Unix sockets on Unix, upgraded to TLS through rustls against
/// Mozilla's roots ([`tls`]). A connection not open within
/// [`CONNECT_TIMEOUT`] is [`io::ErrorKind::TimedOut`], so a host that
/// drops what is sent to it never holds a driver for the operating
/// system's minutes (chunk 8.4d). It connects, spawns and sleeps only
/// inside [`Runtime::block_on`] (or another tokio `LocalSet`), where its
/// I/O driver, its timer and its tasks run.
#[derive(Clone, Copy, Debug, Default)]
pub struct NativeTransport;

/// The longest [`NativeTransport`] waits for a connection to open.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// `connecting`'s stream, or [`io::ErrorKind::TimedOut`] once `limit` has
/// passed.
async fn opened<T>(
    limit: Duration,
    connecting: impl Future<Output = io::Result<T>>,
) -> io::Result<T> {
    tokio::time::timeout(limit, connecting)
        .await
        .unwrap_or_else(|_| {
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the connection didn't open in time",
            ))
        })
}

impl Transport for NativeTransport {
    /// The operating system's generator.
    fn random(&self, bytes: &mut [u8]) -> bool {
        getrandom::fill(bytes).is_ok()
    }

    fn connect(&self, endpoint: &Endpoint) -> LocalFuture<'_, io::Result<Box<dyn Stream>>> {
        let endpoint = endpoint.clone();
        Box::pin(async move {
            match &endpoint {
                Endpoint::Tcp { host, port } => {
                    let stream = opened(
                        CONNECT_TIMEOUT,
                        tokio::net::TcpStream::connect((host.as_str(), *port)),
                    )
                    .await?;
                    stream.set_nodelay(true)?;
                    Ok(Box::new(stream) as Box<dyn Stream>)
                }
                Endpoint::Unix { .. } => opened(CONNECT_TIMEOUT, unix(&endpoint)).await,
            }
        })
    }

    fn upgrade<'a>(
        &'a self,
        stream: Box<dyn Stream>,
        name: &'a str,
        trust: Trust<'a>,
    ) -> LocalFuture<'a, io::Result<Box<dyn Stream>>> {
        Box::pin(async move {
            let config = match trust {
                Trust::Roots => tls::config()?,
                Trust::Authorities(authorities) => tls::trusting_all(authorities)?,
            };
            tls::upgrade(config, stream, name).await
        })
    }

    /// The system's resolver, within the time a connection has.
    fn resolve<'a>(
        &'a self,
        host: &'a str,
        port: u16,
    ) -> LocalFuture<'a, io::Result<Vec<std::net::IpAddr>>> {
        Box::pin(async move {
            let found = opened(CONNECT_TIMEOUT, tokio::net::lookup_host((host, port))).await?;
            Ok(found.map(|address| address.ip()).collect())
        })
    }

    fn spawn(&self, task: LocalFuture<'static, ()>) {
        tokio::task::spawn_local(task);
    }

    fn sleep(&self, millis: u64) -> LocalFuture<'_, ()> {
        Box::pin(tokio::time::sleep(Duration::from_millis(millis)))
    }

    fn now_ms(&self) -> Option<i64> {
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?;
        i64::try_from(since.as_millis()).ok()
    }

    fn local_address(&self, stream: &dyn Stream) -> Option<std::net::IpAddr> {
        let stream: &dyn std::any::Any = stream;
        let tcp = stream.downcast_ref::<tokio::net::TcpStream>()?;
        tcp.local_addr().ok().map(|address| address.ip())
    }
}

#[cfg(unix)]
async fn unix(endpoint: &Endpoint) -> io::Result<Box<dyn Stream>> {
    let path = endpoint.socket_path().unwrap_or_default();
    let stream = tokio::net::UnixStream::connect(path).await?;
    Ok(Box::new(stream))
}

#[cfg(not(unix))]
async fn unix(endpoint: &Endpoint) -> io::Result<Box<dyn Stream>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        format!("{endpoint} is a Unix socket, and this host has none"),
    ))
}

/// A PostgreSQL store for `url` over [`NativeTransport`]. It connects when
/// its first transaction begins, inside [`Runtime::block_on`], over TLS
/// checked against Mozilla's roots to any server but this machine (chunk
/// 8.1n).
pub fn postgres(url: &str) -> Result<Postgres, StoreError> {
    Postgres::new(url, Rc::new(NativeTransport))
}

/// A PostgreSQL store for `url` over [`NativeTransport`], secured as its
/// connection in `app.jadpo` says (area 5, "PostgreSQL over TLS"; chunk
/// 8.1n).
pub fn postgres_secured(url: &str, security: Security) -> Result<Postgres, StoreError> {
    Postgres::secured(url, Rc::new(NativeTransport), security)
}

/// What a native host gives the driver factory (chunk 8.1d): tokio's
/// sockets with rustls ([`NativeTransport`]) and HTTP with its connections
/// kept per host ([`fetch::NativeFetch`], chunk 8.1m), one of each per
/// worker, since each worker builds its own. It gives no disk: `jadpo dev`
/// and `jadpo seed` keep their stores of files under `.jadpo/files/`
/// ([`NativeHost::with_files`]), and a deployable's are at their `path:`
/// ([`deployable_supplies`]).
pub fn supplies() -> Supplies {
    Supplies::on(jadpo_runtime::http::address::Target::Native)
        .with_transport(Rc::new(NativeTransport))
        .with_fetch(Rc::new(fetch::NativeFetch::new()))
        .with_clock(Rc::new(system_now_ms))
}

/// The system clock, in milliseconds since 1970: what the S3 driver signs
/// its requests for.
fn system_now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(0))
}

/// What a native deployable gives the driver factory: [`supplies`], the
/// server's own disk, each `Driver.disk` store kept at its connection's
/// `path:` (area 16, "The disk driver"; chunk B2), and HTTP under the
/// runtime's guard ([`fetch::Outward`]) for outgoing webhooks.
pub fn deployable_supplies() -> Supplies {
    supplies()
        .with_disk(Rc::new(files::ServerDisk))
        // The addresses customers register are reached only through the
        // runtime's own guard (area 16, "Outgoing webhooks"; chunk C1b).
        .with_outward(Rc::new(fetch::Outward::default()))
}

/// The runtime's host natively, one per worker thread: each connection's
/// driver as the factory built it ([`NativeHost::with_drivers`]), a store
/// given in place of one, the operating system's randomness for new
/// identities and request ids, the system clock, rate limits counted in
/// the Redis connection `rate_limits:` names when it is told to count there
/// ([`NativeHost::counting_in`]; chunk Q8), and otherwise, or while that
/// store can't count, in bounded memory (area 16), shared by all of a
/// server's workers ([`http::WorkerThread::host`]; chunk 8.1l) and a
/// host's own otherwise,
/// and the work responses leave for after they are sent
/// ([`Host::defer`]), which the HTTP worker takes as each response is
/// handed back ([`NativeHost::take_deferred`]) and runs as tasks of its
/// own on the worker's thread (chunk 6.1a). Each invocation of background
/// work has the whole run limit as its budget, the runtime's default, and
/// what it hands on runs as a task of its own; once the host drains
/// ([`NativeHost::drain`]) its background work stops and gives back what
/// it holds (chunk 6.7).
#[derive(Debug, Default)]
pub struct NativeHost {
    /// Each connection's driver, as the factory built it from the plan
    /// (chunk 8.1d).
    drivers: Drivers,
    /// The most connections one piece of work has open at once, as its
    /// stores were told ([`Postgres::for_work`]; chunk 9.8a).
    at_once: usize,
    /// Stores given in place of the factory's: `jadpo dev`'s databases,
    /// which it chooses itself, and a test's.
    stores: BTreeMap<String, Postgres>,
    /// Every store of files, on the local disk (chunk 6.4b), and which
    /// connections are stores of files (chunk 7.1c).
    files: Option<(files::DiskFiles, FileStores)>,
    /// `jadpo dev`'s call log, which keeps each provider call with its
    /// values (chunk 7.2d).
    call_log: Option<CallLog>,
    /// The address of each service Jadpo runs, by connection (chunk K11),
    /// as whoever started them hands them over.
    services: Option<services::Addresses>,
    /// Where each request's timeline goes, when every invocation keeps
    /// one, as `jadpo dev`'s do (chunk E0).
    timelines: Option<Timelines>,
    /// The rate-limit counters: the server's one table, which its workers
    /// share (chunk 8.1l).
    limits: Arc<RateLimits>,
    /// The store `rate_limits:` names, when a deployable counts there: a
    /// Redis connection (chunk Q8). `jadpo dev` and a test name none.
    counted_in: Option<String>,
    /// Whether that store is being asked, which the server's workers share.
    health: Arc<StoreHealth>,
    /// Whether every cache, and every entity in Redis, is kept in this
    /// process's memory, whatever its driver: `jadpo dev`'s (area 11, "In
    /// development"; chunks Q9 and Q10).
    caches_in_memory: bool,
    deferred: Deferred,
    /// The background work it has running (deferred work, ticks, work
    /// handed on), and whether it is shutting down (chunk 6.7).
    background: Rc<tracked::Tracked>,
    /// What the runtime fetches on its own account (chunk 7.7b).
    outbound: fetch::Outward,
    /// The deployable's log, for what the runtime records as it runs
    /// (area 4, "Logging"); none for `jadpo dev` and a test.
    log: Option<jadpo_runtime::deployable::Log>,
    /// The program's telemetry on this worker (area 16, "Telemetry";
    /// chunk O1): what each request's trace, metrics and logs go to.
    telemetry: Option<Rc<jadpo_runtime::telemetry::Telemetry>>,
    /// What its sockets hear of each channel (chunk WS2).
    channels: Rc<channels::Hub>,
    /// `jadpo dev`'s local issuer, in the configured external-token
    /// issuer's place (area 8, "External tokens in tests and `jadpo dev`";
    /// chunk A3). Only with `testing`: a deployable has none.
    #[cfg(feature = "testing")]
    local_issuer: Option<jadpo_runtime::http::local_issuer::LocalIssuer>,
    /// The app's Matter connection's fabric, which every worker shares
    /// (area 11, "Where it runs"; chunk MT1).
    matter: Option<HeldFabric>,
}

/// A worker's handle on the Matter fabric, by its connection's name.
#[derive(Clone)]
struct HeldFabric(String, Rc<dyn jadpo_runtime::fabric::Controller>);

impl std::fmt::Debug for HeldFabric {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("HeldFabric")
            .field(&self.0)
            .finish_non_exhaustive()
    }
}

/// Which connections are stores of files: what a host gives the disk
/// driver for, and nothing else (chunk 7.1c).
#[derive(Clone)]
struct FileStores(Rc<dyn Fn(&str) -> bool>);

impl std::fmt::Debug for FileStores {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FileStores")
    }
}

/// A development call log, held for the host.
#[derive(Clone)]
struct CallLog(Rc<dyn jadpo_runtime::call_log::CallLog>);

/// What `jadpo dev`'s host hands each request's timeline to, with its
/// request id (chunk E0).
pub type KeepTimeline = Rc<dyn Fn(&str, Box<jadpo_runtime::timeline::Timeline>)>;

/// Where `jadpo dev`'s host hands each request's timeline.
#[derive(Clone)]
struct Timelines(KeepTimeline);

impl std::fmt::Debug for Timelines {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Timelines")
    }
}

impl std::fmt::Debug for CallLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CallLog")
    }
}

/// How long a host draining waits for its background work to give back
/// what it holds before the process ends without it: each piece stops at
/// once, so this only bounds the statements that give its claims back.
/// A stopping server's worker waits as long for its connections to give
/// the answers they owe first (chunk 8.1l).
pub const DRAIN_GRACE: Duration = Duration::from_secs(10);

/// Work given to run after a response, until the worker takes it.
#[derive(Default)]
struct Deferred(RefCell<Vec<LocalFuture<'static, ()>>>);

impl std::fmt::Debug for Deferred {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Deferred({})", self.0.borrow().len())
    }
}

impl NativeHost {
    pub fn new() -> NativeHost {
        NativeHost::default()
    }

    /// What its sockets hear of each channel (chunk WS2).
    pub(crate) fn channels(&self) -> &Rc<channels::Hub> {
        &self.channels
    }

    /// The store `store` when it is PostgreSQL's: what a worker listens on
    /// for channel messages (chunk WS2).
    pub(crate) fn postgres_store(&self, store: &str) -> Option<&Postgres> {
        self.stores
            .get(store)
            .or_else(|| self.drivers.database(store))
    }

    /// Gives each connection the driver `drivers` built for it from the
    /// plan's connections table (chunk 8.1d): what a deployable and `jadpo
    /// dev` run on, `jadpo dev` with its fakes in front.
    pub fn with_drivers(mut self, drivers: Drivers) -> NativeHost {
        self.at_once = self.at_once.max(drivers.at_once());
        self.drivers = drivers;
        self
    }

    /// Runs the app's Matter connection's controller on `fabric`, which
    /// the server's workers share (area 11, "Where it runs"; chunk MT1).
    pub fn with_matter(mut self, fabric: &Arc<matter::MatterFabric>) -> NativeHost {
        self.matter = Some(HeldFabric(
            fabric.connection().to_string(),
            fabric.controller(),
        ));
        self
    }

    /// Logs to `log` what the runtime records as it runs: a deployable's
    /// host.
    pub fn with_log(mut self, log: jadpo_runtime::deployable::Log) -> NativeHost {
        self.log = Some(log);
        self
    }

    /// Sends and keeps the program's telemetry through `telemetry` (chunk
    /// O1), which hears every event the runtime logs.
    pub fn with_telemetry(
        mut self,
        telemetry: Rc<jadpo_runtime::telemetry::Telemetry>,
    ) -> NativeHost {
        self.telemetry = Some(telemetry);
        self
    }

    /// Fetches what the runtime asks for on its own account through
    /// `outbound`: a test's [`fetch::Outward::reaching`], under the same
    /// guard but for the one host it stands in for. Never built outside a
    /// test.
    #[cfg(any(test, feature = "test-outbound"))]
    pub fn with_outbound(mut self, outbound: fetch::Outward) -> NativeHost {
        self.outbound = outbound;
        self
    }

    /// Adds store `name`, a PostgreSQL database, in place of the one the
    /// factory built for it: `jadpo dev`'s, which it chooses itself, and a
    /// test's.
    pub fn with_store(mut self, name: impl Into<String>, store: Postgres) -> NativeHost {
        self.at_once = self.at_once.max(store.at_once());
        self.stores.insert(name.into(), store);
        self
    }

    /// Keeps every store of files on the local disk, as `files` says
    /// (chunk 6.4b): the connections `stores` says are stores of files,
    /// which `jadpo dev` reads from the program it runs now, and no other
    /// (chunk 7.1c).
    pub fn with_files(
        mut self,
        files: files::DiskFiles,
        stores: impl Fn(&str) -> bool + 'static,
    ) -> NativeHost {
        self.files = Some((files, FileStores(Rc::new(stores))));
        self
    }

    /// Counts rate limits in `limits`: the table every worker of a server
    /// shares (chunk 8.1l), and asks the store as `health` says, which
    /// they share too.
    pub(crate) fn with_rate_limits(
        mut self,
        limits: Arc<RateLimits>,
        health: Arc<StoreHealth>,
    ) -> NativeHost {
        self.limits = limits;
        self.health = health;
        self
    }

    /// Keeps every cache, and every entity in Redis, in this process's
    /// memory, whatever its driver: what `jadpo dev` does (area 11, "In
    /// development"; chunks Q9 and Q10).
    pub fn caching_in_memory(mut self) -> NativeHost {
        self.caches_in_memory = true;
        self
    }

    /// Counts rate limits in connection `store`, the one `rate_limits:`
    /// names, when its driver counts (a Redis connection's), and in memory
    /// while it can't (area 16, "Where the counts are kept"; chunk Q8):
    /// what a deployable's workers do. `None` counts in memory alone.
    pub fn counting_in(mut self, store: Option<&str>) -> NativeHost {
        self.counted_in = store.map(str::to_string);
        self
    }

    /// Keeps every invocation's timeline, handing each request's to
    /// `kept` with its request id, for `jadpo trace` (chunk E0).
    pub fn keeping_timelines(mut self, kept: KeepTimeline) -> NativeHost {
        self.timelines = Some(Timelines(kept));
        self
    }

    /// Keeps each provider call with its values in `log` (chunk 7.2d).
    pub fn with_call_log(mut self, log: Rc<dyn jadpo_runtime::call_log::CallLog>) -> NativeHost {
        self.call_log = Some(CallLog(log));
        self
    }

    /// Hands each connection to a service Jadpo runs the address in
    /// `addresses`, which whoever starts the services keeps current
    /// (chunk K11).
    pub fn with_services(mut self, addresses: services::Addresses) -> NativeHost {
        self.services = Some(addresses);
        self
    }

    /// Accepts `issuer`'s tokens in place of the configured external-token
    /// issuer's, fetching nothing from it: `jadpo dev`'s, and only its.
    #[cfg(feature = "testing")]
    pub fn with_local_issuer(
        mut self,
        issuer: jadpo_runtime::http::local_issuer::LocalIssuer,
    ) -> NativeHost {
        self.local_issuer = Some(issuer);
        self
    }

    /// The work it was given to run after the response being answered,
    /// for whoever sends that response to run once it has been handed
    /// back: the HTTP worker, as a task on its thread. Each is counted as
    /// the host's background work, which a drain waits for.
    pub fn take_deferred(&self) -> Vec<LocalFuture<'static, ()>> {
        std::mem::take(&mut *self.deferred.0.borrow_mut())
            .into_iter()
            .map(|work| self.track(work))
            .collect()
    }

    /// `work` counted as the host's background work until it ends or is
    /// dropped, so a drain waits for it: what the runtime's tick runs as.
    pub fn track(&self, work: LocalFuture<'static, ()>) -> LocalFuture<'static, ()> {
        self.background.track(work)
    }

    /// Shuts its background work down (chunk 6.7): every budget it runs
    /// within ends at once, so the piece each is running stops and gives
    /// back what it held, and it takes nothing more. The future waits for
    /// that work to end, at most [`DRAIN_GRACE`].
    pub fn drain(&self) -> LocalFuture<'static, ()> {
        self.background.stop(DRAIN_GRACE)
    }
}

/// The passkey ceremonies every native host carries, and a test's host
/// natively: the runtime's own (area 8, "Passkeys"), their challenges from
/// the operating system's generator.
pub static PASSKEYS: jadpo_runtime::webauthn::WebAuthn =
    jadpo_runtime::webauthn::WebAuthn::new(os_random);

/// The operating system's cryptographic generator, through getrandom:
/// `false` when it can't give, never a weaker source.
fn os_random(bytes: &mut [u8]) -> bool {
    getrandom::fill(bytes).is_ok()
}

impl Host for NativeHost {
    /// The disk driver given for a store of files (chunk 6.4b; narrowed
    /// to those in chunk 7.1c), else the driver the factory built for the
    /// connection (chunk 8.1d); none for any other.
    fn capability(&self, connection: &str) -> Option<&dyn jadpo_runtime::capability::Capability> {
        if let Some((files, stores)) = &self.files
            && (stores.0)(connection)
        {
            return Some(files as &dyn jadpo_runtime::capability::Capability);
        }
        self.drivers.capability(connection)
    }

    fn call_log(&self) -> Option<&dyn jadpo_runtime::call_log::CallLog> {
        self.call_log.as_ref().map(|log| log.0.as_ref())
    }

    fn service_address(&self, connection: &str) -> Option<String> {
        self.services.as_ref()?.get(connection)
    }

    fn keeps_timelines(&self) -> bool {
        self.timelines.is_some()
    }

    fn timeline_kept(&self, request_id: &str, timeline: Box<jadpo_runtime::timeline::Timeline>) {
        if let Some(kept) = &self.timelines {
            (kept.0)(request_id, timeline);
        }
    }

    /// The runtime's ceremonies ([`PASSKEYS`]).
    fn passkeys(&self) -> Option<&dyn jadpo_runtime::Passkeys> {
        Some(&PASSKEYS)
    }

    #[cfg(feature = "testing")]
    fn local_issuer(&self) -> Option<&jadpo_runtime::http::local_issuer::LocalIssuer> {
        self.local_issuer.as_ref()
    }

    /// A store given in its place, else the one the factory built.
    fn database(&self, store: &str) -> Option<&dyn Database> {
        self.stores
            .get(store)
            .map(|store| store as &dyn Database)
            .or_else(|| self.drivers.store(store))
    }

    fn at_once(&self) -> usize {
        self.at_once.max(1)
    }

    /// HTTPS to public addresses only ([`fetch::Outward`]).
    fn outbound(&self) -> Option<&dyn jadpo_runtime::Outbound> {
        Some(&self.outbound)
    }

    fn telemetry(&self) -> Option<&jadpo_runtime::telemetry::Telemetry> {
        self.telemetry.as_deref()
    }

    /// Kept for the HTTP worker, which runs it once the response is handed
    /// back ([`NativeHost::take_deferred`]).
    fn defer(&self, work: LocalFuture<'static, ()>) {
        self.deferred.0.borrow_mut().push(work);
    }

    /// A task of its own on this thread, counted as background work; none
    /// once the host is draining, since what it would run waits in the
    /// store for the next process. Called only from work this thread's
    /// `LocalSet` runs, as everything a worker defers is.
    fn hand_on(&self, work: jadpo_runtime::runner::HandOn) {
        if self.background.stopped() {
            return;
        }
        tokio::task::spawn_local(self.track(work.run()));
    }

    /// Finishes once [`NativeHost::drain`] begins.
    fn stopping(&self) -> LocalFuture<'_, ()> {
        self.background.stopping()
    }

    /// The process's environment.
    fn variable(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    /// Whether the worker is listening for what is sent to its channels.
    fn channels_heard(&self) -> LocalFuture<'_, bool> {
        Box::pin(self.channels.listening())
    }

    fn release(&self) -> String {
        self.log
            .as_ref()
            .map_or_else(|| "dev".to_string(), |log| log.stamp().release())
    }

    fn log(&self, event: &str, fields: serde_json::Map<String, serde_json::Value>) {
        if let Some(telemetry) = &self.telemetry {
            telemetry.log(jadpo_runtime::Host::now_ms(self), event, &fields);
        }
        if let Some(log) = &self.log {
            log.event_of(event, fields);
        }
    }

    /// The operating system's cryptographic generator, through getrandom:
    /// `false` when it can't give, never a weaker source.
    fn random(&self, bytes: &mut [u8]) -> bool {
        os_random(bytes)
    }

    /// tokio's timer, which runs inside [`Runtime::block_on`].
    fn sleep(&self, millis: u64) -> LocalFuture<'_, ()> {
        Box::pin(tokio::time::sleep(std::time::Duration::from_millis(millis)))
    }

    /// tokio's yield, which wakes the task only after the I/O driver is
    /// polled: a task that wakes itself is polled again first, up to a
    /// `LocalSet`'s whole tick, so other requests' replies would wait.
    fn yield_now(&self) -> LocalFuture<'_, ()> {
        Box::pin(tokio::task::yield_now())
    }

    /// tokio's blocking pool, at most one a core at once for the process.
    fn aside(&self, work: jadpo_runtime::Aside) -> LocalFuture<'_, ()> {
        Box::pin(aside::run(work))
    }

    /// The process's monotonic clock, from when it was first read.
    fn monotonic_ms(&self) -> Option<u64> {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        let start = START.get_or_init(std::time::Instant::now);
        u64::try_from(start.elapsed().as_millis()).ok()
    }

    /// The system clock.
    fn now_ms(&self) -> Option<i64> {
        let elapsed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?;
        i64::try_from(elapsed.as_millis()).ok()
    }

    /// Counted in the store it was told to count in, while that counts
    /// ([`ratelimit::counted_by_store`]: one that can't is left alone for 10
    /// seconds, and logged once each time it stops); otherwise in memory,
    /// the server's one table, which its workers share (chunk 8.1l).
    fn rate_limit<'a>(
        &'a self,
        key: &'a str,
        limit: RateLimit,
        now: i64,
    ) -> LocalFuture<'a, Allowed> {
        let store = self
            .counted_in
            .as_deref()
            .and_then(|connection| Some((connection, self.drivers.counting_store(connection)?)));
        let Some((connection, store)) = store else {
            let allowed = self.limits.allow(key, limit, now);
            return Box::pin(async move { allowed });
        };
        Box::pin(async move {
            let counted = ratelimit::counted_by_store(
                &self.health,
                connection,
                store,
                (key, limit),
                self.monotonic_ms(),
                |fields| self.log("rate_limits.fallback", fields),
            )
            .await;
            counted.unwrap_or_else(|| self.limits.allow(key, limit, now))
        })
    }

    /// The cache's driver as the factory built it: its Redis connection,
    /// or this process's memory for `Driver.memory`; under `jadpo dev`,
    /// this process's memory for every cache (chunk Q9).
    fn cache(&self, connection: &str) -> Option<Rc<dyn jadpo_runtime::caches::Cache>> {
        if self.caches_in_memory {
            return Some(Rc::new(jadpo_runtime::caches::MemoryCache::process(
                connection,
            )));
        }
        self.drivers.cache(connection)
    }

    /// The Redis connection an entity's records are kept in, as the factory
    /// built it; under `jadpo dev`, this process's memory (chunk Q10).
    fn records(&self, connection: &str) -> Option<Rc<dyn jadpo_runtime::redis::Records>> {
        if self.caches_in_memory {
            return Some(Rc::new(jadpo_runtime::redis::MemoryRecords::process(
                connection,
            )));
        }
        self.drivers.records(connection)
    }

    /// The Kafka connection's consumer, as the factory built it, a member
    /// of its group for as long as the host lasts (chunk L2g); none under
    /// `jadpo dev`, which reads no topic.
    fn consumer(&self, connection: &str) -> Option<Rc<dyn jadpo_runtime::receiving::Consumer>> {
        if self.caches_in_memory {
            return None;
        }
        self.drivers.consumer(connection)
    }

    /// The WebSocket connection's socket, as the factory built it (chunk
    /// WS4); none under `jadpo dev`, which opens no socket.
    fn socket(&self, connection: &str) -> Option<Rc<dyn jadpo_runtime::sockets::Socket>> {
        if self.caches_in_memory {
            return None;
        }
        self.drivers.socket(connection)
    }

    /// The Matter connection's controller, which every worker shares
    /// (chunk MT1).
    fn matter(&self, connection: &str) -> Option<Rc<dyn jadpo_runtime::fabric::Controller>> {
        self.matter
            .as_ref()
            .filter(|held| held.0 == connection)
            .map(|held| Rc::clone(&held.1))
    }

    /// The MQTT connection's session, as the factory built it (chunk
    /// WS5); none under `jadpo dev`, which connects to no broker.
    fn broker(&self, connection: &str) -> Option<Rc<dyn jadpo_runtime::brokers::Broker>> {
        if self.caches_in_memory {
            return None;
        }
        self.drivers.broker(connection)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jadpo_runtime::Database;

    #[test]
    fn a_server_that_isnt_there_is_unavailable() {
        let runtime = Runtime::new().unwrap();
        let dir = std::env::temp_dir().join(format!("jadpo-nothing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = postgres(&format!(
            "host={} user=jadpo dbname=postgres",
            dir.display()
        ))
        .unwrap();
        let begun = runtime.block_on(store.begin());
        assert_eq!(begun.err(), Some(StoreError::Unavailable));
        let _ = std::fs::remove_dir(&dir);
    }

    /// A connection that never opens, as to a host that drops what is
    /// sent to it, times out rather than holding its driver (chunk 8.4d).
    #[test]
    fn a_connection_that_never_opens_times_out() {
        let runtime = Runtime::new().unwrap();
        let began = std::time::Instant::now();
        let never = runtime.block_on(opened(
            Duration::from_millis(50),
            std::future::pending::<io::Result<()>>(),
        ));
        assert_eq!(
            never.map_err(|error| error.kind()),
            Err(io::ErrorKind::TimedOut)
        );
        assert!(began.elapsed() < Duration::from_secs(5));
        assert_eq!(CONNECT_TIMEOUT, Duration::from_secs(10));
    }

    #[test]
    fn random_bytes_come_from_the_operating_systems_generator() {
        let host = NativeHost::new();
        let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
        assert!(host.random(&mut a) && host.random(&mut b));
        assert_ne!(a, b, "each fill is new");
        assert_ne!(a, [0u8; 32]);
    }

    #[test]
    fn a_url_that_isnt_one_is_a_fault() {
        for url in ["postgresql://h:notaport/db", "dbname=nowhere"] {
            assert!(matches!(postgres(url), Err(StoreError::Fault(_))), "{url}");
        }
        let store = postgres("postgresql://jadpo@db.internal:6543/app").unwrap();
        assert_eq!(
            store.endpoints().first(),
            Some(&Endpoint::Tcp {
                host: "db.internal".into(),
                port: 6543
            })
        );
    }
}
