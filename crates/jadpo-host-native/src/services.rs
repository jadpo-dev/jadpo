//! Services run by Jadpo (area 11, "Running a service in a container" and
//! "Services"; chunk K11): a client of whatever container engine the
//! machine has, through the Docker-compatible API that Docker and Podman
//! both serve. Jadpo is never a container runtime: it asks the engine to
//! pull an image, make a network and start a container, and leaves
//! pulling, isolation and restart policies to it.
//!
//! Every container is created with the four settings Jadpo always
//! applies: no way out of the machine (its network is a bridge with no
//! address translation, so nothing beyond the machine answers it), never
//! privileged (and no new privileges inside it), none of the host's
//! disk (no binds, mounts or volumes from elsewhere), and no raw sockets
//! (`NET_RAW` dropped), so a service can't send as another's address,
//! which the egress gateway trusts. Its port is
//! published on the loopback address, at a port the engine picks, which is
//! the address the connection is handed.
//!
//! A service granted hosts (`outbound:`) reaches them, and nothing else,
//! through the egress gateway (chunk K11c): two containers of the image
//! each Jadpo release builds and pins ([`gateway_image`]). The gateway is
//! on the app's network, holding the granted names there as aliases and
//! answering the services' DNS, and on a network of its own with a way
//! out, where the second, its way out, connects to the hosts
//! ([`GatewaySpec`]). Each service granted hosts asks the gateway for
//! every name the engine's DNS doesn't know.
//!
//! The client speaks HTTP/1.1 over the engine's Unix socket, or plain TCP
//! when `DOCKER_HOST` names one, one connection per request.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The address of each service, by connection: kept by whoever starts
/// the services and read by every worker's host as calls go out.
#[derive(Clone, Default)]
pub struct Addresses(Arc<Mutex<BTreeMap<String, String>>>);

impl Addresses {
    pub fn get(&self, connection: &str) -> Option<String> {
        self.0.lock().ok()?.get(connection).cloned()
    }

    pub fn set(&self, connection: &str, address: &str) {
        if let Ok(mut held) = self.0.lock() {
            held.insert(connection.to_string(), address.to_string());
        }
    }

    pub fn remove(&self, connection: &str) {
        if let Ok(mut held) = self.0.lock() {
            held.remove(connection);
        }
    }
}

impl std::fmt::Debug for Addresses {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Addresses")
    }
}

/// Where an engine listens.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Endpoint {
    Unix(PathBuf),
    Tcp(String),
}

/// A container engine that answered.
#[derive(Clone, Debug)]
pub struct Engine {
    endpoint: Endpoint,
    /// Where it was found, as a person would write it: `unix:///var/run/docker.sock`.
    pub at: String,
}

/// No engine answered: where Jadpo looked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoEngine {
    /// `DOCKER_HOST`'s address, or the sockets Docker and Podman use.
    pub looked: String,
}

/// Something the engine refused or couldn't do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineError(pub String);

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Finds the engine: the one `DOCKER_HOST` names, else the first of the
/// sockets Docker, Docker Desktop, Podman, Colima and OrbStack listen on
/// that answers. `var` reads the environment.
pub fn find(var: &dyn Fn(&str) -> Option<String>) -> Result<Engine, NoEngine> {
    if let Some(host) = var("DOCKER_HOST").filter(|host| !host.is_empty()) {
        let endpoint = if let Some(path) = host.strip_prefix("unix://") {
            Some(Endpoint::Unix(PathBuf::from(path)))
        } else {
            host.strip_prefix("tcp://")
                .map(|address| Endpoint::Tcp(address.trim_end_matches('/').to_string()))
        };
        let engine = endpoint.map(|endpoint| Engine {
            endpoint,
            at: host.clone(),
        });
        return match engine {
            Some(engine) if engine.ping() => Ok(engine),
            _ => Err(NoEngine { looked: host }),
        };
    }
    let home = var("HOME").unwrap_or_default();
    let mut sockets = vec![PathBuf::from("/var/run/docker.sock")];
    if !home.is_empty() {
        for path in [
            ".docker/run/docker.sock",
            ".colima/default/docker.sock",
            ".orbstack/run/docker.sock",
            ".local/share/containers/podman/machine/podman.sock",
        ] {
            sockets.push(PathBuf::from(&home).join(path));
        }
    }
    if let Some(runtime) = var("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
        sockets.push(PathBuf::from(runtime).join("podman/podman.sock"));
    }
    sockets.push(PathBuf::from("/run/podman/podman.sock"));
    for socket in sockets {
        if !socket.exists() {
            continue;
        }
        let engine = Engine {
            at: format!("unix://{}", socket.display()),
            endpoint: Endpoint::Unix(socket),
        };
        if engine.ping() {
            return Ok(engine);
        }
    }
    Err(NoEngine {
        looked: "Docker's or Podman's socket".to_string(),
    })
}

/// One service to start.
#[derive(Clone, Debug)]
pub struct ServiceSpec {
    /// The container's name, unique to the app and its connection.
    pub name: String,
    /// The image, pinned by digest.
    pub image: String,
    /// The port it listens on inside its container.
    pub port: u16,
    /// The app's private network.
    pub network: String,
    /// The service's name on that network: its connection's.
    pub alias: String,
    pub labels: BTreeMap<String, String>,
    /// The hosts its connection's `outbound:` grants it, reached through
    /// the egress gateway.
    pub outbound: Vec<String>,
}

