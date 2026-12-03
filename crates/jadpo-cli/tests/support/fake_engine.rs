//! A container engine for the tests of services run by Jadpo (area 11,
//! "Services"; chunk K11): the part of the Docker-compatible API Jadpo
//! uses, served on a Unix socket on this machine. Starting a container
//! starts a [`FakeProvider`] in its place, published on a loopback port
//! as the engine would publish the container's, so the app's calls reach
//! something that answers. It keeps every request, so a test sees exactly
//! what Jadpo asked the engine for, and it never pulls or runs an image.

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

#[derive(Default)]
struct State {
    requests: Vec<EngineRequest>,
    /// The images it holds, by reference.
    images: Vec<String>,
    networks: Vec<String>,
    /// Each container by name: its create request's body, and the
    /// service standing in for it once started.
    containers: BTreeMap<String, (serde_json::Value, Option<FakeProvider>)>,
    /// What each started service answers every call with.
    answer: String,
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
        let socket = std::env::temp_dir().join(format!("jk11-{}-{name}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).expect("a socket");
        let state = Arc::new(Mutex::new(State {
            answer: answer.to_string(),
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
                        serve(stream, &state);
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
            .and_then(|(_, service)| service.as_ref())
            .map(FakeProvider::requests)
            .unwrap_or_default()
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
            state
                .containers
                .insert(name.clone(), (request.json(), None));
            (201, format!("{{\"Id\":\"{name}\",\"Warnings\":[]}}"), false)
        }
        ("POST", ["containers", name, "start"]) => {
            let answer = state.answer.clone();
            match state.containers.get_mut(*name) {
                Some((_, service)) => {
                    let started = FakeProvider::start();
                    for _ in 0..50 {
                        started.answer(200, &answer);
                    }
                    *service = Some(started);
                    (204, String::new(), false)
                }
                None => not_found,
            }
        }
        ("POST", ["containers", name, "stop"]) => match state.containers.get_mut(*name) {
            Some((_, service)) => {
                *service = None;
                (204, String::new(), false)
            }
            None => not_found,
        },
        ("GET", ["containers", name, "json"]) => match state.containers.get(*name) {
            Some((created, service)) => {
                let port = created["ExposedPorts"]
                    .as_object()
                    .and_then(|ports| ports.keys().next().cloned())
                    .unwrap_or_default();
                let published = service.as_ref().map_or(String::new(), |service| {
                    let host = service.url.rsplit(':').next().unwrap_or_default();
                    format!("\"{port}\":[{{\"HostIp\":\"127.0.0.1\",\"HostPort\":\"{host}\"}}]")
                });
                let running = service.is_some();
                (
                    200,
                    format!(
                        "{{\"Name\":\"/{name}\",\"State\":{{\"Status\":\"{}\",\"Running\":{running}}},\"NetworkSettings\":{{\"Ports\":{{{published}}}}}}}",
                        if running { "running" } else { "created" }
                    ),
                    false,
                )
            }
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
