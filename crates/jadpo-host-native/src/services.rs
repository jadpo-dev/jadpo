//! Services run by Jadpo (area 11, "Running a service in a container" and
//! "Services"; chunk K11): a client of whatever container engine the
//! machine has, through the Docker-compatible API that Docker and Podman
//! both serve. Jadpo is never a container runtime: it asks the engine to
//! pull an image, make a network and start a container, and leaves
//! pulling, isolation and restart policies to it.
//!
//! Every container is created with the three settings Jadpo always
//! applies: no way out of the machine (its network is a bridge with no
//! address translation, so nothing beyond the machine answers it), never
//! privileged (and no new privileges inside it), and none of the host's
//! disk (no binds, mounts or volumes from elsewhere). Its port is
//! published on the loopback address, at a port the engine picks, which is
//! the address the connection is handed.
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
        let pulled = self.send(
            "POST",
            &format!(
                "/images/create?fromImage={}&tag={}",
                escape(&pinned.repository),
                escape(&pinned.digest)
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
    pub fn ensure_network(
        &self,
        name: &str,
        labels: &BTreeMap<String, String>,
    ) -> Result<(), EngineError> {
        let held = self.send("GET", &format!("/networks/{name}"), None, SHORT)?;
        if held.status == 200 {
            return Ok(());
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
            200 | 201 => Ok(()),
            // Made in the meantime, by another session of the same app.
            409 => Ok(()),
            _ => Err(refused("making its network", &made)),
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
    pub fn run(&self, spec: &ServiceSpec) -> Result<String, EngineError> {
        self.remove(&spec.name)?;
        let port = format!("{}/tcp", spec.port);
        let body = serde_json::json!({
            "Image": spec.image,
            "Labels": spec.labels,
            "ExposedPorts": { &port: {} },
            "HostConfig": {
                "Privileged": false,
                "SecurityOpt": ["no-new-privileges:true"],
                "Binds": [],
                "Mounts": [],
                "VolumesFrom": [],
                "NetworkMode": spec.network,
                "PortBindings": { &port: [{ "HostIp": "127.0.0.1", "HostPort": "" }] },
                "PublishAllPorts": false,
                "RestartPolicy": { "Name": "no" },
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
            let inspected = self.send(
                "GET",
                &format!("/containers/{}/json", spec.name),
                None,
                SHORT,
            )?;
            if inspected.status != 200 {
                return Err(refused("reading its container", &inspected));
            }
            let value: serde_json::Value =
                serde_json::from_str(&inspected.body).unwrap_or(serde_json::Value::Null);
            let at = |pointer: &str| value.pointer(pointer);
            if at("/State/Running") == Some(&serde_json::Value::Bool(false))
                && at("/State")
                    .and_then(|state| field(state, "status"))
                    .and_then(serde_json::Value::as_str)
                    == Some("exited")
            {
                return Err(EngineError(format!(
                    "its container stopped as it started, with exit code {}",
                    at("/State/ExitCode").map_or_else(String::new, ToString::to_string)
                )));
            }
            let published = value
                .pointer("/NetworkSettings/Ports")
                .and_then(|ports| ports.get(&port))
                .and_then(serde_json::Value::as_array)
                .and_then(|bindings| bindings.first())
                .and_then(|binding| binding.get("HostPort"))
                .and_then(serde_json::Value::as_str)
                .filter(|host| !host.is_empty())
                .map(str::to_string);
            let health = at("/State/Health")
                .and_then(|health| field(health, "status"))
                .and_then(serde_json::Value::as_str);
            if health == Some("unhealthy") {
                return Err(EngineError("its health check failed".to_string()));
            }
            if let Some(host) = published
                && matches!(health, None | Some("healthy"))
            {
                return Ok(format!("http://127.0.0.1:{host}"));
            }
            if Instant::now() > deadline {
                return Err(EngineError("it wasn't ready within a minute".to_string()));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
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
