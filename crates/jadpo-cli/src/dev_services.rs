//! The services `jadpo dev` starts (area 11, "Services"; area 14, "`jadpo
//! dev`"; chunk K11): each connection to a package with `runs:` gets its
//! container, through the engine the machine has, on a network of the
//! app's own, with its address handed to the connection. A connection
//! `--fake` names keeps its fake and starts nothing.
//!
//! A service never starts until a person has accepted its image: one the
//! default branch's network record already runs, or one an acceptance in
//! `acceptances/` lists as `<connection>: PackageChange.service_image`.
//! With no before side to compare with, nothing is judged, as `jadpo check`
//! judges nothing, and it starts.
//!
//! The services are kept in step with the program on every reload,
//! supervised while the session runs ([`jadpo_host_native::supervisor`]),
//! started again when one stops, and everything started is removed when
//! the session ends: a service holds no data, so nothing is lost. `jadpo
//! services` asks the session through its control socket (chunk K11b).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jadpo_host_native::control::{Control, Controlled};
use jadpo_host_native::services::{Addresses, Line, ServiceSpec};
use jadpo_host_native::supervisor::{Options, Refusal, Status, Supervisor, Wanted};
use jadpo_interp::Prepared;
use jadpo_std::services::ServicePlan;
use jadpo_term::Environment;

/// How a service stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    Running,
    /// Its image waits for a person's acceptance.
    Waiting,
    /// No engine answered.
    NoEngine,
    /// `--fake` names its connection.
    Faked,
    /// The engine couldn't start it.
    Failed,
}

impl State {
    pub(crate) fn word(self) -> &'static str {
        match self {
            State::Running => "running",
            State::Waiting => "waiting",
            State::NoEngine => "no_engine",
            State::Faked => "faked",
            State::Failed => "failed",
        }
    }
}

/// One service, as the screen shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    pub connection: String,
    pub image: String,
    pub state: State,
    pub address: Option<String>,
    /// What needs doing, when anything does.
    pub alert: Option<String>,
}

pub(crate) struct DevServices {
    root: PathBuf,
    env: Environment,
    /// The network record on the before side, when there is one.
    before: Option<String>,
    network: String,
    addresses: Addresses,
    /// The services started, once one is.
    supervisor: Option<Arc<Supervisor>>,
    /// Its control socket, which `jadpo services` asks.
    control: Option<Control>,
    shown: Arc<Mutex<Vec<Shown>>>,
}

impl DevServices {
    pub(crate) fn new(root: &Path, env: &Environment) -> DevServices {
        let before = match crate::before::read(root, None, true) {
            Ok(jadpo_db::Before::At(side)) => Some(
                side.text(jadpo_check::acceptances::network::PATH)
                    .unwrap_or("")
                    .to_string(),
            ),
            _ => None,
        };
        DevServices {
            root: root.to_path_buf(),
            env: env.clone(),
            before,
            network: network_name(root),
            addresses: Addresses::default(),
            supervisor: None,
            control: None,
            shown: Arc::default(),
        }
    }

    /// The addresses every worker's host hands the connections.
    pub(crate) fn addresses(&self) -> Addresses {
        self.addresses.clone()
    }

    /// How each service stands, in order of connection.
    pub(crate) fn shown(&self) -> Vec<Shown> {
        lock(&self.shown).clone()
    }

