//! A container engine for the tests of services run by Jadpo (area 11,
//! "Services"; chunks K11 and K11b): the part of the Docker-compatible API
//! Jadpo uses, served on a Unix socket on this machine, each connection on
//! a thread of its own. Starting a container starts a [`FakeProvider`] in
//! its place, published on a loopback port as the engine would publish
//! the container's, so the app's calls reach something that answers; a
//! test can have it write a line ([`FakeEngine::say`]) or stop as a
//! crashed process would ([`FakeEngine::crash`]). It keeps every request,
//! so a test sees exactly what Jadpo asked the engine for, and it never
//! pulls or runs an image.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use super::fake_provider::FakeProvider;

/// One request as it arrived.
#[derive(Clone, Debug)]
pub struct EngineRequest {
    pub method: String,
    /// Its path and query.
    pub path: String,
    pub body: String,
}

impl EngineRequest {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap_or(serde_json::Value::Null)
    }
}

/// One container.
struct Container {
    /// Its create request's body.
    created: serde_json::Value,
    /// The service standing in for it while it runs.
    service: Option<FakeProvider>,
    /// How it ended, once it stopped by itself.
    exited: Option<i64>,
    /// When it last started, as the engine writes it.
    started_at: Option<String>,
    /// What it wrote: its stream (1 or 2), when, in seconds since 1970,
    /// and the line.
    output: Vec<(u8, f64, String)>,
    /// Its address on each network it is on.
    addresses: BTreeMap<String, String>,
}

#[derive(Default)]
struct State {
    requests: Vec<EngineRequest>,
    /// The images it holds, by reference.
    images: Vec<String>,
    networks: Vec<String>,
    containers: BTreeMap<String, Container>,
    /// What each started service answers every call with.
    answer: String,
    /// What each started service answers each call with in its place: a
    /// service that answers with a file, as Gotenberg does (chunk C6c).
    respond: Option<super::fake_provider::RespondBytes>,
    /// The addresses given out on the networks so far.
    given: u8,
}

impl State {
    /// The next address on a network, as the engine would give one.
    fn address(&mut self) -> String {
        self.given += 1;
        format!("172.30.0.{}", self.given + 1)
    }
}

pub struct FakeEngine {
    /// `unix://<socket>`, for `DOCKER_HOST`.
    pub host: String,
    socket: PathBuf,
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FakeEngine {
    /// An engine whose services answer every call with `answer`, a JSON
    /// body. Its socket is in the system's temporary folder, since a
    /// socket's path is limited to about a hundred bytes.
    pub fn start(name: &str, answer: &str) -> FakeEngine {
        FakeEngine::starting(name, answer, None)
    }

    /// An engine whose services answer each call with what `respond`
    /// gives: its status, `Content-Type` and bytes (chunk C6c).
    pub fn responding(name: &str, respond: super::fake_provider::RespondBytes) -> FakeEngine {
        FakeEngine::starting(name, "{}", Some(respond))
    }

    fn starting(
        name: &str,
        answer: &str,
        respond: Option<super::fake_provider::RespondBytes>,
    ) -> FakeEngine {
        let socket = std::env::temp_dir().join(format!("jk11-{}-{name}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).expect("a socket");
        let state = Arc::new(Mutex::new(State {
            answer: answer.to_string(),
            respond,
            ..State::default()
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let state = Arc::clone(&state);
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Ok(stream) = stream {
                        let state = Arc::clone(&state);
                        std::thread::spawn(move || serve(stream, &state));
                    }
                }
            })
        };
        FakeEngine {
            host: format!("unix://{}", socket.display()),
            socket,
            state,
            stop,
            thread: Some(thread),
        }
    }

    /// Every request so far.
    pub fn requests(&self) -> Vec<EngineRequest> {
        self.state.lock().expect("state").requests.clone()
    }

    /// The containers it holds now, by name.
    pub fn containers(&self) -> Vec<String> {
        self.state
            .lock()
            .expect("state")
            .containers
            .keys()
            .cloned()
            .collect()
    }

    /// The networks it holds now.
    pub fn networks(&self) -> Vec<String> {
        self.state.lock().expect("state").networks.clone()
    }

    /// The calls the service standing in for container `name` received.
    pub fn calls(&self, name: &str) -> Vec<super::fake_provider::Request> {
        self.state
            .lock()
            .expect("state")
            .containers
            .get(name)
            .and_then(|container| container.service.as_ref())
            .map(FakeProvider::requests)
            .unwrap_or_default()
    }

    /// Has container `name` write `line` on its standard output.
    pub fn say(&self, name: &str, line: &str) {
        if let Some(container) = self.state.lock().expect("state").containers.get_mut(name) {
            container.output.push((1, now(), line.to_string()));
        }
    }

    /// Stops container `name` as a process that crashed would, with
    /// `code`.
    pub fn crash(&self, name: &str, code: i64) {
        if let Some(container) = self.state.lock().expect("state").containers.get_mut(name) {
            container.service = None;
            container.exited = Some(code);
        }
    }

    /// Whether container `name` is running.
    pub fn running(&self, name: &str) -> bool {
        self.state
            .lock()
            .expect("state")
            .containers
            .get(name)
            .is_some_and(|container| container.service.is_some())
    }

    /// Has the engine hold `image` as if it had been pulled, and start a
    /// container `name` of it on `network`, as `docker compose up` would.
    pub fn compose_up(&self, name: &str, image: &str, port: u16, network: &str) {
        let mut state = self.state.lock().expect("state");
        if !state.networks.iter().any(|held| held == network) {
            state.networks.push(network.to_string());
        }
        state.images.push(image.to_string());
        let started = service(&state);
        state.containers.insert(
            name.to_string(),
            Container {
                created: serde_json::json!({
                    "Image": image,
                    "ExposedPorts": { format!("{port}/tcp"): {} },
                }),
                service: Some(started),
                exited: None,
                started_at: Some(rfc3339(now())),
                output: Vec::new(),
                addresses: BTreeMap::new(),
            },
        );
    }

    /// The body container `name` was created with.
    pub fn created(&self, name: &str) -> serde_json::Value {
        self.state
            .lock()
            .expect("state")
            .containers
            .get(name)
            .map(|container| container.created.clone())
            .unwrap_or(serde_json::Value::Null)
    }

    /// Container `name`'s address on `network`.
    pub fn address(&self, name: &str, network: &str) -> Option<String> {
        self.state
            .lock()
            .expect("state")
            .containers
            .get(name)?
            .addresses
            .get(network)
            .cloned()
    }
}

impl Drop for FakeEngine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = UnixStream::connect(&self.socket);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_file(&self.socket);
    }
}

