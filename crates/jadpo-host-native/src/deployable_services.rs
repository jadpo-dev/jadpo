//! A native deployable's services (area 11, "Services"; area 14, "A native
//! deployable"; chunk K11b): each connection its program reaches to a
//! package with `runs:` is started through the machine's container engine
//! before the deployable listens, supervised while it serves
//! ([`crate::supervisor`]) and removed once it has stopped serving.
//!
//! The services are on a network of the deployable's own,
//! `jadpo-<app>-<deployable>`, each container named `jadpo-<app>-
//! <deployable>-<connection>`, as the Compose file `jadpo build` writes
//! names them, so a service `docker compose up` started is used as it is.
//! What the supervisor does is logged as `service.started`,
//! `service.restarted`, `service.failed` and `service.stopped`, and each
//! line a service writes as `service.output` under its connection's name;
//! all of them join the app's OpenTelemetry logs when it sends them.
//! `jadpo services --deployable <name>` reaches it through its control
//! socket ([`crate::control`]); `shell` is refused, being for development
//! only.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use jadpo_runtime::compiled::Program;
use jadpo_runtime::config::ConfigValues;
use jadpo_runtime::deployable::{Deployable, Log};
use serde_json::{Map, Value};

use crate::control::{Control, Controlled};
use crate::services::{Addresses, Line, ServiceSpec};
use crate::supervisor::{Event, Options, Refusal, Status, Supervisor, Wanted};

/// How often a deployable checks each service.
const POLL: Duration = Duration::from_secs(1);

/// A log event for the OpenTelemetry thread: when, its name and fields.
type Logged = (i64, String, Map<String, Value>);

/// The services a deployable runs, removed when dropped.
pub struct Services {
    addresses: Addresses,
    supervisor: Option<Arc<Supervisor>>,
    control: Option<Control>,
    /// The services it started as it started, for `runtime.started`.
    started: Value,
    telemetry: Option<(Sender<Logged>, JoinHandle<()>)>,
}

impl Services {
    /// The addresses each worker's host hands the connections.
    pub fn addresses(&self) -> Addresses {
        self.addresses.clone()
    }

    /// Each service as the start left it, for `runtime.started`.
    pub fn started(&self) -> Value {
        self.started.clone()
    }
}

impl Drop for Services {
    fn drop(&mut self) {
        self.control.take();
        if let Some(supervisor) = self.supervisor.take() {
            supervisor.shutdown();
        }
        if let Some((sender, thread)) = self.telemetry.take() {
            drop(sender);
            let _ = thread.join();
        }
    }
}