    /// Starts, replaces and removes services so that each connection of
    /// `prepared` to a package Jadpo runs has its own, but those `fake`
    /// names; says whether how they stand changed.
    pub(crate) fn sync(&mut self, prepared: &Prepared, fake: &[String]) -> bool {
        let wanted: Vec<(String, String, ServicePlan)> = prepared
            .plan()
            .package_connections()
            .filter_map(|(_, name, plan)| {
                Some((
                    name.to_string(),
                    plan.package.clone(),
                    plan.service.clone()?,
                ))
            })
            .collect();
        let accepted = self.accepted();
        // Gone, faked, waiting, or running something else: removed first.
        if let Some(supervisor) = &self.supervisor {
            for connection in supervisor.connections() {
                let keep = !fake.contains(&connection)
                    && wanted.iter().any(|(name, _, want)| {
                        *name == connection
                            && self.accepted_now(name, &want.image, &accepted)
                            && supervisor.wanted(name).is_some_and(|held| {
                                held.spec.image == want.image
                                    && held.spec.port == want.port
                                    && held.spec.outbound == want.outbound
                            })
                    });
                if !keep {
                    supervisor.forget(&connection);
                }
            }
        }
        // Those to start now, all asked for at once, so the gateway starts
        // once with every grant.
        let starting: Vec<Wanted> = wanted
            .iter()
            .filter(|(connection, _, plan)| {
                !fake.contains(connection)
                    && self.accepted_now(connection, &plan.image, &accepted)
                    && self
                        .supervisor
                        .as_ref()
                        .is_none_or(|supervisor| supervisor.wanted(connection).is_none())
            })
            .map(|(connection, package, plan)| Wanted {
                connection: connection.clone(),
                package: package.clone(),
                spec: ServiceSpec {
                    name: format!("{}-{connection}", self.network),
                    image: plan.image.clone(),
                    port: plan.port,
                    network: self.network.clone(),
                    alias: connection.clone(),
                    labels: self.labels(Some(connection)),
                    outbound: plan.outbound.clone(),
                },
            })
            .collect();
        let mut started: BTreeMap<String, Result<String, (String, String)>> = BTreeMap::new();
        if !starting.is_empty() {
            let names: Vec<String> = starting
                .iter()
                .map(|want| want.connection.clone())
                .collect();
            let answers = self.supervisor().want_all(starting);
            for (connection, answer) in names.into_iter().zip(answers) {
                started.insert(
                    connection,
                    answer.map_err(|refusal| (refusal.code, refusal.message)),
                );
            }
        }
        let mut shown = Vec::new();
        for (connection, _, plan) in wanted {
            let mut entry = Shown {
                connection: connection.clone(),
                image: plan.image.clone(),
                state: State::Running,
                address: None,
                alert: None,
            };
            if fake.contains(&connection) {
                entry.state = State::Faked;
            } else if !self.accepted_now(&connection, &plan.image, &accepted) {
                entry.state = State::Waiting;
                entry.alert = Some(format!(
                    "`{connection}`'s service waits for a person to accept its image, `{}`: once they agree, `jadpo acceptance new <purpose>` writes the acceptance, and a save starts it",
                    plan.image
                ));
            } else {
                let supervisor = self.supervisor();
                let answer = started.remove(&connection).unwrap_or_else(|| {
                    supervisor
                        .brief(&connection)
                        .map_err(|refusal| (refusal.code, refusal.message))
                        .and_then(|status| match status.alert {
                            // Failed to start, and tried again meanwhile.
                            Some(alert) if status.state == "failed" => {
                                Err(("engine".to_string(), alert))
                            }
                            _ => Ok(status.address.unwrap_or_default()),
                        })
                });
                match answer {
                    Ok(address) => {
                        entry.address = Some(address);
                        // Running, but reaching none of its hosts while its
                        // gateway is down.
                        entry.alert = supervisor
                            .brief(&connection)
                            .ok()
                            .and_then(|status| status.alert);
                    }
                    Err((code, message)) if code == "no_engine" => {
                        entry.state = State::NoEngine;
                        entry.alert = Some(format!(
                            "`{connection}`'s service isn't running: {}. Install and start Docker Desktop or Podman, then save a file to start it",
                            message.trim_end_matches(": install and start Docker or Podman")
                        ));
                    }
                    Err((_, message)) => {
                        entry.state = State::Failed;
                        entry.alert = Some(message);
                    }
                }
            }
            shown.push(entry);
        }
        let mut held = lock(&self.shown);
        let changed = shown != *held;
        *held = shown;
        changed
    }

    /// Removes every service started, and the network.
    pub(crate) fn stop_all(&mut self) {
        self.control.take();
        if let Some(supervisor) = self.supervisor.take() {
            supervisor.shutdown();
        }
    }

    /// The supervisor, and the control socket `jadpo services` asks, made
    /// once a service is wanted.
    fn supervisor(&mut self) -> Arc<Supervisor> {
        if let Some(supervisor) = &self.supervisor {
            return Arc::clone(supervisor);
        }
        let env = self.env.clone();
        let supervisor = Arc::new(Supervisor::new(
            move || jadpo_host_native::services::find(&|name| env.var(name).map(str::to_string)),
            &self.network,
            self.labels(None),
            self.addresses.clone(),
            Options {
                poll: POLL,
                relay: false,
                gateway_image: jadpo_host_native::services::gateway_image(&|name| {
                    self.env.var(name).map(str::to_string)
                }),
            },
            |_| {},
        ));
        let folder =
            jadpo_host_native::control::folder(&|name| self.env.var(name).map(str::to_string));
        let socket = jadpo_host_native::control::socket(&folder, &self.network);
        let controlled: Arc<dyn Controlled> = Arc::new(Development {
            supervisor: Arc::clone(&supervisor),
            shown: Arc::clone(&self.shown),
        });
        // Another `jadpo dev` of this project answering there keeps it.
        self.control = Control::open(&socket, controlled).ok();
        self.supervisor = Some(Arc::clone(&supervisor));
        supervisor
    }

    fn labels(&self, connection: Option<&str>) -> BTreeMap<String, String> {
        let mut labels = BTreeMap::from([(
            "dev.jadpo.project".to_string(),
            self.root.display().to_string(),
        )]);
        if let Some(connection) = connection {
            labels.insert("dev.jadpo.connection".to_string(), connection.to_string());
        }
        labels
    }

