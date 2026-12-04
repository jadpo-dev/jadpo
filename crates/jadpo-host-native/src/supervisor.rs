//! A process supervising its services (area 11, "Services"; area 14, "A
//! native deployable"; chunk K11b): it starts each service a connection
//! runs, checks it, starts it again when it stops, unasked, or its health
//! check fails, and removes what it started when the process ends. `jadpo
//! dev` and a native deployable both supervise through it; `jadpo
//! services` reaches it through the process's control socket
//! ([`crate::control`]), never through the engine.
//!
//! A service is started again after a second, the wait doubling with each
//! stop to a minute, and back to a second once it has run a minute, so a
//! service that can't start doesn't keep the engine busy. The engine's own
//! restart policy is left `no`: the supervisor sees and counts every
//! restart, logs it under the app's name, and a stop an operator asked for
//! holds.
//!
//! A container the supervisor finds already running its image under the
//! service's name, as `docker compose up` with the file `jadpo build`
//! writes leaves one, is used as it is and supervised, and left running
//! when the process ends, since the supervisor didn't start it.
//!
//! When any service is granted hosts, the supervisor runs the app's egress
//! gateway too (chunk K11c, [`crate::services::GatewaySpec`]): started
//! before the first such service, so it can be handed the gateway's
//! address for its DNS, started again when it stops, and started afresh
//! when the services or their grants change. A service keeps the address
//! it was started with: if the gateway's changes, the granted names still
//! lead to it, as the engine's DNS gives them on the app's network, and
//! only other names, which fail anyway, go unanswered rather than refused.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use crate::services::{Addresses, Engine, EngineError, GatewaySpec, Line, NoEngine, ServiceSpec};

/// The first wait before a stopped service is started again.
const FIRST_WAIT: Duration = Duration::from_secs(1);
/// The longest wait.
const LONGEST_WAIT: Duration = Duration::from_secs(60);
/// How long a service must run before its wait goes back to the first.
const SETTLED: Duration = Duration::from_secs(60);

/// One service a connection runs.
#[derive(Clone, Debug)]
pub struct Wanted {
    pub connection: String,
    /// The package whose `runs:` it is, `AcmePdf.v1`.
    pub package: String,
    pub spec: ServiceSpec,
}

/// How a service stands, as `jadpo services` shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub connection: String,
    pub package: String,
    pub image: String,
    /// `running`, `starting`, `stopped`, `restarting`, `failed`, and in
    /// `jadpo dev` `waiting`, `no_engine` and `faked`.
    pub state: String,
    /// Its health check's last word, for an image with one.
    pub health: Option<String>,
    /// CPU as a percentage of one core.
    pub cpu_percent: Option<f64>,
    pub memory_bytes: Option<u64>,
    /// How many times it was started again since the process started it.
    pub restarts: u32,
    /// How long it has run, in seconds.
    pub uptime_s: Option<u64>,
    /// The address its connection is handed.
    pub address: Option<String>,
    /// What needs doing, when anything does.
    pub alert: Option<String>,
}

/// What the supervisor did, for the process to log.
#[derive(Clone, Debug)]
pub enum Event<'a> {
    Started {
        connection: &'a str,
        address: &'a str,
        /// Found already running, rather than started.
        adopted: bool,
    },
    Restarted {
        connection: &'a str,
        restarts: u32,
        /// How it ended, when it stopped by itself.
        exit_code: Option<i64>,
        /// Why: `exited`, `unhealthy`, `removed` or `asked`.
        why: &'a str,
    },
    Failed {
        connection: &'a str,
        message: &'a str,
    },
    Stopped {
        connection: &'a str,
    },
    Output {
        connection: &'a str,
        line: Line<'a>,
    },
    /// The egress gateway started, passing `hosts` through.
    GatewayStarted {
        address: &'a str,
        hosts: &'a [String],
        /// Found already running, rather than started.
        adopted: bool,
    },
    /// The gateway couldn't start: the services granted hosts reach none
    /// of them while it keeps trying.
    GatewayFailed {
        message: &'a str,
    },
}

