//! A compiled deployable on the native host (roadmap chunk 8.1o;
//! docs/compiler-runtime.md §2.6, "A native deployable"): what the binary
//! `jadpo build` writes runs, from its `main` to its last log line.
//!
//! [`run`] starts the program the generated crate holds the way area 10
//! says an application starts: it reads only the variables its settings
//! name, through `config::load`, and refuses to start, naming each setting
//! and its variable but never a value, when one is missing or invalid. It
//! builds each connection's driver through the factory (chunk 8.1d) and
//! checks every database it keeps migrations in against the migrations the
//! build holds: one not applied, or a database that applied one the build
//! doesn't have, stops the start (area 5, "Migrations"), and a database
//! that can't be reached yet is waited for, since a database that is down
//! is not a configuration error (area 10). It replays the erasure log, so
//! a restored backup is erased before anything is served (area 15; chunk
//! P4c). Only then does it open its
//! port: `PORT` (8080 when unset) on `HOST` (every IPv4 interface when
//! unset), with a worker per core, each serving and ticking through the
//! runtime's `Serving` on its own `NativeHost`
//! ([`crate::http::AppHandler`]). The
//! first SIGTERM or ctrl-c stops it: it accepts nothing more, lets each
//! connection give the answer it owes and its background work give back
//! what it holds ([`crate::http::Server::stop`]), then ends.
//!
//! What it says is one JSON object a line on standard output, each
//! carrying the build stamp (area 18, "Production builds": the build id,
//! the commit, whether the tree was modified, the compiler, the deployable
//! and the target), so every event names the build it came from:
//! `runtime.startup_failed` with every problem that stopped the start,
//! `runtime.waiting` while a database can't be reached, `runtime.started`
//! with where it listens and each connection whose driver couldn't be
//! built (which the runtime answers `misconfigured`),
//! `runtime.erasures_replayed` when the replay found anyone logged still
//! there, `runtime.ticked`
//! after each tick, its own timer's or the `tick` command's, with each
//! store it couldn't work in, `operation.failed` for a fault behind a 500
//! (area 17, "Errors point at the `.jadpo` line"), and `runtime.stopped`.
//! How it starts, compares its stores and logs a fault or a tick is the
//! runtime's, shared with the Workers host
//! (`jadpo_runtime::deployable`, chunk 8.4c).
//!
//! Its one argument is a command: none, or `serve`, serves as above; `tick`
//! runs one tick and ends ([`tick`]; area 12, question 16; chunk 8.2g), what another scheduler runs each minute when
//! `schedules: { trigger: ScheduleTrigger.external }` says the server's
//! own timer never ticks. Anything else is `runtime.startup_failed`,
//! ending with code 2.

use std::cell::RefCell;
use std::ffi::OsString;
use std::io::Write;
use std::net::{SocketAddr, TcpListener, ToSocketAddrs};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use jadpo_drivers::factory::Unbuilt;
use jadpo_drivers::postgres::Share;
use jadpo_runtime::compiled::Program;
use jadpo_runtime::config::ConfigValues;
use jadpo_runtime::deployable::{
    Compared, Log, Logged, Then, ahead, compare_store, compare_stores, problem, replay_problem,
    unbuilt, waiting,
};
use jadpo_runtime::http::address::Target;
use jadpo_runtime::http::{Request, Response};
use jadpo_runtime::schedules::Ticked;
use jadpo_runtime::serve::Serving;
use jadpo_runtime::telemetry::unsent::{InMemory, Unsent};
use jadpo_runtime::{Database, Executor, Host, LocalFuture};
use jadpo_std::{ScheduleTrigger, Unreadable};
use serde_json::{Value, json};

use crate::connections::{Needs, Shares};
use crate::http::{AppHandler, Handler, MakeHandler, WorkerThread, serve};
use crate::tracked::unless;
use crate::{DRAIN_GRACE, Drivers, NativeHost, Runtime, Supplies, deployable_supplies};

/// What a generated deployable's `main` hands [`run`]: the program, its
/// build stamp and each store's migrations, shared with the Workers host
/// (chunk 8.2b).
pub use jadpo_runtime::deployable::{Deployable, Migration, Stamp, Store};