/// Where the egress gateway's image comes from: `JADPO_GATEWAY_IMAGE`,
/// for a registry's mirror or an image built from this repository, else
/// the image this Jadpo's release published, at its own version.
pub fn gateway_image(var: &dyn Fn(&str) -> Option<String>) -> String {
    var("JADPO_GATEWAY_IMAGE")
        .filter(|image| !image.trim().is_empty())
        .unwrap_or_else(|| GATEWAY_RELEASED.to_string())
}

/// The gateway image this Jadpo's release published.
pub const GATEWAY_RELEASED: &str = concat!("ghcr.io/jadpo-dev/gateway:", env!("CARGO_PKG_VERSION"));

/// The egress gateway of one app's network: who it lets reach what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatewaySpec {
    pub image: String,
    /// The app's network, where the services are.
    pub network: String,
    pub labels: BTreeMap<String, String>,
    /// The hosts granted to each service, by its container's name.
    pub grants: BTreeMap<String, Vec<String>>,
}

impl GatewaySpec {
    /// The gateway's container, on the app's network. Two dashes keep it
    /// from any connection's container, `<network>-<connection>`.
    pub fn gateway(&self) -> String {
        format!("{}--gateway", self.network)
    }

    /// Its way out's container, on the egress network alone.
    pub fn way_out(&self) -> String {
        format!("{}--way-out", self.network)
    }

    /// The network with a way out.
    pub fn egress(&self) -> String {
        format!("{}--egress", self.network)
    }

    /// Each service's grant as the gateway takes it,
    /// `<container>=<host>[,<host>...]`.
    pub fn grants(&self) -> Vec<String> {
        self.grants
            .iter()
            .map(|(container, hosts)| format!("{container}={}", hosts.join(",")))
            .collect()
    }

    /// The gateway's command.
    pub fn gateway_command(&self) -> Vec<String> {
        let mut command = vec!["--through".to_string(), self.way_out()];
        command.extend(self.grants());
        command
    }

    /// Its way out's command.
    pub fn way_out_command(&self) -> Vec<String> {
        let mut command = vec!["--from".to_string(), self.gateway()];
        command.extend(self.grants());
        command
    }

    /// Every host granted, once each, in order: the gateway's names on
    /// the app's network.
    pub fn hosts(&self) -> Vec<String> {
        let mut hosts: Vec<String> = self.grants.values().flatten().cloned().collect();
        hosts.sort();
        hosts.dedup();
        hosts
    }
}

/// A request's answer: its status and body.
struct Answer {
    status: u16,
    body: String,
}

impl Engine {
    fn ping(&self) -> bool {
        self.send("GET", "/_ping", None, Duration::from_secs(5))
            .is_ok_and(|answer| answer.status == 200)
    }

    /// Makes sure the engine holds `image`, pulling it by its digest when
    /// it doesn't.
    pub fn ensure_image(&self, image: &str) -> Result<(), EngineError> {
        let held = self.send("GET", &format!("/images/{image}/json"), None, SHORT)?;
        if held.status == 200 {
            return Ok(());
        }
        let pinned = jadpo_std::services::pinned(image)
            .ok_or_else(|| EngineError(format!("`{image}` isn't pinned by its digest")))?;
        self.pull(image, &pinned.repository, &pinned.digest)
    }

    /// Makes sure the engine holds the gateway's image, `image`, pulling
    /// it by its digest when it has one and else by its tag, the
    /// release's version.
    pub fn ensure_gateway_image(&self, image: &str) -> Result<(), EngineError> {
        let held = self.send("GET", &format!("/images/{image}/json"), None, SHORT)?;
        if held.status == 200 {
            return Ok(());
        }
        if let Some(pinned) = jadpo_std::services::pinned(image) {
            return self.pull(image, &pinned.repository, &pinned.digest);
        }
        let last = image.rfind('/').map_or(0, |at| at + 1);
        let (repository, tag) = match image[last..].rfind(':') {
            Some(at) => (&image[..last + at], &image[last + at + 1..]),
            None => (image, "latest"),
        };
        self.pull(image, repository, tag)
    }

    fn pull(&self, image: &str, repository: &str, tag: &str) -> Result<(), EngineError> {
        let pulled = self.send(
            "POST",
            &format!(
                "/images/create?fromImage={}&tag={}",
                escape(repository),
                escape(tag)
            ),
            None,
            PULL,
        )?;
        if pulled.status != 200 {
            return Err(refused("pulling", &pulled));
        }
        // The pull streams its progress; a failure comes as a line with an
        // `error`, under a 200.
        for line in pulled.body.lines() {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(line)
                && let Some(error) = value.get("error").and_then(serde_json::Value::as_str)
            {
                return Err(EngineError(format!("pulling `{image}` failed: {error}")));
            }
        }
        Ok(())
    }

    /// Makes sure the app's private network exists: a bridge with no
    /// address translation out, so a container on it reaches nothing
    /// beyond the machine while its published port still answers there.
    /// Whether it made it.
    pub fn ensure_network(
        &self,
        name: &str,
        labels: &BTreeMap<String, String>,
    ) -> Result<bool, EngineError> {
        let held = self.send("GET", &format!("/networks/{name}"), None, SHORT)?;
        if held.status == 200 {
            return Ok(false);
        }
        let body = serde_json::json!({
            "Name": name,
            "Driver": "bridge",
            "CheckDuplicate": true,
            "Internal": false,
            "Attachable": false,
            "Options": {
                "com.docker.network.bridge.enable_ip_masquerade": "false"
            },
            "Labels": labels,
        });
        let made = self.send("POST", "/networks/create", Some(&body.to_string()), SHORT)?;
        match made.status {
            200 | 201 => Ok(true),
            // Made in the meantime, by another session of the same app.
            409 => Ok(false),
            _ => Err(refused("making its network", &made)),
        }
    }