    /// Whether a person has accepted `connection` running `image`: the
    /// before side's record runs it there, or an acceptance lists it; with
    /// no before side, nothing is judged.
    fn accepted_now(&self, connection: &str, image: &str, accepted: &[String]) -> bool {
        let Some(before) = &self.before else {
            return true;
        };
        let heading = format!("connection {connection}");
        let mut inside = false;
        for line in before.lines() {
            if !line.starts_with(' ') {
                inside = line.trim() == heading;
            } else if inside && line.trim() == format!("service {image}") {
                return true;
            }
        }
        accepted.iter().any(|listed| listed == connection)
    }

    /// The connections the acceptances in `acceptances/` list as
    /// `PackageChange.service_image`.
    fn accepted(&self) -> Vec<String> {
        let folder = self.root.join(jadpo_check::acceptances::files::FOLDER);
        let Ok(entries) = std::fs::read_dir(folder) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let Ok(text) = std::fs::read_to_string(entry.path()) else {
                continue;
            };
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with("//") {
                    continue;
                }
                if let Some((subject, change)) = line.split_once(':')
                    && change.trim() == "PackageChange.service_image"
                {
                    out.push(subject.trim().trim_matches('"').to_string());
                }
            }
        }
        out
    }
}

impl Drop for DevServices {
    fn drop(&mut self) {
        self.stop_all();
    }
}

/// How often `jadpo dev` checks each service.
const POLL: Duration = Duration::from_secs(1);

/// `jadpo dev`'s services as its control socket answers for them: those
/// it runs from the supervisor, and those waiting for a person or faked
/// as the last reload left them.
struct Development {
    supervisor: Arc<Supervisor>,
    shown: Arc<Mutex<Vec<Shown>>>,
}

impl Development {
    /// Why `service` isn't one `jadpo dev` runs, when it isn't.
    fn not_run(&self, service: &str) -> Option<Refusal> {
        if self.supervisor.wanted(service).is_some() {
            return None;
        }
        let shown = lock(&self.shown);
        Some(
            match shown.iter().find(|entry| entry.connection == service) {
                Some(entry) if entry.state == State::Faked => Refusal::new(
                    "not_started",
                    format!(
                        "`{service}`'s service is faked: `jadpo dev --fake {service}` starts nothing for it"
                    ),
                ),
                Some(entry) => Refusal::new(
                    "not_started",
                    entry
                        .alert
                        .clone()
                        .unwrap_or_else(|| format!("`{service}`'s service isn't running")),
                ),
                None => {
                    let known: Vec<String> = shown
                        .iter()
                        .map(|entry| format!("`{}`", entry.connection))
                        .collect();
                    Refusal::new(
                        "unknown_service",
                        if known.is_empty() {
                            format!("There is no service `{service}`: the app runs none")
                        } else {
                            format!(
                                "There is no service `{service}`: the app runs {}",
                                known.join(", ")
                            )
                        },
                    )
                }
            },
        )
    }
}

impl Controlled for Development {
    fn list(&self) -> Vec<Status> {
        let shown = lock(&self.shown).clone();
        shown
            .into_iter()
            .map(|entry| {
                if self.supervisor.wanted(&entry.connection).is_some()
                    && let Ok(mut status) = self.supervisor.status(&entry.connection)
                {
                    if entry.state == State::NoEngine && status.state != "running" {
                        status.state = State::NoEngine.word().to_string();
                        status.alert = entry.alert;
                    }
                    return status;
                }
                Status {
                    connection: entry.connection,
                    image: entry.image,
                    state: entry.state.word().to_string(),
                    address: entry.address,
                    alert: entry.alert,
                    ..Status::default()
                }
            })
            .collect()
    }

    fn act(&self, act: &str, service: &str) -> Result<Status, Refusal> {
        if let Some(refusal) = self.not_run(service) {
            return Err(refusal);
        }
        match act {
            "start" => self.supervisor.start(service),
            "stop" => self.supervisor.stop(service),
            _ => self.supervisor.restart(service),
        }
    }

    fn logs(
        &self,
        service: &str,
        since: Option<f64>,
        follow: bool,
        line: &mut dyn FnMut(Option<Line<'_>>) -> bool,
    ) -> Result<(), Refusal> {
        if let Some(refusal) = self.not_run(service) {
            return Err(refusal);
        }
        self.supervisor.logs(service, since, follow, line)
    }

    fn shell(&self, service: &str) -> Result<(String, String), Refusal> {
        if let Some(refusal) = self.not_run(service) {
            return Err(refusal);
        }
        self.supervisor.container(service)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The app's private network: `jadpo-<folder>-<8 hex digits of its path>`,
/// so two apps on one machine, or two checkouts of one, never share one.
pub(crate) fn network_name(root: &Path) -> String {
    use sha2::Digest as _;
    let folder: String = root
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .take(24)
        .collect();
    let digest = sha2::Sha256::digest(root.display().to_string().as_bytes());
    let short: String = digest
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("jadpo-{}-{short}", folder.trim_matches('-'))
}