/// The port a deployable listens on when `PORT` doesn't say.
pub const DEFAULT_PORT: u16 = 8080;

/// The longest a deployable waits between tries at a database it can't
/// reach yet as it starts.
const MOST_WAIT: Duration = Duration::from_secs(10);

/// What the binary was asked to do, by its one argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// None, or `serve`: listen until stopped.
    Serve,
    /// `tick`: one tick, then end.
    Tick,
}

impl Command {
    /// The command `arguments` (those after the program's name) name, or
    /// `None` when they name none.
    pub fn read(arguments: &[OsString]) -> Option<Command> {
        match arguments {
            [] => Some(Command::Serve),
            [command] if command == "serve" => Some(Command::Serve),
            [command] if command == "tick" => Some(Command::Tick),
            _ => None,
        }
    }
}

/// Runs `deployable` as its arguments say: serving until it is stopped, or
/// one tick. Its exit code: 1 when it couldn't start or a tick couldn't
/// work in a store, 2 when its arguments name no command.
pub fn run(deployable: &Deployable) -> ExitCode {
    // Each schedule lease it takes names it (area 12, "Watching
    // schedules").
    crate::name_instance();
    let log = Log::new(deployable.stamp, standard_output);
    // A panic is logged as `runtime.panicked`, its frame the part of
    // Jadpo it happened in, never its message (area 17).
    log.on_panic();
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let outcome = match Command::read(&arguments) {
        Some(Command::Serve) => start(deployable, &log).map(|()| ExitCode::SUCCESS),
        Some(Command::Tick) => tick(deployable, &log),
        None => {
            // What was given isn't repeated: an argument may hold anything.
            log.event(
                "runtime.startup_failed",
                [(
                    "problems",
                    json!([problem(
                        "command_unknown",
                        format!(
                            "`{}` takes one command or none: `serve`, which it does with none, or `tick`, which runs one tick and ends.",
                            deployable.stamp.deployable
                        ),
                    )]),
                )],
            );
            return ExitCode::from(2);
        }
    };
    outcome.unwrap_or_else(|problems| {
        log.event(
            "runtime.startup_failed",
            [("problems", Value::Array(problems))],
        );
        ExitCode::from(1)
    })
}

/// The program, reading its settings from the environment, or what stops
/// it: what serving and a tick both start with, as a Worker starts
/// (`jadpo_runtime::deployable::start`).
fn configured(deployable: &Deployable) -> Result<(Program, ConfigValues), Vec<Value>> {
    let environment = |name: &str| std::env::var(name).ok();
    jadpo_runtime::deployable::start(deployable, &environment, Target::Native)
}

/// What ticks the program: the server's own timer unless
/// `schedules: { trigger: }` leaves it to another scheduler.
fn trigger(program: &Program) -> ScheduleTrigger {
    program
        .plan()
        .schedules()
        .map(|plan| plan.trigger)
        .unwrap_or_default()
}