    /// Makes sure the gateway's network with a way out exists: a plain
    /// bridge, whose address translation reaches beyond the machine, that
    /// only the gateway and its way out are on. Whether it made it.
    pub fn ensure_egress_network(
        &self,
        name: &str,
        labels: &BTreeMap<String, String>,
    ) -> Result<bool, EngineError> {
        let held = self.send("GET", &format!("/networks/{name}"), None, SHORT)?;
        if held.status == 200 {
            return Ok(false);
        }
        let body = serde_json::json!({
            "Name": name,
            "Driver": "bridge",
            "CheckDuplicate": true,
            "Internal": false,
            "Attachable": false,
            "Labels": labels,
        });
        let made = self.send("POST", "/networks/create", Some(&body.to_string()), SHORT)?;
        match made.status {
            200 | 201 => Ok(true),
            409 => Ok(false),
            _ => Err(refused("making the gateway's network", &made)),
        }
    }

    /// Removes a network; one already gone is no error.
    pub fn remove_network(&self, name: &str) -> Result<(), EngineError> {
        let removed = self.send("DELETE", &format!("/networks/{name}"), None, SHORT)?;
        match removed.status {
            200 | 204 | 404 => Ok(()),
            _ => Err(refused("removing its network", &removed)),
        }
    }

    /// Starts `spec` afresh, replacing a container of its name left from
    /// before, and gives the loopback address its port was published at.
    /// `dns` is the gateway's address, for a service granted hosts: the
    /// engine's DNS asks it for every name the engine doesn't know, so
    /// the service learns no name beyond the machine but those granted.
    pub fn run(&self, spec: &ServiceSpec, dns: Option<&str>) -> Result<String, EngineError> {
        self.remove(&spec.name)?;
        let port = format!("{}/tcp", spec.port);
        let dns: Vec<&str> = dns.into_iter().collect();
        let body = serde_json::json!({
            "Image": spec.image,
            "Labels": spec.labels,
            "ExposedPorts": { &port: {} },
            "HostConfig": {
                "Privileged": false,
                "SecurityOpt": ["no-new-privileges:true"],
                "CapDrop": ["NET_RAW"],
                "Binds": [],
                "Mounts": [],
                "VolumesFrom": [],
                "NetworkMode": spec.network,
                "PortBindings": { &port: [{ "HostIp": "127.0.0.1", "HostPort": "" }] },
                "PublishAllPorts": false,
                "RestartPolicy": { "Name": "no" },
                "Dns": dns,
            },
            "NetworkingConfig": {
                "EndpointsConfig": { &spec.network: { "Aliases": [spec.alias] } }
            },
        });
        let created = self.send(
            "POST",
            &format!("/containers/create?name={}", escape(&spec.name)),
            Some(&body.to_string()),
            SHORT,
        )?;
        if !matches!(created.status, 200 | 201) {
            return Err(refused("creating its container", &created));
        }
        self.start_ready(spec)
    }

