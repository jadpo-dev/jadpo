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
//! The services are kept in step with the program on every reload, and
//! everything started is removed when the session ends: a service holds no
//! data, so nothing is lost.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use jadpo_host_native::services::{Addresses, Engine, NoEngine, ServiceSpec};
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
    /// The engine, once one is needed and looked for.
    engine: Option<Result<Engine, NoEngine>>,
    /// The network record on the before side, when there is one.
    before: Option<String>,
    network: String,
    addresses: Addresses,
    /// Each service started, by connection: what it runs and its
    /// container's name.
    running: BTreeMap<String, (ServicePlan, String)>,
    shown: Vec<Shown>,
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
            engine: None,
            before,
            network: network_name(root),
            addresses: Addresses::default(),
            running: BTreeMap::new(),
            shown: Vec::new(),
        }
    }

    /// The addresses every worker's host hands the connections.
    pub(crate) fn addresses(&self) -> Addresses {
        self.addresses.clone()
    }

    /// How each service stands, in order of connection.
    pub(crate) fn shown(&self) -> &[Shown] {
        &self.shown
    }

    /// Starts, replaces and removes services so that each connection of
    /// `prepared` to a package Jadpo runs has its own, but those `fake`
    /// names; says whether how they stand changed.
    pub(crate) fn sync(&mut self, prepared: &Prepared, fake: &[String]) -> bool {
        let wanted: Vec<(String, ServicePlan)> = prepared
            .plan()
            .package_connections()
            .filter_map(|(_, name, plan)| Some((name.to_string(), plan.service.clone()?)))
            .collect();
        // Gone, or running something else: removed first.
        let keep: Vec<String> = self
            .running
            .iter()
            .filter(|(connection, (plan, _))| {
                !fake.contains(connection)
                    && wanted.iter().any(|(name, want)| {
                        name == *connection && want.image == plan.image && want.port == plan.port
                    })
            })
            .map(|(connection, _)| connection.clone())
            .collect();
        let stale: Vec<String> = self
            .running
            .keys()
            .filter(|connection| !keep.contains(connection))
            .cloned()
            .collect();
        for connection in stale {
            self.stop(&connection);
        }
        let accepted = self.accepted();
        let mut shown = Vec::new();
        for (connection, plan) in wanted {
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
            } else if let Some((_, container)) = self.running.get(&connection) {
                let _ = container;
                entry.address = self.addresses.get(&connection);
            } else {
                match self.start(&connection, &plan) {
                    Ok(address) => entry.address = Some(address),
                    Err((state, alert)) => {
                        entry.state = state;
                        entry.alert = Some(alert);
                    }
                }
            }
            // A host granted to it isn't reached yet: the service reaches
            // nothing beyond the machine.
            if entry.state == State::Running && !plan.outbound.is_empty() && entry.alert.is_none() {
                let hosts: Vec<String> = plan
                    .outbound
                    .iter()
                    .map(|host| format!("`{host}`"))
                    .collect();
                entry.alert = Some(format!(
                    "`{connection}`'s service can't reach {} yet: Jadpo doesn't route the hosts `outbound:` grants, so it reaches nothing beyond this machine",
                    crate::package::and_list(&hosts)
                ));
            }
            shown.push(entry);
        }
        let changed = shown != self.shown;
        self.shown = shown;
        if self.running.is_empty() {
            self.drop_network();
        }
        changed
    }

    /// Removes every service started, and the network.
    pub(crate) fn stop_all(&mut self) {
        let started: Vec<String> = self.running.keys().cloned().collect();
        for connection in started {
            self.stop(&connection);
        }
        self.drop_network();
    }

    fn engine(&mut self) -> Result<Engine, NoEngine> {
        if !matches!(self.engine, Some(Ok(_))) {
            let env = self.env.clone();
            self.engine = Some(jadpo_host_native::services::find(&|name| {
                env.var(name).map(str::to_string)
            }));
        }
        self.engine.clone().unwrap_or_else(|| {
            Err(NoEngine {
                looked: String::new(),
            })
        })
    }

    fn start(&mut self, connection: &str, plan: &ServicePlan) -> Result<String, (State, String)> {
        let engine = self.engine().map_err(|missing| {
            (
                State::NoEngine,
                format!(
                    "`{connection}`'s service isn't running: no container engine answers at {}. Install and start Docker Desktop or Podman, then save a file to start it",
                    missing.looked
                ),
            )
        })?;
        let failed = |error: jadpo_host_native::services::EngineError| {
            (
                State::Failed,
                format!("`{connection}`'s service didn't start: {error}"),
            )
        };
        let labels = self.labels(Some(connection));
        engine
            .ensure_network(&self.network, &self.labels(None))
            .map_err(failed)?;
        engine.ensure_image(&plan.image).map_err(failed)?;
        let name = format!("{}-{connection}", self.network);
        let spec = ServiceSpec {
            name: name.clone(),
            image: plan.image.clone(),
            port: plan.port,
            network: self.network.clone(),
            alias: connection.to_string(),
            labels,
        };
        let address = engine.run(&spec).map_err(failed)?;
        self.addresses.set(connection, &address);
        self.running
            .insert(connection.to_string(), (plan.clone(), name));
        Ok(address)
    }

    fn stop(&mut self, connection: &str) {
        self.addresses.remove(connection);
        if let Some((_, name)) = self.running.remove(connection)
            && let Some(Ok(engine)) = &self.engine
        {
            let _ = engine.remove(&name);
        }
    }

    fn drop_network(&mut self) {
        if let Some(Ok(engine)) = &self.engine {
            let _ = engine.remove_network(&self.network);
        }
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

/// The app's private network: `jadpo-<folder>-<8 hex digits of its path>`,
/// so two apps on one machine, or two checkouts of one, never share one.
fn network_name(root: &Path) -> String {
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