/// Everything from reading the settings to stopping; the problems that
/// stopped the start, as log objects.
fn start(deployable: &Deployable, log: &Log) -> Result<(), Vec<Value>> {
    // Before the first thread it starts, which watches the signals.
    let permitted = crate::matter::keep_permissions().map_err(|error| {
        vec![problem(
            "permissions_passed_on",
            format!(
                "Its other threads and the programs it starts couldn't be kept from having its permissions: {error}."
            ),
        )]
    })?;
    let stop = watched()?;
    let (program, values) = configured(deployable)?;
    let environment = |name: &str| std::env::var(name).ok();
    let address = listen_address(environment("HOST"), environment("PORT"))
        .map_err(|why| vec![problem("address_invalid", why)])?;
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let needs = Needs::of(program.plan());
    let shares = shares(cores, needs)?;
    // Its checks run one after another before a worker starts, and have
    // closed what they opened by then.
    let checking = shares_off_duty(needs)?;
    let trigger = trigger(&program);
    let unbuilt = check_stores(deployable, &program, &checking, &stop, log)?;
    if !stop.load(Ordering::SeqCst) {
        replay_erasures(&program, &checking, &stop, log)?;
    }
    if !stop.load(Ordering::SeqCst) {
        check_field_keys(&program, &checking, &stop)?;
    }
    if stop.load(Ordering::SeqCst) {
        log.event("runtime.stopped", []);
        return Ok(());
    }
    // The Matter fabric its setting holds, read once for every worker; a
    // setting that isn't one stops the start (area 11, "Where it runs";
    // chunk MT1).
    let fabric = crate::matter::fabric(program.runtime(), &values, crate::matter::now_unix())
        .map_err(|problem| vec![problem])?;
    // As a Thread border router it needs permissions and a device, and a
    // server without them stops here, naming each (area 11, "Jadpo as a
    // border router"; chunk MT16).
    let opened = crate::matter::border_router(program.runtime(), fabric.as_ref(), permitted)?;
    if let Some(interface) = opened {
        log.event(
            "matter.border_router_opened",
            [("interface", Value::from(interface))],
        );
    }
    // `jadpo matter` asks it through a socket of its own, on this machine
    // (area 14, "`jadpo matter`"; chunk MT1); another server of it already
    // answering there keeps it, and this one, a standby, opens it once that
    // one has stopped, so the server that takes the fabric answers it
    // (chunk MT3).
    let mut matter_control = None;
    let mut matter_waiting = None;
    if let Some(fabric) = fabric.as_ref() {
        let folder = crate::matter::folder(&|name| std::env::var(name).ok());
        let socket = crate::matter::socket(&folder, &format!("jadpo-{}", deployable.qualified));
        match crate::matter::listen(&socket, fabric) {
            Ok(control) => matter_control = Some(control),
            Err(message) => {
                log.event("matter.control_failed", [("message", Value::from(message))]);
                if socket.exists() {
                    matter_waiting = Some((socket, Arc::clone(fabric)));
                }
            }
        }
    }
    let values = Arc::new(values);
    // Its services, started before it listens so its first calls find
    // them (area 11, "Services"; chunk K11b).
    let services = crate::deployable_services::start(deployable, &program, &values, *log);
    let listener = TcpListener::bind(address).map_err(|error| {
        vec![problem(
            "listen_failed",
            format!("It couldn't listen on {address}: {error}."),
        )]
    })?;
    let workers = shares.workers;
    if workers < cores {
        log.event(
            "runtime.workers_limited",
            [
                ("workers", Value::from(workers)),
                ("cores", Value::from(cores)),
                ("database_connections", Value::from(shares.total)),
                (
                    "message",
                    Value::from(format!(
                        "It starts {workers} workers rather than one for each of {cores} cores, since each needs database connections of its own and it may open {}. Raise `{}` to use every core.",
                        shares.total,
                        crate::connections::VARIABLE
                    )),
                ),
            ],
        );
    }
    let unsent = telemetry_unsent(deployable, &program, &values, log);
    let routing = fabric.clone();
    let server = serve(
        listener,
        workers,
        handlers(
            deployable.program,
            Arc::clone(&values),
            *log,
            trigger == ScheduleTrigger::Native,
            Shared {
                unsent,
                services: services.addresses(),
                fabric,
                connections: shares,
            },
        ),
    )
    .map_err(|error| {
        vec![problem(
            "listen_failed",
            format!("Its workers couldn't start: {error}."),
        )]
    })?;
    log.event(
        "runtime.started",
        [
            ("address", Value::from(server.address().to_string())),
            ("workers", Value::from(workers)),
            (
                "database_connections",
                shares.any().then_some(shares.total).into(),
            ),
            ("trigger", Value::from(trigger.name())),
            ("unbuilt", self::unbuilt(&unbuilt)),
            (
                "log_hash_key",
                Value::from(jadpo_runtime::logging::key_source(&NativeHost::new())),
            ),
            ("services", services.started()),
        ],
    );
    let mut waited = 0_u32;
    while !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(50));
        waited += 1;
        if waited.is_multiple_of(20)
            && let Some((socket, fabric)) = &matter_waiting
            && let Ok(control) = crate::matter::listen(socket, fabric)
        {
            matter_control = Some(control);
            matter_waiting = None;
        }
    }
    // Before it drains, which may take longer than it is given.
    if let Some(fabric) = &routing {
        fabric.stop_routing();
    }
    drop(routing);
    server.stop();
    drop(matter_control);
    // Once nothing more calls them, the services it started are removed.
    drop(services);
    log.event("runtime.stopped", []);
    Ok(())
}