/// Starts `program`'s services, as `deployable` names them, logging to
/// `log`; none when it reaches no package with `runs:`.
pub fn start(
    deployable: &Deployable,
    program: &Program,
    values: &Arc<ConfigValues>,
    log: Log,
) -> Services {
    let mut services = Services {
        addresses: Addresses::default(),
        supervisor: None,
        control: None,
        started: Value::Array(Vec::new()),
        telemetry: None,
    };
    let network = format!("jadpo-{}", deployable.qualified);
    let wanted: Vec<Wanted> = jadpo_std::connections::packages(&program.runtime().connections)
        .filter_map(|(_, connection, plan)| {
            let service = plan.service.as_ref()?;
            Some(Wanted {
                connection: connection.to_string(),
                package: plan.package.clone(),
                spec: ServiceSpec {
                    name: format!("{network}-{connection}"),
                    image: service.image.clone(),
                    port: service.port,
                    network: network.clone(),
                    alias: connection.to_string(),
                    labels: BTreeMap::from([
                        (
                            "dev.jadpo.deployable".to_string(),
                            deployable.qualified.to_string(),
                        ),
                        ("dev.jadpo.connection".to_string(), connection.to_string()),
                    ]),
                    outbound: service.outbound.clone(),
                },
            })
        })
        .collect();
    if wanted.is_empty() {
        return services;
    }
    let telemetry = telemetry(deployable, values, log);
    let sending: Option<Mutex<Sender<Logged>>> = telemetry
        .as_ref()
        .map(|(sender, _)| Mutex::new(sender.clone()));
    services.telemetry = telemetry;
    let events = move |event: Event<'_>| {
        let (name, fields) = logged(&event);
        log.event_of(name, fields.clone());
        if let Some(sending) = &sending
            && let Ok(sender) = sending.lock()
        {
            let _ = sender.send((now_ms(), name.to_string(), fields));
        }
    };
    let supervisor = Arc::new(Supervisor::new(
        || crate::services::find(&|name| std::env::var(name).ok()),
        &network,
        BTreeMap::from([(
            "dev.jadpo.deployable".to_string(),
            deployable.qualified.to_string(),
        )]),
        services.addresses.clone(),
        Options {
            poll: POLL,
            relay: true,
            gateway_image: crate::services::gateway_image(&|name| std::env::var(name).ok()),
        },
        events,
    ));
    let mut started = Vec::new();
    let described: Vec<(String, String)> = wanted
        .iter()
        .map(|want| (want.connection.clone(), want.spec.image.clone()))
        .collect();
    let answers = supervisor.want_all(wanted);
    for ((connection, image), answer) in described.into_iter().zip(answers) {
        let (state, address) = match answer {
            Ok(address) => ("running", Value::from(address)),
            Err(_) => ("failed", Value::Null),
        };
        let mut entry = Map::new();
        entry.insert("service".to_string(), Value::from(connection));
        entry.insert("image".to_string(), Value::from(image));
        entry.insert("state".to_string(), Value::from(state));
        entry.insert("address".to_string(), address);
        started.push(Value::Object(entry));
    }
    services.started = Value::Array(started);
    let folder = crate::control::folder(&|name| std::env::var(name).ok());
    let socket = crate::control::socket(&folder, &network);
    let controlled: Arc<dyn Controlled> = Arc::new(Deployed(Arc::clone(&supervisor)));
    match Control::open(&socket, controlled) {
        Ok(control) => services.control = Some(control),
        Err(message) => log.event(
            "services.control_failed",
            [(
                "message",
                Value::from(format!("`jadpo services` can't reach it: {message}")),
            )],
        ),
    }
    services.supervisor = Some(supervisor);
    services
}

/// A deployable's services as its control socket answers for them.
struct Deployed(Arc<Supervisor>);

impl Controlled for Deployed {
    fn list(&self) -> Vec<Status> {
        self.0.statuses()
    }

    fn act(&self, act: &str, service: &str) -> Result<Status, Refusal> {
        match act {
            "start" => self.0.start(service),
            "stop" => self.0.stop(service),
            _ => self.0.restart(service),
        }
    }