fn serve(stream: UnixStream, state: &Mutex<State>) {
    let mut reader = BufReader::new(stream.try_clone().expect("clone"));
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() || line.is_empty() {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or_default().to_string();
    let mut length = 0usize;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; length];
    let _ = reader.read_exact(&mut body);
    let body = String::from_utf8_lossy(&body).into_owned();
    let request = EngineRequest {
        method: method.clone(),
        path: path.clone(),
        body,
    };
    if method == "GET" && path.contains("/logs?") {
        state.lock().expect("state").requests.push(request);
        logs(stream, &path, state);
        return;
    }
    let (status, answer, chunked) = answer(&request, state);
    state.lock().expect("state").requests.push(request);
    let mut stream = stream;
    let reason = match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        404 => "Not Found",
        _ => "Error",
    };
    let head = if chunked {
        format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
        )
    } else {
        format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            answer.len()
        )
    };
    let _ = stream.write_all(head.as_bytes());
    if chunked {
        // A pull's progress, a line at a time, as the engine streams it.
        for piece in answer.split_inclusive('\n') {
            let _ = write!(stream, "{:x}\r\n{piece}\r\n", piece.len());
        }
        let _ = stream.write_all(b"0\r\n\r\n");
    } else {
        let _ = stream.write_all(answer.as_bytes());
    }
    let _ = stream.flush();
}