/// How the total of database connections the environment sets, or the
/// default, is divided between a worker for each of `cores`.
fn shares(cores: usize, needs: Needs) -> Result<Shares, Vec<Value>> {
    // One that isn't UTF-8 is no number, rather than unset.
    let given = std::env::var_os(crate::connections::VARIABLE)
        .map(|value| value.to_string_lossy().into_owned());
    crate::connections::total(given)
        .and_then(|given| Shares::new(given, cores, needs))
        .map_err(|why| vec![problem("database_connections_invalid", why)])
}

/// [`shares`] for work on one thread that listens on nothing and holds no
/// lock: what the start checks, and a `tick`.
fn shares_off_duty(needs: Needs) -> Result<Shares, Vec<Value>> {
    shares(1, needs.off_duty())
}

/// What one worker's drivers are built from, its stores drawing on `share`.
fn worker_supplies(share: Share) -> Supplies {
    deployable_supplies().with_share(share)
}

/// SIGTERM and ctrl-c, watched.
fn watched() -> Result<Arc<AtomicBool>, Vec<Value>> {
    crate::stop_signals().map_err(|error| {
        vec![problem(
            "signals",
            format!("SIGTERM and ctrl-c couldn't be watched: {error}"),
        )]
    })
}

/// One tick, `<deployable> tick` (area 12, question 16; chunk 8.2g): the settings read and each store compared with
/// the build's migrations as serving does, except that a database that
/// can't be reached isn't waited for, since the scheduler's next run is
/// the next try and the ticks missed meanwhile become one run; then the
/// runtime's tick through `Serving` on a `NativeHost`, which logs it as
/// `runtime.ticked` as it logs a server's (chunk 8.4c). Code 0, or 1 when
/// the tick couldn't work in a store, panicked or outlasted the drain
/// ([`tick_code`]); a schedule's failed run is recorded, alerted and
/// retried at its next due time, as a server's is. The first SIGTERM or
/// ctrl-c drains it as a server drains its background work, giving back
/// what it holds, and it ends with `runtime.stopped`.
fn tick(deployable: &Deployable, log: &Log) -> Result<ExitCode, Vec<Value>> {
    let stop = watched()?;
    let (program, values) = configured(deployable)?;
    let shares = shares_off_duty(Needs::of(program.plan()))?;
    let runtime = Runtime::new().map_err(|error| {
        vec![problem(
            "runtime",
            format!("Its runtime couldn't start: {error}."),
        )]
    })?;
    let drivers = match program.started() {
        Some(started) => Drivers::build(
            &program.runtime().connections,
            &started,
            &worker_supplies(shares.share(0)),
        ),
        None => Drivers::default(),
    };
    let Some(stores) = unless_stopped(
        &runtime,
        &stop,
        compare_stores(
            deployable,
            |name| {
                drivers
                    .database(name)
                    .map(|database| database as &dyn Database)
            },
            drivers.unbuilt(),
            Then::NextTick,
            None,
        ),
    ) else {
        log.event("runtime.stopped", []);
        return Ok(ExitCode::SUCCESS);
    };
    if !stores.problems.is_empty() {
        return Err(stores.problems);
    }
    let logged = Rc::new(Logged::new(*log, drivers.unbuilt()));
    // Its runs', deliveries' and its own telemetry, sent before it ends,
    // what the collector can't be sent kept in the folder a server's
    // workers share (chunk O7).
    let unsent = telemetry_unsent(deployable, &program, &values, log);
    let environment = |name: &str| std::env::var(name).ok();
    let telemetry = jadpo_runtime::deployable::telemetry(
        &program,
        &values,
        &environment,
        &log.stamp(),
        Rc::new(crate::fetch::NativeFetch::new()),
        unsent.map(|unsent| Rc::new(unsent) as Rc<dyn Unsent>),
    );
    let mut host = NativeHost::new().with_drivers(drivers).with_log(*log);
    if let Some(telemetry) = telemetry {
        host = host.with_telemetry(Rc::new(telemetry));
    }
    let host = Rc::new(host);
    // A tick is a start like any other: the scheduler's next run tries again.
    let replay = jadpo_runtime::deployable::replay_erasures(&*host, program.plan(), log);
    match unless_stopped(&runtime, &stop, replay) {
        None => {
            log.event("runtime.stopped", []);
            return Ok(ExitCode::SUCCESS);
        }
        Some(Err(stopped)) => return Err(vec![replay_problem(&stopped)]),
        Some(Ok(())) => {}
    }
    let program: Rc<dyn Executor> = Rc::new(program);
    let serving = Serving::new(Rc::clone(&host) as Rc<dyn Host>, move || {
        Rc::clone(&program)
    })
    .observed_by(logged);
    let (ticked, stopped) = runtime.block_on(async {
        let slot: Rc<RefCell<Option<Ticked>>> = Rc::default();
        let tick = serving.tick();
        let filled = Rc::clone(&slot);
        let work = host.track(Box::pin(async move {
            *filled.borrow_mut() = tick.await;
        }));
        let mut task = std::pin::pin!(tokio::task::spawn_local(work));
        let stopping = async {
            while !stop.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        let stopped = unless(task.as_mut(), stopping).await.is_none();
        if stopped {
            // Every budget it runs within ends, so the piece running
            // gives back what it holds.
            host.drain().await;
            let _ = tokio::time::timeout(DRAIN_GRACE, task).await;
        }
        (slot.borrow_mut().take(), stopped)
    });
    let code = tick_code(ticked.as_ref());
    if stopped {
        log.event("runtime.stopped", []);
    }
    Ok(ExitCode::from(code))
}

/// The code `<deployable> tick` ends with for what its tick gave: 0 once
/// it ran to its end and could work in every store, 1 when it couldn't,
/// and 1 when it gave nothing, having panicked or outlasted the drain
/// (chunk 8.4b), so the scheduler sees it didn't finish.
fn tick_code(ticked: Option<&Ticked>) -> u8 {
    match ticked {
        Some(ticked) if ticked.problems.is_empty() => 0,
        _ => 1,
    }
}

/// What the program keeps while its collector can't be reached, shared by
/// every worker (area 16, "When the collector can't be reached"; chunk
/// O6): its folder on disk, or memory when the folder can't be used,
/// which is logged as `telemetry.unsent_in_memory`. `None` when it sends
/// no telemetry.
pub(crate) fn telemetry_unsent(
    deployable: &Deployable,
    program: &Program,
    values: &ConfigValues,
    log: &Log,
) -> Option<Arc<dyn Unsent + Send + Sync>> {
    let environment = |name: &str| std::env::var(name).ok();
    let (endpoint, headers) =
        jadpo_runtime::deployable::telemetry_destination(program, values, &environment)?;
    let base = environment(crate::unsent::FOLDER_VARIABLE);
    let folder = crate::unsent::folder(
        base.as_deref(),
        deployable.stamp.deployable,
        &endpoint,
        &headers,
    );
    match crate::unsent::OnDisk::at(&folder, crate::unsent::DISK_BOUND) {
        Ok(disk) => Some(Arc::new(disk)),
        Err(why) => {
            log.event(
                "telemetry.unsent_in_memory",
                [("message", Value::from(why))],
            );
            Some(Arc::new(InMemory::default()))
        }
    }
}

/// What a server's workers share.
struct Shared {
    /// Where what their telemetry can't send is kept.
    unsent: Option<Arc<dyn Unsent + Send + Sync>>,
    services: crate::services::Addresses,
    fabric: Option<Arc<crate::matter::MatterFabric>>,
    /// The database connections, of which each has its part.
    connections: Shares,
}

/// Each worker's handler: the program on the worker's thread with the
/// settings the start read, its drivers built there by the factory, served
/// through `Serving` on its `NativeHost`, and ticked by the server's own
/// timer when `timed`.
fn handlers(
    program: fn() -> Result<Program, Unreadable>,
    values: Arc<ConfigValues>,
    log: Log,
    timed: bool,
    shared: Shared,
) -> MakeHandler {
    // Whether each device's socket is open, which every worker's
    // `/health/ready` reads (chunk WS4).
    let sockets = Arc::new(jadpo_drivers::websocket::SocketStates::default());
    // And whether each MQTT broker's session is (chunk WS5).
    let brokers = Arc::new(jadpo_drivers::mqtt::BrokerStates::default());
    Arc::new(move |worker: &WorkerThread| -> Box<dyn Handler> {
        // The plan decoded once for the process, which `start` has
        // already done, so this can't fail here.
        let Ok(program) = program() else {
            return Box::new(Unstarted);
        };
        let program = program.with_config(&values);
        let drivers = match program.started() {
            Some(started) => Drivers::build(
                &program.runtime().connections,
                &started,
                &worker_supplies(shared.connections.share(worker.index()))
                    .with_sockets(Arc::clone(&sockets))
                    .with_brokers(Arc::clone(&brokers)),
            ),
            None => Drivers::default(),
        };
        let logged = Rc::new(Logged::new(log, drivers.unbuilt()));
        // Where its rate limits are counted: the store `rate_limits:`
        // names, shared with every other server (chunk Q8).
        let store = program
            .plan()
            .routes
            .and_then(|routes| routes.rate_limits.as_ref())
            .map(|store| store.connection.clone());
        // Its traces, metrics and logs, sent from this worker (chunk O1).
        let environment = |name: &str| std::env::var(name).ok();
        let telemetry = jadpo_runtime::deployable::telemetry(
            &program,
            &values,
            &environment,
            &log.stamp(),
            Rc::new(crate::fetch::NativeFetch::new()),
            shared
                .unsent
                .clone()
                .map(|unsent| Rc::new(unsent) as Rc<dyn Unsent>),
        );
        let program: Rc<dyn Executor> = Rc::new(program);
        let mut host = worker
            .host()
            .with_drivers(drivers)
            .with_log(log)
            .with_services(shared.services.clone())
            .counting_in(store.as_deref());
        if let Some(telemetry) = telemetry {
            host = host.with_telemetry(Rc::new(telemetry));
        }
        if let Some(fabric) = &shared.fabric {
            host = host.with_matter(fabric);
        }
        let handler = AppHandler::new(host, move || Rc::clone(&program)).observed_by(logged);
        Box::new(if timed { handler } else { handler.untimed() })
    })
}

/// Checks each store's migrations against the database, waiting for one
/// that can't be reached yet: the connections whose drivers weren't built,
/// for the start to report, or what stopped it.
fn check_stores(
    deployable: &Deployable,
    program: &Program,
    shares: &Shares,
    stop: &AtomicBool,
    log: &Log,
) -> Result<Vec<Unbuilt>, Vec<Value>> {
    let runtime = Runtime::new().map_err(|error| {
        vec![problem(
            "runtime",
            format!("Its runtime couldn't start: {error}."),
        )]
    })?;
    let drivers = match program.started() {
        Some(started) => Drivers::build(
            &program.runtime().connections,
            &started,
            &worker_supplies(shares.share(0)),
        ),
        None => Drivers::default(),
    };
    let mut problems = Vec::new();
    for store in deployable.stores {
        let database = drivers
            .database(store.name)
            .map(|database| database as &dyn Database);
        let mut wait = Duration::from_secs(1);
        let mut said = false;
        loop {
            let Some(compared) = unless_stopped(
                &runtime,
                stop,
                compare_store(database, drivers.unbuilt(), store, Then::Restart, false),
            ) else {
                return Ok(drivers.unbuilt().to_vec());
            };
            match compared {
                Compared::Current { .. } => break,
                Compared::Ahead(later) => {
                    ahead(log, store.name, &later);
                    break;
                }
                Compared::Refused(problem) => {
                    problems.push(problem);
                    break;
                }
                Compared::Unreachable => {
                    if !said {
                        waiting(log, store.name, Then::Restart);
                        said = true;
                    }
                    if waited(stop, wait) {
                        return Ok(drivers.unbuilt().to_vec());
                    }
                    wait = (wait * 2).min(MOST_WAIT);
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(drivers.unbuilt().to_vec())
    } else {
        Err(problems)
    }
}

/// Replays the erasure log before anything is served (area 15, "What erasure
/// doesn't rewrite"; chunk P4c), waiting for a store that can't be reached
/// yet as [`check_stores`] does. A stop that comes meanwhile ends it, for
/// the caller to see; a replay that can't finish stops the start, since a
/// restored backup would otherwise serve someone erased.
fn replay_erasures(
    program: &Program,
    shares: &Shares,
    stop: &AtomicBool,
    log: &Log,
) -> Result<(), Vec<Value>> {
    let logged = program
        .plan()
        .events()
        .is_some_and(|events| events.plan.erasure.log.is_some());
    if !logged {
        return Ok(());
    }
    let runtime = Runtime::new().map_err(|error| {
        vec![problem(
            "runtime",
            format!("Its runtime couldn't start: {error}."),
        )]
    })?;
    let drivers = match program.started() {
        Some(started) => Drivers::build(
            &program.runtime().connections,
            &started,
            &worker_supplies(shares.share(0)),
        ),
        None => Drivers::default(),
    };
    let host = NativeHost::new().with_drivers(drivers).with_log(*log);
    let mut wait = Duration::from_secs(1);
    let mut said = false;
    loop {
        let replay = jadpo_runtime::deployable::replay_erasures(&host, program.plan(), log);
        match unless_stopped(&runtime, stop, replay) {
            None | Some(Ok(())) => return Ok(()),
            Some(Err(stopped)) if stopped.waiting => {
                if !said {
                    waiting(log, &stopped.store, Then::Restart);
                    said = true;
                }
                if waited(stop, wait) {
                    return Ok(());
                }
                wait = (wait * 2).min(MOST_WAIT);
            }
            Some(Err(stopped)) => return Err(vec![replay_problem(&stopped)]),
        }
    }
}

/// Checks the field key it was given opens what each sealed field holds,
/// before anything is served (area 15, "What a restore needs"; chunk O5): a
/// restored backup sealed with a key it wasn't given stops the start.
fn check_field_keys(
    program: &Program,
    shares: &Shares,
    stop: &AtomicBool,
) -> Result<(), Vec<Value>> {
    let Some(started) = program.started() else {
        return Ok(());
    };
    if started.field_ring().is_none() || program.plan().reseals.is_empty() {
        return Ok(());
    }
    let runtime = Runtime::new().map_err(|error| {
        vec![problem(
            "runtime",
            format!("Its runtime couldn't start: {error}."),
        )]
    })?;
    let drivers = Drivers::build(
        &program.runtime().connections,
        &started,
        &worker_supplies(shares.share(0)),
    );
    let host = NativeHost::new().with_drivers(drivers);
    let checked = jadpo_runtime::deployable::check_field_keys(&host, program.plan(), &started);
    match unless_stopped(&runtime, stop, checked) {
        None | Some(Ok(())) => Ok(()),
        Some(Err(problem)) => Err(vec![problem]),
    }
}

/// `work` run to its end, or `None` once a stop has come: a database that
/// takes the connection and never answers holds no start or tick past
/// SIGTERM (chunk 8.4d).
fn unless_stopped<T>(
    runtime: &Runtime,
    stop: &AtomicBool,
    work: impl std::future::Future<Output = T>,
) -> Option<T> {
    runtime.block_on(unless(work, async {
        while !stop.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }))
}

/// Sleeps `wait`, a little at a time: whether a stop came meanwhile.
fn waited(stop: &AtomicBool, wait: Duration) -> bool {
    let step = Duration::from_millis(50);
    let mut slept = Duration::ZERO;
    while slept < wait {
        if stop.load(Ordering::SeqCst) {
            return true;
        }
        std::thread::sleep(step);
        slept += step;
    }
    stop.load(Ordering::SeqCst)
}

/// Where the deployable listens: `host` (every IPv4 interface when unset)
/// and `port` ([`DEFAULT_PORT`] when unset), as `HOST` and `PORT` give
/// them.
pub fn listen_address(host: Option<String>, port: Option<String>) -> Result<SocketAddr, String> {
    let host = host
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| "0.0.0.0".to_string());
    let port = match port.filter(|port| !port.is_empty()) {
        None => DEFAULT_PORT,
        Some(port) => port.parse::<u16>().map_err(|_| {
            "`PORT` isn't a port: it is a whole number from 0 to 65535.".to_string()
        })?,
    };
    // An IPv6 address is written in brackets beside a port.
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return Ok(SocketAddr::new(ip, port));
    }
    (host.as_str(), port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut found| found.next())
        .ok_or_else(|| format!("`HOST` names no address this machine can listen on: `{host}`."))
}

/// Writes `line` to standard output, at once.
fn standard_output(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// A worker whose program couldn't be made, which never happens once the
/// start has made it: it answers 503.
struct Unstarted;

impl Handler for Unstarted {
    fn handle(&self, _request: Request) -> LocalFuture<'_, Response> {
        Box::pin(async {
            Response {
                status: 503,
                ..Response::default()
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    /// A tick ends 0 only once it ran to its end and worked in every
    /// store: one that panicked or outlasted the drain gave nothing, and
    /// ends 1 as one that couldn't work in a store does (chunk 8.4b).
    #[test]
    fn a_tick_that_didnt_finish_ends_with_code_1() {
        let finished = Ticked::default();
        assert_eq!(tick_code(Some(&finished)), 0);
        let failed = Ticked {
            problems: vec![("main".to_string(), jadpo_runtime::StoreError::Unavailable)],
            ..Ticked::default()
        };
        assert_eq!(tick_code(Some(&failed)), 1);
        assert_eq!(tick_code(None), 1);
    }

    /// Work that never ends, as a database that never answers, gives way
    /// to a stop (chunk 8.4d); work that ends is its own answer.
    #[test]
    fn a_stop_ends_work_that_never_would() {
        let runtime = Runtime::new().expect("a runtime");
        let stop = Arc::new(AtomicBool::new(false));
        let setter = {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                stop.store(true, Ordering::SeqCst);
            })
        };
        let began = Instant::now();
        let never = unless_stopped(&runtime, &stop, std::future::pending::<()>());
        assert_eq!(never, None);
        assert!(began.elapsed() < Duration::from_secs(5));
        setter.join().expect("set");
        let unstopped = AtomicBool::new(false);
        assert_eq!(unless_stopped(&runtime, &unstopped, async { 7 }), Some(7));
    }

    #[test]
    fn its_one_argument_is_serve_or_tick() {
        let read = |arguments: &[&str]| {
            Command::read(
                &arguments
                    .iter()
                    .map(OsString::from)
                    .collect::<Vec<OsString>>(),
            )
        };
        assert_eq!(read(&[]), Some(Command::Serve));
        assert_eq!(read(&["serve"]), Some(Command::Serve));
        assert_eq!(read(&["tick"]), Some(Command::Tick));
        assert_eq!(read(&["ticks"]), None);
        assert_eq!(read(&["tick", "now"]), None);
        assert_eq!(read(&["--tick"]), None);
    }

    #[test]
    fn it_listens_where_host_and_port_say() {
        assert_eq!(
            listen_address(None, None),
            Ok("0.0.0.0:8080".parse().unwrap())
        );
        assert_eq!(
            listen_address(Some("127.0.0.1".into()), Some("0".into())),
            Ok("127.0.0.1:0".parse().unwrap())
        );
        assert_eq!(
            listen_address(Some("::1".into()), Some("9000".into())),
            Ok("[::1]:9000".parse().unwrap())
        );
        assert_eq!(
            listen_address(Some(String::new()), Some(String::new())),
            Ok("0.0.0.0:8080".parse().unwrap())
        );
        assert!(
            listen_address(None, Some("eighty".into()))
                .unwrap_err()
                .contains("`PORT` isn't a port")
        );
        assert!(listen_address(None, Some("70000".into())).is_err());
    }
}