    fn logs(
        &self,
        service: &str,
        since: Option<f64>,
        follow: bool,
        line: &mut dyn FnMut(Option<Line<'_>>) -> bool,
    ) -> Result<(), Refusal> {
        self.0.logs(service, since, follow, line)
    }

    fn shell(&self, service: &str) -> Result<(String, String), Refusal> {
        self.0.brief(service)?;
        Err(Refusal::new(
            "development_only",
            "A shell in a service is for development only: in production a service is run as its image was published, and a change made inside it would be lost on its next restart",
        ))
    }
}

/// The log event for what the supervisor did: its name and fields.
fn logged(event: &Event<'_>) -> (&'static str, Map<String, Value>) {
    let mut fields = Map::new();
    let name = match event {
        Event::Started {
            connection,
            address,
            adopted,
        } => {
            fields.insert("service".to_string(), Value::from(*connection));
            fields.insert("address".to_string(), Value::from(*address));
            fields.insert("adopted".to_string(), Value::from(*adopted));
            "service.started"
        }
        Event::Restarted {
            connection,
            restarts,
            exit_code,
            why,
        } => {
            fields.insert("service".to_string(), Value::from(*connection));
            fields.insert("restarts".to_string(), Value::from(*restarts));
            fields.insert(
                "exit_code".to_string(),
                exit_code.map_or(Value::Null, Value::from),
            );
            fields.insert("why".to_string(), Value::from(*why));
            "service.restarted"
        }
        Event::Failed {
            connection,
            message,
        } => {
            fields.insert("service".to_string(), Value::from(*connection));
            fields.insert("message".to_string(), Value::from(*message));
            "service.failed"
        }
        Event::Stopped { connection } => {
            fields.insert("service".to_string(), Value::from(*connection));
            "service.stopped"
        }
        Event::Output { connection, line } => {
            fields.insert("service".to_string(), Value::from(*connection));
            fields.insert("stream".to_string(), Value::from(line.output.word()));
            fields.insert("line".to_string(), Value::from(line.text));
            "service.output"
        }
        Event::GatewayStarted {
            address,
            hosts,
            adopted,
        } => {
            fields.insert("address".to_string(), Value::from(*address));
            fields.insert("hosts".to_string(), Value::from(hosts.to_vec()));
            fields.insert("adopted".to_string(), Value::from(*adopted));
            "gateway.started"
        }
        Event::GatewayFailed { message } => {
            fields.insert("message".to_string(), Value::from(*message));
            "gateway.failed"
        }
    };
    (name, fields)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// The thread sending what the services did with the app's OpenTelemetry
/// logs, on a program and host of its own, when the program sends them:
/// what it is sent, a second's worth at a time.
fn telemetry(
    deployable: &Deployable,
    values: &Arc<ConfigValues>,
    log: Log,
) -> Option<(Sender<Logged>, JoinHandle<()>)> {
    let program = (deployable.program)().ok()?.with_config(values);
    let environment = |name: &str| std::env::var(name).ok();
    jadpo_runtime::deployable::telemetry_destination(&program, values, &environment)?;
    let unsent = crate::deployable::telemetry_unsent(deployable, &program, values, &log);
    let (sender, received) = channel();
    let make = deployable.program;
    let values = Arc::clone(values);
    let thread = std::thread::Builder::new()
        .name("jadpo-services-telemetry".to_string())
        .spawn(move || send(make, &values, log, unsent, &received))
        .ok()?;
    Some((sender, thread))
}

fn send(
    make: fn() -> Result<Program, jadpo_std::Unreadable>,
    values: &ConfigValues,
    log: Log,
    unsent: Option<Arc<dyn jadpo_runtime::telemetry::unsent::Unsent + Send + Sync>>,
    received: &Receiver<Logged>,
) {
    let Ok(program) = make() else { return };
    let program = program.with_config(values);
    let Ok(runtime) = crate::Runtime::new() else {
        return;
    };
    let environment = |name: &str| std::env::var(name).ok();
    let Some(telemetry) = jadpo_runtime::deployable::telemetry(
        &program,
        values,
        &environment,
        &log.stamp(),
        Rc::new(crate::fetch::NativeFetch::new()),
        unsent.map(|unsent| Rc::new(unsent) as Rc<dyn jadpo_runtime::telemetry::unsent::Unsent>),
    ) else {
        return;
    };
    let host = crate::NativeHost::new().with_log(log);
    let mut kept = false;
    let mut last = Instant::now();
    loop {
        let ended = match received.recv_timeout(Duration::from_millis(250)) {
            Ok((at, event, fields)) => {
                telemetry.log(Some(at), &event, &fields);
                kept = true;
                false
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => false,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => true,
        };
        if kept && (ended || last.elapsed() >= Duration::from_secs(1)) {
            if let Some(sending) = telemetry.left(&host) {
                runtime.block_on(sending);
            }
            kept = false;
            last = Instant::now();
        }
        if ended {
            return;
        }
    }
}