    /// Starts the container `spec` names, made before, and gives the
    /// loopback address its port was published at once it is ready.
    pub fn start_ready(&self, spec: &ServiceSpec) -> Result<String, EngineError> {
        let started = self.send(
            "POST",
            &format!("/containers/{}/start", spec.name),
            None,
            SHORT,
        )?;
        if !matches!(started.status, 204 | 304) {
            let _ = self.remove(&spec.name);
            return Err(refused("starting its container", &started));
        }
        // The published port, once the engine says it; and, for an image
        // with a health check, its first healthy answer.
        let deadline = Instant::now() + READY;
        loop {
            let Some(inspected) = self.inspect(&spec.name)? else {
                return Err(EngineError(
                    "its container was removed as it started".to_string(),
                ));
            };
            if !inspected.running && inspected.status == "exited" {
                return Err(EngineError(format!(
                    "its container stopped as it started, with exit code {}",
                    inspected
                        .exit_code
                        .map_or_else(String::new, |code| code.to_string())
                )));
            }
            if inspected.health.as_deref() == Some("unhealthy") {
                return Err(EngineError("its health check failed".to_string()));
            }
            if let Some(address) = inspected.address(spec.port)
                && matches!(inspected.health.as_deref(), None | Some("healthy"))
            {
                return Ok(address);
            }
            if Instant::now() > deadline {
                return Err(EngineError("it wasn't ready within a minute".to_string()));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Starts the gateway `spec` describes, and its way out, afresh, and
    /// gives the gateway's address on the app's network. Both are on the
    /// egress network, which the way out alone reaches the hosts through;
    /// the gateway is on the app's network too, holding every granted
    /// name there. Each has every capability dropped, a read-only disk, no
    /// new privileges and forwarding off, so neither routes a packet; the
    /// gateway may listen on ports 53, 80 and 443 as the image's user.
    pub fn run_gateway(&self, spec: &GatewaySpec) -> Result<String, EngineError> {
        self.remove(&spec.gateway())?;
        self.remove(&spec.way_out())?;
        let egress = spec.egress();
        let create = |name: &str, command: &[String], low_ports: bool| {
            let mut sysctls = serde_json::Map::new();
            sysctls.insert("net.ipv4.ip_forward".to_string(), "0".into());
            if low_ports {
                sysctls.insert(
                    "net.ipv4.ip_unprivileged_port_start".to_string(),
                    "0".into(),
                );
            }
            let body = serde_json::json!({
                "Image": spec.image,
                "Cmd": command,
                "Labels": spec.labels,
                "HostConfig": {
                    "Privileged": false,
                    "SecurityOpt": ["no-new-privileges:true"],
                    "CapDrop": ["ALL"],
                    "ReadonlyRootfs": true,
                    "Binds": [],
                    "Mounts": [],
                    "VolumesFrom": [],
                    "NetworkMode": egress,
                    "Sysctls": sysctls,
                    "RestartPolicy": { "Name": "no" },
                },
                "NetworkingConfig": { "EndpointsConfig": { &egress: {} } },
            });
            let created = self.send(
                "POST",
                &format!("/containers/create?name={}", escape(name)),
                Some(&body.to_string()),
                SHORT,
            )?;
            if matches!(created.status, 200 | 201) {
                Ok(())
            } else {
                Err(refused("creating the gateway's container", &created))
            }
        };
        create(&spec.way_out(), &spec.way_out_command(), false)?;
        create(&spec.gateway(), &spec.gateway_command(), true)?;
        let joined = serde_json::json!({
            "Container": spec.gateway(),
            "EndpointConfig": { "Aliases": spec.hosts() },
        });
        let connected = self.send(
            "POST",
            &format!("/networks/{}/connect", spec.network),
            Some(&joined.to_string()),
            SHORT,
        )?;
        if !matches!(connected.status, 200 | 201 | 204) {
            return Err(refused(
                "joining the gateway to the app's network",
                &connected,
            ));
        }
        for name in [spec.way_out(), spec.gateway()] {
            let started = self.send("POST", &format!("/containers/{name}/start"), None, SHORT)?;
            if !matches!(started.status, 204 | 304) {
                return Err(refused("starting the gateway", &started));
            }
        }
        let deadline = Instant::now() + READY;
        loop {
            match self.gateway_state(spec)? {
                GatewayState::Running(address) => return Ok(address),
                GatewayState::Stopped(why) => return Err(EngineError(why)),
                GatewayState::Starting if Instant::now() > deadline => {
                    return Err(EngineError(
                        "the gateway wasn't ready within a minute".to_string(),
                    ));
                }
                GatewayState::Starting => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }

    /// The gateway's address on the app's network when it and its way out
    /// are running as `spec` says, as `docker compose up` with the file
    /// `jadpo build` writes leaves them.
    pub fn gateway_running(&self, spec: &GatewaySpec) -> Result<Option<String>, EngineError> {
        Ok(match self.gateway_state(spec)? {
            GatewayState::Running(address) => Some(address),
            _ => None,
        })
    }

    fn gateway_state(&self, spec: &GatewaySpec) -> Result<GatewayState, EngineError> {
        let (Some(gateway), Some(way_out)) = (
            self.inspect(&spec.gateway())?,
            self.inspect(&spec.way_out())?,
        ) else {
            return Ok(GatewayState::Stopped(
                "the gateway's containers are gone".to_string(),
            ));
        };
        let wanted = |inspected: &Inspected, command: &[String]| {
            inspected.image == spec.image && inspected.command == command
        };
        if !wanted(&gateway, &spec.gateway_command()) || !wanted(&way_out, &spec.way_out_command())
        {
            return Ok(GatewayState::Stopped(
                "the gateway's containers run something else".to_string(),
            ));
        }
        for inspected in [&gateway, &way_out] {
            if !inspected.running && inspected.status == "exited" {
                return Ok(GatewayState::Stopped(format!(
                    "the gateway stopped, with exit code {}",
                    inspected
                        .exit_code
                        .map_or_else(String::new, |code| code.to_string())
                )));
            }
        }
        Ok(
            match (
                gateway.running && way_out.running,
                gateway.addresses.get(&spec.network),
            ) {
                (true, Some(address)) if !address.is_empty() => {
                    GatewayState::Running(address.clone())
                }
                _ => GatewayState::Starting,
            },
        )
    }

    /// Removes the gateway and its way out; those already gone are no
    /// error.
    pub fn remove_gateway(&self, spec: &GatewaySpec) -> Result<(), EngineError> {
        self.remove(&spec.gateway())?;
        self.remove(&spec.way_out())
    }

    /// The container `spec` names when it is already running its image,
    /// as `docker compose up` with the file `jadpo build` writes leaves
    /// it, or a deployable that ended without removing it: the loopback
    /// address its port is published at.
    pub fn running(&self, spec: &ServiceSpec) -> Result<Option<String>, EngineError> {
        Ok(self
            .inspect(&spec.name)?
            .filter(|inspected| inspected.running && inspected.image == spec.image)
            .filter(|inspected| matches!(inspected.health.as_deref(), None | Some("healthy")))
            .and_then(|inspected| inspected.address(spec.port)))
    }

    /// How container `name` stands, or `None` when the engine holds none
    /// of that name.
    pub fn inspect(&self, name: &str) -> Result<Option<Inspected>, EngineError> {
        let inspected = self.send("GET", &format!("/containers/{name}/json"), None, SHORT)?;
        match inspected.status {
            200 => {}
            404 => return Ok(None),
            _ => return Err(refused("reading its container", &inspected)),
        }
        let value: serde_json::Value =
            serde_json::from_str(&inspected.body).unwrap_or(serde_json::Value::Null);
        let text = |pointer: &str| {
            value
                .pointer(pointer)
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        };
        let state = value.pointer("/State");
        let status = state
            .and_then(|state| field(state, "status"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string();
        let ports = value
            .pointer("/NetworkSettings/Ports")
            .and_then(serde_json::Value::as_object)
            .map(|ports| {
                ports
                    .iter()
                    .filter_map(|(port, bindings)| {
                        let host = bindings
                            .as_array()?
                            .first()?
                            .get("HostPort")?
                            .as_str()
                            .filter(|host| !host.is_empty())?;
                        Some((port.clone(), host.to_string()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Some(Inspected {
            running: value.pointer("/State/Running") == Some(&serde_json::Value::Bool(true)),
            status,
            exit_code: value
                .pointer("/State/ExitCode")
                .and_then(serde_json::Value::as_i64),
            health: state
                .and_then(|state| field(state, "health"))
                .and_then(|health| field(health, "status"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            started_at: text("/State/StartedAt"),
            image: text("/Config/Image").unwrap_or_default(),
            command: value
                .pointer("/Config/Cmd")
                .and_then(serde_json::Value::as_array)
                .map(|command| {
                    command
                        .iter()
                        .filter_map(|part| part.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            addresses: value
                .pointer("/NetworkSettings/Networks")
                .and_then(serde_json::Value::as_object)
                .map(|networks| {
                    networks
                        .iter()
                        .filter_map(|(network, endpoint)| {
                            let address = endpoint.get("IPAddress")?.as_str()?;
                            Some((network.clone(), address.to_string()))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            ports,
        }))
    }

    /// The container's CPU, as a percentage of one core, and the memory it
    /// uses, in bytes, as the engine samples them; `None` for one the
    /// engine can't say.
    pub fn stats(&self, name: &str) -> Result<(Option<f64>, Option<u64>), EngineError> {
        let answer = self.send(
            "GET",
            &format!("/containers/{name}/stats?stream=false"),
            None,
            SHORT,
        )?;
        if answer.status != 200 {
            return Ok((None, None));
        }
        let value: serde_json::Value =
            serde_json::from_str(&answer.body).unwrap_or(serde_json::Value::Null);
        let number = |pointer: &str| value.pointer(pointer).and_then(serde_json::Value::as_u64);
        let cpu = match (
            number("/cpu_stats/cpu_usage/total_usage"),
            number("/precpu_stats/cpu_usage/total_usage"),
            number("/cpu_stats/system_cpu_usage"),
            number("/precpu_stats/system_cpu_usage"),
        ) {
            (Some(now), Some(before), Some(system), Some(system_before))
                if system > system_before && before > 0 =>
            {
                let cores = number("/cpu_stats/online_cpus").unwrap_or(1).max(1);
                #[allow(clippy::cast_precision_loss)]
                let share = now.saturating_sub(before) as f64 / (system - system_before) as f64;
                #[allow(clippy::cast_precision_loss)]
                Some(share * cores as f64 * 100.0)
            }
            _ => None,
        };
        Ok((cpu, number("/memory_stats/usage")))
    }

    /// Stops container `name`, giving it ten seconds to end; one already
    /// stopped or gone is no error.
    pub fn stop(&self, name: &str) -> Result<(), EngineError> {
        let stopped = self.send("POST", &format!("/containers/{name}/stop?t=10"), None, PULL)?;
        match stopped.status {
            204 | 304 | 404 => Ok(()),
            _ => Err(refused("stopping its container", &stopped)),
        }
    }

    /// Reads what container `name` wrote, each line to `line` with the
    /// stream it came on and, when the engine gives one, its time in
    /// seconds since 1970; `since` such a time, and `follow` to keep
    /// reading until the container stops or `line` says to end. While a
    /// followed container is quiet, `line` is given `None` every half
    /// second, so a reader can end.
    pub fn logs(
        &self,
        name: &str,
        since: Option<f64>,
        follow: bool,
        line: &mut dyn FnMut(Option<Line<'_>>) -> bool,
    ) -> Result<(), EngineError> {
        let mut path = format!(
            "/containers/{name}/logs?stdout=1&stderr=1&timestamps=1&follow={}",
            u8::from(follow)
        );
        if let Some(since) = since {
            path.push_str(&format!("&since={since:.9}"));
        }
        let unreachable = |error: std::io::Error| {
            EngineError(format!("the engine at {} didn't answer: {error}", self.at))
        };
        let mut stream = self.open(&path).map_err(unreachable)?;
        let head = read_head(&mut *stream).map_err(unreachable)?;
        if head.status == 404 {
            return Err(EngineError(format!(
                "the engine holds no container `{name}`"
            )));
        }
        if head.status != 200 {
            return Err(EngineError(format!(
                "the engine refused reading its output ({})",
                head.status
            )));
        }
        let mut body = Body::new(stream, head.chunked, head.leftover);
        let mut frames = Frames::default();
        let mut buffer = [0u8; 8192];
        let deadline = Instant::now() + SHORT;
        loop {
            let read = match body.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    if follow {
                        if !line(None) {
                            return Ok(());
                        }
                        continue;
                    }
                    if Instant::now() > deadline {
                        break;
                    }
                    continue;
                }
                Err(error) => return Err(unreachable(error)),
            };
            for (output, text) in frames.push(buffer.get(..read).unwrap_or_default()) {
                if !handed(line, output, &text) {
                    return Ok(());
                }
            }
        }
        for (output, text) in frames.finish() {
            if !handed(line, output, &text) {
                return Ok(());
            }
        }
        Ok(())
    }

    /// A connection to the engine with `GET path` sent on it, for an
    /// answer read as it comes.
    fn open(&self, path: &str) -> std::io::Result<Box<dyn ReadWrite>> {
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: docker\r\nUser-Agent: jadpo\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
        );
        let mut stream: Box<dyn ReadWrite> = match &self.endpoint {
            #[cfg(unix)]
            Endpoint::Unix(path) => {
                let stream = std::os::unix::net::UnixStream::connect(path)?;
                stream.set_read_timeout(Some(QUIET))?;
                Box::new(stream)
            }
            #[cfg(not(unix))]
            Endpoint::Unix(_) => {
                return Err(std::io::Error::other(
                    "an engine's Unix socket can't be reached on this system",
                ));
            }
            Endpoint::Tcp(address) => {
                let stream = std::net::TcpStream::connect(address)?;
                stream.set_read_timeout(Some(QUIET))?;
                Box::new(stream)
            }
        };
        stream.write_all(request.as_bytes())?;
        Ok(stream)
    }

    /// Stops and removes a container; one already gone is no error.
    pub fn remove(&self, name: &str) -> Result<(), EngineError> {
        let removed = self.send(
            "DELETE",
            &format!("/containers/{name}?force=true"),
            None,
            SHORT,
        )?;
        match removed.status {
            200 | 204 | 404 => Ok(()),
            _ => Err(refused("removing its container", &removed)),
        }
    }

    /// Sends one request and reads its whole answer.
    fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
        wait: Duration,
    ) -> Result<Answer, EngineError> {
        let mut request = format!(
            "{method} {path} HTTP/1.1\r\nHost: docker\r\nUser-Agent: jadpo\r\nConnection: close\r\n"
        );
        match body {
            Some(body) => request.push_str(&format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )),
            None => request.push_str("Content-Length: 0\r\n\r\n"),
        }
        let unreachable = |error: std::io::Error| {
            EngineError(format!("the engine at {} didn't answer: {error}", self.at))
        };
        let mut raw = Vec::new();
        match &self.endpoint {
            #[cfg(unix)]
            Endpoint::Unix(path) => {
                let mut stream =
                    std::os::unix::net::UnixStream::connect(path).map_err(unreachable)?;
                stream.set_read_timeout(Some(wait)).map_err(unreachable)?;
                stream.write_all(request.as_bytes()).map_err(unreachable)?;
                stream.read_to_end(&mut raw).map_err(unreachable)?;
            }
            #[cfg(not(unix))]
            Endpoint::Unix(_) => {
                return Err(EngineError(
                    "an engine's Unix socket can't be reached on this system".to_string(),
                ));
            }
            Endpoint::Tcp(address) => {
                let mut stream = std::net::TcpStream::connect(address).map_err(unreachable)?;
                stream.set_read_timeout(Some(wait)).map_err(unreachable)?;
                stream.write_all(request.as_bytes()).map_err(unreachable)?;
                stream.read_to_end(&mut raw).map_err(unreachable)?;
            }
        }
        parse(&raw).ok_or_else(|| {
            EngineError(format!(
                "the engine at {} answered something that isn't HTTP",
                self.at
            ))
        })
    }
}

/// How long an ordinary request may take.
const SHORT: Duration = Duration::from_secs(30);
/// How long a pull may take.
const PULL: Duration = Duration::from_secs(600);
/// How long a started service has to publish its port and be healthy.
const READY: Duration = Duration::from_secs(60);

fn refused(doing: &str, answer: &Answer) -> EngineError {
    let message = serde_json::from_str::<serde_json::Value>(&answer.body)
        .ok()
        .and_then(|value| {
            value
                .get("message")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| answer.body.trim().to_string());
    EngineError(format!(
        "the engine refused {doing} ({}): {message}",
        answer.status
    ))
}

/// The member of `value` named `name` in any case, as the engine's
/// answers spell their keys (`Status`).
fn field<'v>(value: &'v serde_json::Value, name: &str) -> Option<&'v serde_json::Value> {
    value
        .as_object()?
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, member)| member)
}

/// How long a followed output may be quiet before its reader is asked
/// whether to go on.
const QUIET: Duration = Duration::from_millis(500);

/// How a container stands, as the engine says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inspected {
    pub running: bool,
    /// `created`, `running`, `restarting`, `exited`, ...
    pub status: String,
    pub exit_code: Option<i64>,
    /// Its health check's last word, for an image with one: `starting`,
    /// `healthy` or `unhealthy`.
    pub health: Option<String>,
    /// When it last started, as the engine writes it (RFC 3339).
    pub started_at: Option<String>,
    /// The image it runs, as it was created with.
    pub image: String,
    /// The command it was created with.
    pub command: Vec<String>,
    /// Its address on each network it is on.
    pub addresses: BTreeMap<String, String>,
    /// Each port published, `3000/tcp`, and the port on the machine.
    pub ports: Vec<(String, String)>,
}

/// How the gateway and its way out stand.
enum GatewayState {
    /// Both running: the gateway's address on the app's network.
    Running(String),
    Starting,
    /// Gone, stopped or running something else, and why.
    Stopped(String),
}

impl Inspected {
    /// The loopback address container port `port` is published at.
    pub fn address(&self, port: u16) -> Option<String> {
        let port = format!("{port}/tcp");
        self.ports
            .iter()
            .find(|(published, _)| *published == port)
            .map(|(_, host)| format!("http://127.0.0.1:{host}"))
    }
}

/// One line a container wrote.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line<'a> {
    pub output: Output,
    /// When, in seconds since 1970, when the engine said.
    pub at: Option<f64>,
    pub text: &'a str,
}

/// Which of a container's streams a line came on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Stdout,
    Stderr,
}

impl Output {
    pub fn word(self) -> &'static str {
        match self {
            Output::Stdout => "stdout",
            Output::Stderr => "stderr",
        }
    }
}

trait ReadWrite: Read + Write + Send {}
impl<T: Read + Write + Send> ReadWrite for T {}

/// An answer's head, read as it comes.
struct Head {
    status: u16,
    chunked: bool,
    /// What was read past the head.
    leftover: Vec<u8>,
}

fn read_head(stream: &mut dyn ReadWrite) -> std::io::Result<Head> {
    let mut raw = Vec::new();
    let mut buffer = [0u8; 1024];
    let deadline = Instant::now() + SHORT;
    let split = loop {
        if let Some(split) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
            break split;
        }
        match stream.read(&mut buffer) {
            Ok(0) => {
                return Err(std::io::Error::other(
                    "the engine closed the connection before answering",
                ));
            }
            Ok(read) => raw.extend_from_slice(buffer.get(..read).unwrap_or_default()),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) && Instant::now() < deadline => {}
            Err(error) => return Err(error),
        }
    };
    let head = String::from_utf8_lossy(raw.get(..split).unwrap_or_default()).into_owned();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|status| status.parse().ok())
        .ok_or_else(|| std::io::Error::other("the engine answered something that isn't HTTP"))?;
    let chunked = lines.any(|line| {
        line.split_once(':').is_some_and(|(name, value)| {
            name.eq_ignore_ascii_case("transfer-encoding")
                && value.trim().eq_ignore_ascii_case("chunked")
        })
    });
    Ok(Head {
        status,
        chunked,
        leftover: raw.get(split + 4..).unwrap_or_default().to_vec(),
    })
}

/// An answer's body read as it comes, a chunked one put back together.
struct Body {
    stream: Box<dyn ReadWrite>,
    chunked: bool,
    /// Bytes read from the stream not yet handed on.
    held: Vec<u8>,
    /// What is left of the chunk being read.
    left: usize,
    ended: bool,
}

impl Body {
    fn new(stream: Box<dyn ReadWrite>, chunked: bool, leftover: Vec<u8>) -> Body {
        Body {
            stream,
            chunked,
            held: leftover,
            left: 0,
            ended: false,
        }
    }

    /// More from the stream into `held`; `false` at its end.
    fn fill(&mut self) -> std::io::Result<bool> {
        let mut buffer = [0u8; 8192];
        let read = self.stream.read(&mut buffer)?;
        self.held
            .extend_from_slice(buffer.get(..read).unwrap_or_default());
        Ok(read > 0)
    }

    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.ended {
            return Ok(0);
        }
        if !self.chunked {
            if self.held.is_empty() && !self.fill()? {
                self.ended = true;
                return Ok(0);
            }
            let take = self.held.len().min(out.len());
            return Ok(self.hand(out, take));
        }
        while self.left == 0 {
            // A chunk's size line, after the last chunk's line end.
            let at_line = loop {
                if let Some(end) = self.held.windows(2).position(|window| window == b"\r\n") {
                    break end;
                }
                if !self.fill()? {
                    self.ended = true;
                    return Ok(0);
                }
            };
            let line =
                String::from_utf8_lossy(self.held.get(..at_line).unwrap_or_default()).into_owned();
            self.held.drain(..at_line + 2);
            if line.is_empty() {
                continue;
            }
            let size = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16)
                .map_err(|_| std::io::Error::other("a chunk's size isn't a number"))?;
            if size == 0 {
                self.ended = true;
                return Ok(0);
            }
            self.left = size;
        }
        if self.held.is_empty() && !self.fill()? {
            self.ended = true;
            return Ok(0);
        }
        let take = self.held.len().min(out.len()).min(self.left);
        let take = self.hand(out, take);
        self.left -= take;
        Ok(take)
    }

    /// Moves the first `take` bytes held into `out`.
    fn hand(&mut self, out: &mut [u8], take: usize) -> usize {
        match (out.get_mut(..take), self.held.get(..take)) {
            (Some(into), Some(from)) => {
                into.copy_from_slice(from);
                self.held.drain(..take);
                take
            }
            _ => 0,
        }
    }
}

/// A container's output as the engine sends it: framed by stream, each
/// frame an eight-byte header (the stream, three zeros and the frame's
/// length) and its bytes, for a container without a terminal; plain bytes
/// for one with. Each whole line is handed on.
#[derive(Default)]
struct Frames {
    held: Vec<u8>,
    /// Whether the output is framed, once its first byte says.
    framed: Option<bool>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

impl Frames {
    fn push(&mut self, bytes: &[u8]) -> Vec<(Output, String)> {
        self.held.extend_from_slice(bytes);
        let framed = *self
            .framed
            .get_or_insert_with(|| matches!(bytes.first(), Some(0..=2)));
        let mut out = Vec::new();
        if !framed {
            let held = std::mem::take(&mut self.held);
            self.split(Output::Stdout, &held, &mut out);
            return out;
        }
        while let Some(&[which, _, _, _, a, b, c, d]) = self.held.get(..8) {
            let size = u32::from_be_bytes([a, b, c, d]) as usize;
            let Some(payload) = self.held.get(8..8 + size).map(<[u8]>::to_vec) else {
                break;
            };
            self.held.drain(..8 + size);
            let output = if which == 2 {
                Output::Stderr
            } else {
                Output::Stdout
            };
            self.split(output, &payload, &mut out);
        }
        out
    }

    fn split(&mut self, output: Output, bytes: &[u8], out: &mut Vec<(Output, String)>) {
        let held = match output {
            Output::Stdout => &mut self.stdout,
            Output::Stderr => &mut self.stderr,
        };
        for byte in bytes {
            if *byte == b'\n' {
                let line = std::mem::take(held);
                let text = String::from_utf8_lossy(&line);
                out.push((output, text.trim_end_matches('\r').to_string()));
            } else {
                held.push(*byte);
            }
        }
    }

    /// What is left of each stream's last line.
    fn finish(&mut self) -> Vec<(Output, String)> {
        let mut out = Vec::new();
        for (line, output) in [
            (std::mem::take(&mut self.stdout), Output::Stdout),
            (std::mem::take(&mut self.stderr), Output::Stderr),
        ] {
            if !line.is_empty() {
                out.push((output, String::from_utf8_lossy(&line).into_owned()));
            }
        }
        out
    }
}

/// Hands `line` one line the engine wrote, its time read off its front.
fn handed(line: &mut dyn FnMut(Option<Line<'_>>) -> bool, output: Output, text: &str) -> bool {
    let (at, text) = stamped(text);
    line(Some(Line { output, at, text }))
}

/// A line the engine wrote with its time first, `2026-12-03T10:00:00.5Z
/// text`: the time in seconds since 1970 and the text.
fn stamped(line: &str) -> (Option<f64>, &str) {
    match line.split_once(' ') {
        Some((at, text)) => match seconds(at) {
            Some(at) => (Some(at), text),
            None => (None, line),
        },
        None => match seconds(line) {
            Some(at) => (Some(at), ""),
            None => (None, line),
        },
    }
}

/// An RFC 3339 time in UTC, as the engine writes one, in seconds since
/// 1970.
pub fn seconds(text: &str) -> Option<f64> {
    let text = text.strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    let mut date = date.split('-');
    let year: i64 = date.next()?.parse().ok()?;
    let month: i64 = date.next()?.parse().ok()?;
    let day: i64 = date.next()?.parse().ok()?;
    let (clock, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let mut clock = clock.split(':');
    let hour: i64 = clock.next()?.parse().ok()?;
    let minute: i64 = clock.next()?.parse().ok()?;
    let second: i64 = clock.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || year < 1970 {
        return None;
    }
    // Days from 1970 to the date, by Howard Hinnant's civil algorithm.
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = shifted.div_euclid(400);
    let of_era = shifted - era * 400;
    let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let days = era * 146_097 + of_cycle - 719_468;
    let whole = days * 86_400 + hour * 3600 + minute * 60 + second;
    let fraction: f64 = format!(
        "0.{}",
        fraction.trim_end_matches(|c: char| !c.is_ascii_digit())
    )
    .parse()
    .unwrap_or(0.0);
    #[allow(clippy::cast_precision_loss)]
    Some(whole as f64 + fraction)
}

/// An HTTP/1.1 answer read whole: its status and its body, a chunked one
/// put back together.
fn parse(raw: &[u8]) -> Option<Answer> {
    let split = raw.windows(4).position(|window| window == b"\r\n\r\n")?;
    let head = std::str::from_utf8(raw.get(..split)?).ok()?;
    let mut lines = head.split("\r\n");
    let status: u16 = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
    let chunked = lines.any(|line| {
        line.split_once(':').is_some_and(|(name, value)| {
            name.eq_ignore_ascii_case("transfer-encoding")
                && value.trim().eq_ignore_ascii_case("chunked")
        })
    });
    let rest = raw.get(split + 4..)?;
    let body = if chunked {
        let mut out = Vec::new();
        let mut at = 0;
        loop {
            let end = rest
                .get(at..)?
                .windows(2)
                .position(|window| window == b"\r\n")?
                + at;
            let size_text = std::str::from_utf8(rest.get(at..end)?).ok()?;
            let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
            at = end + 2;
            if size == 0 {
                break;
            }
            out.extend_from_slice(rest.get(at..at + size)?);
            at += size + 2;
        }
        out
    } else {
        rest.to_vec()
    };
    Some(Answer {
        status,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

/// A query value with every byte but the unreserved ones percent-escaped.
fn escape(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chunked_answer_is_put_back_together() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        let answer = parse(raw).expect("an answer");
        assert_eq!(answer.status, 200);
        assert_eq!(answer.body, "hello world");
        let plain =
            parse(b"HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\n{}").expect("an answer");
        assert_eq!((plain.status, plain.body.as_str()), (404, "{}"));
    }

    #[test]
    fn a_query_value_is_escaped() {
        assert_eq!(escape("acme/pdf"), "acme%2Fpdf");
        assert_eq!(escape("sha256:ab"), "sha256%3Aab");
    }

    #[test]
    fn docker_host_is_the_only_place_looked_when_it_is_set() {
        let missing = std::env::temp_dir().join("jadpo-no-engine.sock");
        let at = format!("unix://{}", missing.display());
        let found = find(&|name| (name == "DOCKER_HOST").then(|| at.clone()));
        assert_eq!(found.err(), Some(NoEngine { looked: at }));
    }
}