/// The engine's answer to `request`: its status, body and whether it is
/// streamed.
fn answer(request: &EngineRequest, state: &Mutex<State>) -> (u16, String, bool) {
    let mut state = state.lock().expect("state");
    let (path, query) = request.path.split_once('?').unwrap_or((&request.path, ""));
    let query: BTreeMap<String, String> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(key, value)| (key.to_string(), decode(value)))
        .collect();
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let not_found = (404, r#"{"message":"No such object"}"#.to_string(), false);
    match (request.method.as_str(), parts.as_slice()) {
        ("GET", ["_ping"]) => (200, "OK".to_string(), false),
        ("GET", ["version"]) => (
            200,
            r#"{"Version":"fake","ApiVersion":"1.43"}"#.to_string(),
            false,
        ),
        ("POST", ["images", "create"]) => {
            let from = query.get("fromImage").cloned().unwrap_or_default();
            let reference = match query.get("tag") {
                Some(tag) if tag.starts_with("sha256:") => format!("{from}@{tag}"),
                Some(tag) => format!("{from}:{tag}"),
                None => from,
            };
            // A tag no registry has, as a release whose image wasn't
            // published.
            if reference.ends_with(":unpublished") {
                return (
                    200,
                    format!(
                        "{{\"status\":\"Pulling\"}}\n{{\"error\":\"manifest for {reference} not found\"}}\n"
                    ),
                    true,
                );
            }
            state.images.push(reference);
            (
                200,
                "{\"status\":\"Pulling fs layer\"}\n{\"status\":\"Download complete\"}\n"
                    .to_string(),
                true,
            )
        }
        ("GET", ["images", rest @ ..]) if rest.last() == Some(&"json") => {
            let name = decode(&rest[..rest.len() - 1].join("/"));
            if state.images.contains(&name) {
                (
                    200,
                    format!("{{\"Id\":\"sha256:fake\",\"RepoDigests\":[\"{name}\"]}}"),
                    false,
                )
            } else {
                not_found
            }
        }
        ("GET", ["networks", name]) => {
            if state.networks.iter().any(|network| network == name) {
                (
                    200,
                    format!("{{\"Name\":\"{name}\",\"Id\":\"{name}\"}}"),
                    false,
                )
            } else {
                not_found
            }
        }
        ("POST", ["networks", "create"]) => {
            let name = request.json()["Name"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            state.networks.push(name.clone());
            (201, format!("{{\"Id\":\"{name}\"}}"), false)
        }
        ("POST", ["networks", network, "connect"]) => {
            let body = request.json();
            let name = body["Container"].as_str().unwrap_or_default().to_string();
            if !state.networks.iter().any(|held| held == network) {
                return not_found;
            }
            let address = state.address();
            match state.containers.get_mut(&name) {
                Some(container) => {
                    container.addresses.insert((*network).to_string(), address);
                    (200, String::new(), false)
                }
                None => not_found,
            }
        }
        ("DELETE", ["networks", name]) => {
            let before = state.networks.len();
            state.networks.retain(|network| network != name);
            if state.networks.len() == before {
                not_found
            } else {
                (204, String::new(), false)
            }
        }
        ("POST", ["containers", "create"]) => {
            let name = query.get("name").cloned().unwrap_or_default();
            if state.containers.contains_key(&name) {
                return (409, r#"{"message":"Conflict"}"#.to_string(), false);
            }
            let created = request.json();
            let mut addresses = BTreeMap::new();
            if let Some(network) = created["HostConfig"]["NetworkMode"].as_str() {
                addresses.insert(network.to_string(), state.address());
            }
            state.containers.insert(
                name.clone(),
                Container {
                    created,
                    service: None,
                    exited: None,
                    started_at: None,
                    output: Vec::new(),
                    addresses,
                },
            );
            (201, format!("{{\"Id\":\"{name}\",\"Warnings\":[]}}"), false)
        }
        ("POST", ["containers", name, "start"]) => {
            let started = state
                .containers
                .get(*name)
                .is_some_and(|container| container.service.is_none())
                .then(|| service(&state));
            match state.containers.get_mut(*name) {
                Some(container) if container.service.is_some() => (304, String::new(), false),
                Some(container) => {
                    container.service = started;
                    container.exited = None;
                    container.started_at = Some(rfc3339(now()));
                    container.output.push((1, now(), "listening".to_string()));
                    (204, String::new(), false)
                }
                None => not_found,
            }
        }
        ("POST", ["containers", name, "stop"]) => match state.containers.get_mut(*name) {
            Some(container) => {
                container.service = None;
                container.exited = Some(0);
                (204, String::new(), false)
            }
            None => not_found,
        },
        ("GET", ["containers", name, "json"]) => match state.containers.get(*name) {
            Some(container) => {
                let port = container.created["ExposedPorts"]
                    .as_object()
                    .and_then(|ports| ports.keys().next().cloned())
                    .unwrap_or_default();
                let mut ports = serde_json::Map::new();
                if let Some(service) = &container.service {
                    let host = service.url.rsplit(':').next().unwrap_or_default();
                    ports.insert(
                        port,
                        serde_json::json!([{"HostIp": "127.0.0.1", "HostPort": host}]),
                    );
                }
                let running = container.service.is_some();
                let status = match (running, container.exited) {
                    (true, _) => "running",
                    (false, Some(_)) => "exited",
                    (false, None) => "created",
                };
                let networks: serde_json::Map<String, serde_json::Value> = container
                    .addresses
                    .iter()
                    .map(|(network, address)| {
                        (network.clone(), serde_json::json!({ "IPAddress": address }))
                    })
                    .collect();
                (
                    200,
                    serde_json::json!({
                        "Name": format!("/{name}"),
                        "Config": {
                            "Image": container.created["Image"],
                            "Cmd": container.created["Cmd"],
                        },
                        "State": {
                            "Status": status,
                            "Running": running,
                            "ExitCode": container.exited.unwrap_or(0),
                            "StartedAt": container.started_at.clone().unwrap_or_else(|| "0001-01-01T00:00:00Z".to_string()),
                        },
                        "NetworkSettings": { "Ports": ports, "Networks": networks },
                    })
                    .to_string(),
                    false,
                )
            }
            None => not_found,
        },
        ("GET", ["containers", name, "stats"]) => match state.containers.get(*name) {
            Some(container) if container.service.is_some() => (
                200,
                serde_json::json!({
                    "cpu_stats": {
                        "cpu_usage": { "total_usage": 300_000_000u64 },
                        "system_cpu_usage": 20_000_000_000u64,
                        "online_cpus": 4,
                    },
                    "precpu_stats": {
                        "cpu_usage": { "total_usage": 290_000_000u64 },
                        "system_cpu_usage": 19_000_000_000u64,
                    },
                    "memory_stats": { "usage": 48_000_000u64 },
                })
                .to_string(),
                false,
            ),
            Some(_) => (200, "{}".to_string(), false),
            None => not_found,
        },
        ("DELETE", ["containers", name]) => {
            if state.containers.remove(*name).is_some() {
                (204, String::new(), false)
            } else {
                not_found
            }
        }
        _ => not_found,
    }
}

/// A container's output, framed by stream as the engine sends it to a
/// container without a terminal, each line with its time first; with
/// `follow=1`, each new line as it is written, until the container stops
/// or the reader goes.
fn logs(stream: UnixStream, path: &str, state: &Mutex<State>) {
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let query: BTreeMap<String, String> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(key, value)| (key.to_string(), decode(value)))
        .collect();
    let name = path
        .trim_start_matches("/containers/")
        .trim_end_matches("/logs")
        .to_string();
    let follow = query.get("follow").map(String::as_str) == Some("1");
    let since: f64 = query
        .get("since")
        .and_then(|since| since.parse().ok())
        .unwrap_or(0.0);
    let mut stream = stream;
    if !state.lock().expect("state").containers.contains_key(&name) {
        let _ = stream.write_all(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
        );
        return;
    }
    if stream
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/vnd.docker.multiplexed-stream\r\nConnection: close\r\n\r\n")
        .is_err()
    {
        return;
    }
    let mut sent = 0;
    loop {
        let (lines, running) = {
            let state = state.lock().expect("state");
            match state.containers.get(&name) {
                Some(container) => (
                    container.output.get(sent..).unwrap_or_default().to_vec(),
                    container.service.is_some(),
                ),
                None => (Vec::new(), false),
            }
        };
        sent += lines.len();
        for (which, at, line) in lines {
            if at < since {
                continue;
            }
            let payload = format!("{} {line}\n", rfc3339(at));
            let mut frame = vec![which, 0, 0, 0];
            frame.extend_from_slice(&u32::try_from(payload.len()).unwrap_or(0).to_be_bytes());
            frame.extend_from_slice(payload.as_bytes());
            if stream.write_all(&frame).is_err() {
                return;
            }
        }
        if !follow || !running {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Now, in seconds since 1970.
fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64())
}

/// A time in seconds since 1970 as the engine writes one, in UTC to the
/// nanosecond.
fn rfc3339(at: f64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let whole = at.floor() as i64;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let nanos = ((at - at.floor()) * 1e9) as u64;
    let days = whole.div_euclid(86_400);
    let seconds = whole.rem_euclid(86_400);
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z - era * 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{nanos:09}Z",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

/// A query value with its percent-escapes read.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && at + 2 < bytes.len() + 1
            && let Ok(byte) = u8::from_str_radix(text.get(at + 1..at + 3).unwrap_or(""), 16)
        {
            out.push(byte);
            at += 3;
            continue;
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A service standing in for a container as it starts: answering every
/// call with the engine's answer, or with what its `respond` gives.
fn service(state: &State) -> FakeProvider {
    let started = FakeProvider::start();
    match &state.respond {
        Some(respond) => started.respond_bytes(Arc::clone(respond)),
        None => {
            for _ in 0..50 {
                started.answer(200, &state.answer);
            }
        }
    }
    started
}