/// How a supervisor works.
#[derive(Clone, Debug)]
pub struct Options {
    /// How often each service is checked.
    pub poll: Duration,
    /// Whether each service's output is handed on as [`Event::Output`].
    pub relay: bool,
    /// The egress gateway's image ([`crate::services::gateway_image`]).
    pub gateway_image: String,
}

/// What a command to one service can't do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// `unknown_service`, `engine` or `development_only`.
    pub code: String,
    pub message: String,
}

impl Refusal {
    pub fn new(code: &str, message: impl Into<String>) -> Refusal {
        Refusal {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Running,
    /// It should run and doesn't: not started yet, stopped by itself, or
    /// failed to start.
    Down,
    /// An operator stopped it.
    Stopped,
}

struct Held {
    wanted: Wanted,
    state: State,
    /// Whether this supervisor started its container.
    owned: bool,
    /// Whether it ever ran, so starting it again is a restart.
    ran: bool,
    restarts: u32,
    wait: Duration,
    next_try: Instant,
    up_since: Option<Instant>,
    alert: Option<String>,
    /// How it last ended by itself.
    exit_code: Option<i64>,
    why: &'static str,
    relaying: bool,
}

type Events = Box<dyn Fn(Event<'_>) + Send + Sync>;
type Finder = Box<dyn Fn() -> Result<Engine, NoEngine> + Send + Sync>;

/// The egress gateway, as the supervisor last left it.
struct Gateway {
    /// What runs, once it does.
    running: Option<GatewaySpec>,
    /// Its address on the app's network while it runs.
    address: Option<String>,
    /// Whether this supervisor started it.
    owned: bool,
    /// Whether this supervisor made its network.
    egress_made: Option<String>,
    /// Why it isn't running, while it should be.
    alert: Option<String>,
    wait: Duration,
    next_try: Instant,
}

struct Shared {
    find: Finder,
    engine: Mutex<Option<Engine>>,
    network: String,
    network_labels: BTreeMap<String, String>,
    network_made: AtomicBool,
    addresses: Addresses,
    held: Mutex<BTreeMap<String, Held>>,
    /// Held while a service is started, stopped or removed, so two never
    /// overlap.
    ops: Mutex<()>,
    events: Events,
    stopping: AtomicBool,
    options: Options,
    gateway: Mutex<Gateway>,
}

/// The services of one process: see the module.
pub struct Supervisor {
    shared: Arc<Shared>,
    watcher: Mutex<Option<JoinHandle<()>>>,
}

impl std::fmt::Debug for Supervisor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Supervisor")
            .field("network", &self.shared.network)
            .finish_non_exhaustive()
    }
}

impl Supervisor {
    /// A supervisor whose services are on `network`, finding the engine
    /// with `find` when it first needs one and again until one answers;
    /// it hands each connection its address through `addresses` and says
    /// what it did through `events`.
    pub fn new(
        find: impl Fn() -> Result<Engine, NoEngine> + Send + Sync + 'static,
        network: &str,
        network_labels: BTreeMap<String, String>,
        addresses: Addresses,
        options: Options,
        events: impl Fn(Event<'_>) + Send + Sync + 'static,
    ) -> Supervisor {
        let shared = Arc::new(Shared {
            find: Box::new(find),
            engine: Mutex::new(None),
            network: network.to_string(),
            network_labels,
            network_made: AtomicBool::new(false),
            addresses,
            held: Mutex::new(BTreeMap::new()),
            ops: Mutex::new(()),
            events: Box::new(events),
            stopping: AtomicBool::new(false),
            options,
            gateway: Mutex::new(Gateway {
                running: None,
                address: None,
                owned: false,
                egress_made: None,
                alert: None,
                wait: FIRST_WAIT,
                next_try: Instant::now(),
            }),
        });
        let watched = Arc::clone(&shared);
        let watcher = std::thread::Builder::new()
            .name("jadpo-services".to_string())
            .spawn(move || watch(&watched))
            .ok();
        Supervisor {
            shared,
            watcher: Mutex::new(watcher),
        }
    }

    /// Supervises `wanted`, starting it now: its address, or why it isn't
    /// running yet, which the supervisor keeps trying.
    pub fn want(&self, wanted: Wanted) -> Result<String, Refusal> {
        self.want_all(vec![wanted])
            .pop()
            .unwrap_or_else(|| Err(Refusal::new("engine", "nothing was asked for")))
    }

    /// Supervises each of `wanted`, starting them now, in order: each
    /// one's address or why it isn't running yet. All are known before the
    /// first starts, so the gateway starts once with every grant.
    pub fn want_all(&self, wanted: Vec<Wanted>) -> Vec<Result<String, Refusal>> {
        let connections: Vec<String> = wanted.iter().map(|want| want.connection.clone()).collect();
        {
            let _op = lock(&self.shared.ops);
            for wanted in wanted {
                self.insert(wanted);
            }
            for connection in &connections {
                self.shared.bring_up(connection, true);
            }
        }
        connections
            .iter()
            .map(|connection| {
                self.shared.relay(connection);
                self.started(connection)
            })
            .collect()
    }

    fn insert(&self, wanted: Wanted) {
        lock(&self.shared.held).insert(
            wanted.connection.clone(),
            Held {
                wanted,
                state: State::Down,
                owned: false,
                ran: false,
                restarts: 0,
                wait: FIRST_WAIT,
                next_try: Instant::now(),
                up_since: None,
                alert: None,
                exit_code: None,
                why: "exited",
                relaying: false,
            },
        );
    }

    /// `connection`'s address once it was asked to start, or why it isn't
    /// running.
    fn started(&self, connection: &str) -> Result<String, Refusal> {
        let held = lock(&self.shared.held);
        match held.get(connection) {
            Some(held) if held.state == State::Running => {
                Ok(self.shared.addresses.get(connection).unwrap_or_default())
            }
            Some(held) => Err(Refusal::new(
                if self.shared.engine().is_err() {
                    "no_engine"
                } else {
                    "engine"
                },
                held.alert.clone().unwrap_or_default(),
            )),
            None => Err(Refusal::new("engine", "it was removed as it started")),
        }
    }

    /// What `connection`'s service runs, while it is supervised.
    pub fn wanted(&self, connection: &str) -> Option<Wanted> {
        lock(&self.shared.held)
            .get(connection)
            .map(|held| held.wanted.clone())
    }

    /// The connections supervised.
    pub fn connections(&self) -> Vec<String> {
        lock(&self.shared.held).keys().cloned().collect()
    }

    /// Stops supervising `connection`'s service, removing it when this
    /// supervisor started it.
    pub fn forget(&self, connection: &str) {
        let _op = lock(&self.shared.ops);
        self.shared.addresses.remove(connection);
        let Some(held) = lock(&self.shared.held).remove(connection) else {
            return;
        };
        if held.owned
            && let Ok(engine) = self.shared.engine()
        {
            let _ = engine.remove(&held.wanted.spec.name);
        }
    }

    /// Stops `connection`'s service until it is started again: its calls
    /// answer as a provider that is down meanwhile.
    pub fn stop(&self, connection: &str) -> Result<Status, Refusal> {
        {
            let _op = lock(&self.shared.ops);
            let (name, owned) = self.shared.named(connection)?;
            self.shared.addresses.remove(connection);
            if let Ok(engine) = self.shared.engine() {
                let done = if owned {
                    engine.remove(&name)
                } else {
                    engine.stop(&name)
                };
                done.map_err(|error| Refusal::new("engine", error.to_string()))?;
            }
            if let Some(held) = lock(&self.shared.held).get_mut(connection) {
                held.state = State::Stopped;
                held.up_since = None;
                held.alert = None;
            }
            (self.shared.events)(Event::Stopped { connection });
        }
        self.status(connection)
    }

    /// Starts `connection`'s service when it isn't running.
    pub fn start(&self, connection: &str) -> Result<Status, Refusal> {
        {
            let _op = lock(&self.shared.ops);
            self.shared.named(connection)?;
            let running = lock(&self.shared.held)
                .get(connection)
                .is_some_and(|held| held.state == State::Running);
            if !running {
                // Started again after a stop asked for, which isn't a
                // restart.
                if let Some(held) = lock(&self.shared.held).get_mut(connection) {
                    let stopped = held.state == State::Stopped;
                    held.state = State::Down;
                    held.wait = FIRST_WAIT;
                    held.why = "asked";
                    held.exit_code = None;
                    if stopped {
                        held.ran = false;
                    }
                }
                self.shared.bring_up(connection, true);
            }
        }
        self.shared.relay(connection);
        self.status(connection)
    }

    /// Starts `connection`'s service afresh, whatever it is doing.
    pub fn restart(&self, connection: &str) -> Result<Status, Refusal> {
        {
            let _op = lock(&self.shared.ops);
            let (name, _) = self.shared.named(connection)?;
            self.shared.addresses.remove(connection);
            if let Ok(engine) = self.shared.engine() {
                engine
                    .remove(&name)
                    .map_err(|error| Refusal::new("engine", error.to_string()))?;
            }
            if let Some(held) = lock(&self.shared.held).get_mut(connection) {
                held.state = State::Down;
                held.owned = false;
                held.ran = true;
                held.wait = FIRST_WAIT;
                held.why = "asked";
                held.exit_code = None;
            }
            // Never the container just removed: start one afresh.
            self.shared.bring_up(connection, false);
        }
        self.shared.relay(connection);
        self.status(connection)
    }

    /// How each service stands, in order of connection, with its health,
    /// CPU, memory and uptime as the engine says them now.
    pub fn statuses(&self) -> Vec<Status> {
        self.connections()
            .iter()
            .filter_map(|connection| self.status(connection).ok())
            .collect()
    }

    /// How `connection`'s service stands, with its health, CPU, memory
    /// and uptime as the engine says them now.
    pub fn status(&self, connection: &str) -> Result<Status, Refusal> {
        let mut status = self.brief(connection)?;
        let name = lock(&self.shared.held)
            .get(connection)
            .map(|held| held.wanted.spec.name.clone())
            .unwrap_or_default();
        if status.state == "running"
            && let Ok(engine) = self.shared.engine()
        {
            if let Ok(Some(inspected)) = engine.inspect(&name) {
                status.health = inspected.health.clone();
                status.uptime_s = inspected
                    .started_at
                    .as_deref()
                    .and_then(crate::services::seconds)
                    .and_then(|started| {
                        let now = SystemTime::now()
                            .duration_since(SystemTime::UNIX_EPOCH)
                            .ok()?
                            .as_secs_f64();
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        Some((now - started).max(0.0) as u64)
                    });
            }
            if let Ok((cpu, memory)) = engine.stats(&name) {
                status.cpu_percent = cpu;
                status.memory_bytes = memory;
            }
        }
        Ok(status)
    }

    /// How `connection`'s service stands as the supervisor last saw it,
    /// asking the engine nothing.
    pub fn brief(&self, connection: &str) -> Result<Status, Refusal> {
        let (wanted, state, restarts, ran, mut alert) = {
            let held = lock(&self.shared.held);
            let Some(held) = held.get(connection) else {
                let known: Vec<String> = held.keys().cloned().collect();
                return Err(unknown(connection, &known));
            };
            (
                held.wanted.clone(),
                held.state,
                held.restarts,
                held.ran,
                held.alert.clone(),
            )
        };
        // Running, but reaching none of its hosts while the gateway is
        // down.
        if state == State::Running
            && alert.is_none()
            && !wanted.spec.outbound.is_empty()
            && let Some(why) = lock(&self.shared.gateway).alert.clone()
        {
            let hosts: Vec<String> = wanted
                .spec
                .outbound
                .iter()
                .map(|host| format!("`{host}`"))
                .collect();
            alert = Some(format!(
                "`{connection}`'s service can't reach {}: {why}",
                listed(&hosts)
            ));
        }
        Ok(Status {
            connection: connection.to_string(),
            package: wanted.package.clone(),
            image: wanted.spec.image.clone(),
            state: match state {
                State::Running => "running",
                State::Stopped => "stopped",
                State::Down if alert.is_some() => "failed",
                State::Down if ran => "restarting",
                State::Down => "starting",
            }
            .to_string(),
            restarts,
            address: self.shared.addresses.get(connection),
            alert,
            ..Status::default()
        })
    }

    /// Reads what `connection`'s service wrote, as [`Engine::logs`] does.
    pub fn logs(
        &self,
        connection: &str,
        since: Option<f64>,
        follow: bool,
        line: &mut dyn FnMut(Option<Line<'_>>) -> bool,
    ) -> Result<(), Refusal> {
        let (name, _) = self.shared.named(connection)?;
        let engine = self
            .shared
            .engine()
            .map_err(|missing| Refusal::new("no_engine", no_engine(&missing)))?;
        engine
            .logs(&name, since, follow, line)
            .map_err(|error| Refusal::new("engine", error.to_string()))
    }

    /// `connection`'s container and where its engine is, for a shell in
    /// it.
    pub fn container(&self, connection: &str) -> Result<(String, String), Refusal> {
        let (name, _) = self.shared.named(connection)?;
        let engine = self
            .shared
            .engine()
            .map_err(|missing| Refusal::new("no_engine", no_engine(&missing)))?;
        Ok((name, engine.at))
    }

    /// Stops supervising: removes each service this supervisor started,
    /// and its network, and leaves those it found running.
    pub fn shutdown(&self) {
        self.shared.stopping.store(true, Ordering::SeqCst);
        if let Some(watcher) = lock(&self.watcher).take() {
            let _ = watcher.join();
        }
        let _op = lock(&self.shared.ops);
        let held: Vec<(String, String, bool)> = lock(&self.shared.held)
            .iter()
            .map(|(connection, held)| {
                (
                    connection.clone(),
                    held.wanted.spec.name.clone(),
                    held.owned,
                )
            })
            .collect();
        let engine = lock(&self.shared.engine).clone();
        for (connection, name, owned) in &held {
            self.shared.addresses.remove(connection);
            if *owned && let Some(engine) = &engine {
                let _ = engine.remove(name);
            }
        }
        lock(&self.shared.held).clear();
        if let Some(engine) = &engine {
            let mut gateway = lock(&self.shared.gateway);
            if let Some(running) = gateway.running.take()
                && gateway.owned
            {
                let _ = engine.remove_gateway(&running);
            }
            if let Some(egress) = gateway.egress_made.take() {
                let _ = engine.remove_network(&egress);
            }
        }
        if self.shared.network_made.load(Ordering::SeqCst)
            && let Some(engine) = &engine
        {
            let _ = engine.remove_network(&self.shared.network);
        }
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Shared {
    /// The engine, found once one answers.
    fn engine(&self) -> Result<Engine, NoEngine> {
        let mut engine = lock(&self.engine);
        if let Some(found) = engine.as_ref() {
            return Ok(found.clone());
        }
        let found = (self.find)()?;
        *engine = Some(found.clone());
        Ok(found)
    }

    /// `connection`'s container's name and whether this supervisor
    /// started it.
    fn named(&self, connection: &str) -> Result<(String, bool), Refusal> {
        let held = lock(&self.held);
        match held.get(connection) {
            Some(held) => Ok((held.wanted.spec.name.clone(), held.owned)),
            None => Err(unknown(
                connection,
                &held.keys().cloned().collect::<Vec<_>>(),
            )),
        }
    }

    /// Starts `connection`'s service, `adopt` to use a container already
    /// running its image under its name. Called holding `ops`.
    fn bring_up(&self, connection: &str, adopt: bool) {
        let Some(wanted) = lock(&self.held)
            .get(connection)
            .map(|held| held.wanted.clone())
        else {
            return;
        };
        let started = self
            .engine()
            .map_err(|missing| no_engine(&missing))
            .and_then(|engine| {
                let failed =
                    |error: EngineError| format!("`{connection}`'s service didn't start: {error}");
                if engine
                    .ensure_network(&self.network, &self.network_labels)
                    .map_err(failed)?
                {
                    self.network_made.store(true, Ordering::SeqCst);
                }
                if adopt && let Some(address) = engine.running(&wanted.spec).map_err(failed)? {
                    return Ok((address, false));
                }
                // Its DNS is the gateway's, once the gateway runs; until
                // then it reaches none of its hosts, and says so.
                let dns = if wanted.spec.outbound.is_empty() {
                    None
                } else {
                    self.gateway_up(&engine, true)
                };
                engine.ensure_image(&wanted.spec.image).map_err(failed)?;
                engine
                    .run(&wanted.spec, dns.as_deref())
                    .map(|address| (address, true))
                    .map_err(failed)
            });
        let mut held = lock(&self.held);
        let Some(entry) = held.get_mut(connection) else {
            return;
        };
        match started {
            Ok((address, owned)) => {
                self.addresses.set(connection, &address);
                let again = entry.ran;
                entry.state = State::Running;
                entry.owned = owned;
                entry.ran = true;
                entry.up_since = Some(Instant::now());
                entry.alert = None;
                if again {
                    entry.restarts += 1;
                    let (restarts, exit_code, why) = (entry.restarts, entry.exit_code, entry.why);
                    drop(held);
                    (self.events)(Event::Restarted {
                        connection,
                        restarts,
                        exit_code,
                        why,
                    });
                } else {
                    drop(held);
                    (self.events)(Event::Started {
                        connection,
                        address: &address,
                        adopted: !owned,
                    });
                }
            }
            Err(message) => {
                entry.state = State::Down;
                entry.next_try = Instant::now() + entry.wait;
                entry.wait = (entry.wait * 2).min(LONGEST_WAIT);
                let said = entry.alert.as_deref() == Some(message.as_str());
                entry.alert = Some(message.clone());
                drop(held);
                if !said {
                    (self.events)(Event::Failed {
                        connection,
                        message: &message,
                    });
                }
            }
        }
    }

    /// The gateway the services held now need: one granting each its
    /// hosts, or none when no service is granted any.
    fn gateway_wanted(&self) -> Option<GatewaySpec> {
        let grants: BTreeMap<String, Vec<String>> = lock(&self.held)
            .values()
            .filter(|held| !held.wanted.spec.outbound.is_empty())
            .map(|held| {
                (
                    held.wanted.spec.name.clone(),
                    held.wanted.spec.outbound.clone(),
                )
            })
            .collect();
        (!grants.is_empty()).then(|| GatewaySpec {
            image: self.options.gateway_image.clone(),
            network: self.network.clone(),
            labels: self.network_labels.clone(),
            grants,
        })
    }

    /// Keeps the gateway in step with the services: started when one is
    /// granted hosts, started afresh when the grants change or it stopped,
    /// removed when none is. Its address while it runs. `now` tries again
    /// at once rather than when its wait is over. Called holding `ops`.
    fn gateway_up(&self, engine: &Engine, now: bool) -> Option<String> {
        let wanted = self.gateway_wanted();
        let mut gateway = lock(&self.gateway);
        let Some(wanted) = wanted else {
            if let Some(running) = gateway.running.take()
                && gateway.owned
            {
                let _ = engine.remove_gateway(&running);
            }
            gateway.address = None;
            gateway.alert = None;
            return None;
        };
        if gateway.running.as_ref() == Some(&wanted) {
            match engine.gateway_running(&wanted) {
                Ok(Some(address)) => {
                    gateway.address = Some(address.clone());
                    return Some(address);
                }
                // An engine that doesn't answer for a moment isn't a
                // gateway that stopped.
                Err(_) => return gateway.address.clone(),
                Ok(None) => {}
            }
        }
        if !now && Instant::now() < gateway.next_try {
            return None;
        }
        let started = (|| {
            if engine.ensure_egress_network(&wanted.egress(), &wanted.labels)? {
                gateway.egress_made = Some(wanted.egress());
            }
            if gateway.running.is_none()
                && let Some(address) = engine.gateway_running(&wanted)?
            {
                return Ok((address, false));
            }
            if let Some(running) = gateway.running.take()
                && gateway.owned
            {
                engine.remove_gateway(&running)?;
            }
            engine.ensure_gateway_image(&wanted.image)?;
            engine.run_gateway(&wanted).map(|address| (address, true))
        })();
        match started {
            Ok((address, owned)) => {
                gateway.running = Some(wanted.clone());
                gateway.address = Some(address.clone());
                gateway.owned = owned;
                gateway.alert = None;
                gateway.wait = FIRST_WAIT;
                drop(gateway);
                (self.events)(Event::GatewayStarted {
                    address: &address,
                    hosts: &wanted.hosts(),
                    adopted: !owned,
                });
                Some(address)
            }
            Err(error) => {
                let message = format!("its gateway didn't start: {error}");
                // Nothing half started is left behind.
                let _ = engine.remove_gateway(&wanted);
                gateway.running = None;
                gateway.address = None;
                gateway.next_try = Instant::now() + gateway.wait;
                gateway.wait = (gateway.wait * 2).min(LONGEST_WAIT);
                let said = gateway.alert.as_deref() == Some(message.as_str());
                gateway.alert = Some(message.clone());
                drop(gateway);
                if !said {
                    (self.events)(Event::GatewayFailed { message: &message });
                }
                None
            }
        }
    }

    /// One pass over the services: each running one checked, each that
    /// should run and doesn't started again once its wait is over.
    fn check(self: &Arc<Self>) {
        {
            let _op = lock(&self.ops);
            if let Ok(engine) = self.engine() {
                self.gateway_up(&engine, false);
            }
        }
        let connections: Vec<String> = lock(&self.held).keys().cloned().collect();
        for connection in connections {
            if self.stopping.load(Ordering::SeqCst) {
                return;
            }
            let op = lock(&self.ops);
            let Some((state, name, next_try, up_since)) =
                lock(&self.held).get(&connection).map(|held| {
                    (
                        held.state,
                        held.wanted.spec.name.clone(),
                        held.next_try,
                        held.up_since,
                    )
                })
            else {
                continue;
            };
            match state {
                State::Stopped => {}
                State::Running => {
                    let Ok(engine) = self.engine() else { continue };
                    // An engine that doesn't answer for a moment isn't a
                    // service that stopped.
                    let Ok(inspected) = engine.inspect(&name) else {
                        continue;
                    };
                    let down = match &inspected {
                        None => Some((None, "removed")),
                        Some(inspected) if !inspected.running => {
                            Some((inspected.exit_code, "exited"))
                        }
                        Some(inspected) if inspected.health.as_deref() == Some("unhealthy") => {
                            Some((None, "unhealthy"))
                        }
                        Some(_) => None,
                    };
                    let mut held = lock(&self.held);
                    let Some(entry) = held.get_mut(&connection) else {
                        continue;
                    };
                    match down {
                        None => {
                            if up_since.is_some_and(|since| since.elapsed() >= SETTLED) {
                                entry.wait = FIRST_WAIT;
                            }
                        }
                        Some((exit_code, why)) => {
                            self.addresses.remove(&connection);
                            entry.state = State::Down;
                            entry.up_since = None;
                            entry.exit_code = exit_code;
                            entry.why = why;
                            entry.next_try = Instant::now() + entry.wait;
                            entry.wait = (entry.wait * 2).min(LONGEST_WAIT);
                        }
                    }
                }
                State::Down => {
                    if Instant::now() >= next_try {
                        // Afresh: what stopped is removed first, so it
                        // starts from its image.
                        self.bring_up(&connection, false);
                        drop(op);
                        self.relay(&connection);
                    }
                }
            }
        }
    }

    /// Hands on `connection`'s output as it comes, from a thread of its
    /// own, while the supervisor relays and the service is supervised.
    fn relay(self: &Arc<Self>, connection: &str) {
        if !self.options.relay {
            return;
        }
        {
            let mut held = lock(&self.held);
            match held.get_mut(connection) {
                Some(entry) if !entry.relaying && entry.state == State::Running => {
                    entry.relaying = true;
                }
                _ => return,
            }
        }
        let shared = Arc::clone(self);
        let connection = connection.to_string();
        let _ = std::thread::Builder::new()
            .name(format!("jadpo-service-{connection}"))
            .spawn(move || shared.relaying(&connection));
    }

    fn relaying(&self, connection: &str) {
        let mut last: Option<f64> = None;
        loop {
            if self.stopping.load(Ordering::SeqCst) {
                break;
            }
            let Some((name, state)) = lock(&self.held)
                .get(connection)
                .map(|held| (held.wanted.spec.name.clone(), held.state))
            else {
                break;
            };
            if state == State::Running
                && let Ok(engine) = self.engine()
            {
                // From when it last started, the first time, so nothing it
                // said before the relay began is lost.
                let since = last.or_else(|| {
                    engine
                        .inspect(&name)
                        .ok()
                        .flatten()
                        .and_then(|inspected| inspected.started_at)
                        .as_deref()
                        .and_then(crate::services::seconds)
                });
                let _ = engine.logs(&name, since, true, &mut |line| {
                    if self.stopping.load(Ordering::SeqCst) {
                        return false;
                    }
                    let Some(line) = line else {
                        return lock(&self.held).contains_key(connection);
                    };
                    if let (Some(at), Some(before)) = (line.at, last)
                        && at <= before
                    {
                        return true;
                    }
                    if line.at.is_some() {
                        last = line.at;
                    }
                    (self.events)(Event::Output { connection, line });
                    true
                });
            }
            std::thread::sleep(self.options.poll);
        }
        if let Some(held) = lock(&self.held).get_mut(connection) {
            held.relaying = false;
        }
    }
}

fn watch(shared: &Arc<Shared>) {
    while !shared.stopping.load(Ordering::SeqCst) {
        let until = Instant::now() + shared.options.poll;
        while Instant::now() < until {
            if shared.stopping.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        shared.check();
    }
}

/// What no engine answering means, and how to get one.
pub fn no_engine(missing: &NoEngine) -> String {
    format!(
        "no container engine answers at {}: install and start Docker or Podman",
        missing.looked
    )
}

fn unknown(connection: &str, known: &[String]) -> Refusal {
    Refusal::new(
        "unknown_service",
        match known {
            [] => format!("There is no service `{connection}`: the app runs none"),
            _ => format!(
                "There is no service `{connection}`: the app runs {}",
                known
                    .iter()
                    .map(|name| format!("`{name}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        },
    )
}

/// `items` as a sentence's list: `a`, `a and b`, `a, b and c`.
fn listed(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// A lock, even one a panicking thread left.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
