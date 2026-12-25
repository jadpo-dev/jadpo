//! The control socket of a process that runs services (area 11,
//! "Services"; area 14, "`jadpo services`"; chunk K11b): `jadpo dev` and a
//! native deployable each listen on a Unix socket of their own, and
//! `jadpo services` asks the running process, never the container engine,
//! how its services stand, and has it start, stop or restart one, or read
//! what one wrote.
//!
//! The socket is in a folder only the app's user may change, made
//! readable and writable by that user alone, so reaching it is as
//! private as the engine's own socket. Each connection carries one
//! request, a JSON object on one line, and its answer: one JSON object a
//! line, the last `{"end": true}` for output that streams.
//!
//! | Request | Answer |
//! |---|---|
//! | `{"do": "list"}` | `{"services": [...]}` |
//! | `{"do": "start" \| "stop" \| "restart", "service": "pdfs"}` | `{"service": {...}}` |
//! | `{"do": "logs", "service": "pdfs", "since": 1764756000.0, "follow": true}` | `{"stream": "stdout", "at": ..., "line": "..."}` per line, then `{"end": true}` |
//! | `{"do": "shell", "service": "pdfs"}` | `{"container": "...", "engine": "unix:///..."}`, in `jadpo dev` only |
//!
//! Anything refused is `{"refused": "<code>", "message": "..."}`.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use serde_json::{Value, json};

use crate::services::Line;
use crate::supervisor::{Refusal, Status};

/// The variable naming the folder the control sockets are in.
pub const FOLDER_VARIABLE: &str = "JADPO_SERVICES_SOCKETS";

/// The longest path a Unix socket may have on every system Jadpo runs on.
const LONGEST_PATH: usize = 100;

/// What a process that runs services answers.
pub trait Controlled: Send + Sync {
    fn list(&self) -> Vec<Status>;
    /// `start`, `stop` or `restart` one service.
    fn act(&self, act: &str, service: &str) -> Result<Status, Refusal>;
    fn logs(
        &self,
        service: &str,
        since: Option<f64>,
        follow: bool,
        line: &mut dyn FnMut(Option<Line<'_>>) -> bool,
    ) -> Result<(), Refusal>;
    /// A service's container and its engine, for a shell in it.
    fn shell(&self, service: &str) -> Result<(String, String), Refusal>;
}

/// The folder the control sockets are in: the one [`FOLDER_VARIABLE`]
/// names, else `jadpo-services` in the system's temporary folder.
pub fn folder(var: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    match var(FOLDER_VARIABLE).filter(|folder| !folder.is_empty()) {
        Some(folder) => PathBuf::from(folder),
        None => std::env::temp_dir().join("jadpo-services"),
    }
}

/// The socket of the process whose services are on `network`: `jadpo
/// dev`'s, or a deployable's, named by a digest of the network's name,
/// since a socket's whole path must be short.
pub fn socket(folder: &Path, network: &str) -> PathBuf {
    let digest = blake3::hash(network.as_bytes()).to_hex();
    folder.join(format!("{}.sock", &digest.as_str()[..16]))
}

/// What answers one connection to a control socket, told when to stop.
#[cfg(unix)]
pub type Answer = Arc<dyn Fn(std::os::unix::net::UnixStream, &AtomicBool) + Send + Sync>;

/// A listening control socket; closed and removed when dropped.
pub struct Control {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Control {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Control")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl Control {
    /// Listens at `path` for `controlled`. A socket another process of
    /// the same app answers at is left to it; one nothing answers at is
    /// one an ended process left, and replaced.
    #[cfg(unix)]
    pub fn open(path: &Path, controlled: Arc<dyn Controlled>) -> Result<Control, String> {
        Control::answering(
            path,
            FOLDER_VARIABLE,
            Arc::new(move |stream, stop: &AtomicBool| answer(stream, &*controlled, stop)),
        )
    }

    /// Listens at `path`, in the folder `variable` names, answering each
    /// connection with `answer`, on a thread of its own: what `jadpo
    /// matter` asks a running app through too (chunk MT1). A socket
    /// another process of the same app answers at is left to it.
    #[cfg(unix)]
    pub fn answering(path: &Path, variable: &str, answer: Answer) -> Result<Control, String> {
        use std::os::unix::fs::PermissionsExt as _;
        use std::os::unix::net::{UnixListener, UnixStream};
        if path.as_os_str().len() > LONGEST_PATH {
            return Err(format!(
                "its control socket's path, `{}`, is longer than a socket's may be; set `{variable}` to a shorter folder",
                path.display()
            ));
        }
        let folder = path.parent().unwrap_or_else(|| Path::new("."));
        private_folder(folder, variable)?;
        if path.exists() {
            if UnixStream::connect(path).is_ok() {
                return Err(format!(
                    "another process of this app already answers at `{}`",
                    path.display()
                ));
            }
            let _ = std::fs::remove_file(path);
        }
        let listener = UnixListener::bind(path)
            .map_err(|error| format!("it couldn't listen at `{}`: {error}", path.display()))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|error| format!("it couldn't make `{}` private: {error}", path.display()))?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let stop = Arc::clone(&stop);
            std::thread::Builder::new()
                .name("jadpo-control".to_string())
                .spawn(move || {
                    for stream in listener.incoming() {
                        if stop.load(Ordering::SeqCst) {
                            break;
                        }
                        let Ok(stream) = stream else { continue };
                        let answer = Arc::clone(&answer);
                        let stop = Arc::clone(&stop);
                        let _ = std::thread::Builder::new()
                            .name("jadpo-control-request".to_string())
                            .spawn(move || answer(stream, &stop));
                    }
                })
                .map_err(|error| format!("its control thread couldn't start: {error}"))?
        };
        Ok(Control {
            path: path.to_path_buf(),
            stop,
            thread: Some(thread),
        })
    }

    #[cfg(not(unix))]
    pub fn open(_path: &Path, _controlled: Arc<dyn Controlled>) -> Result<Control, String> {
        Err("a control socket needs a Unix system".to_string())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        #[cfg(unix)]
        let _ = std::os::unix::net::UnixStream::connect(&self.path);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Makes `folder` when it is missing, the app's user's alone, and refuses
/// one other users can change.
#[cfg(unix)]
fn private_folder(folder: &Path, variable: &str) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder
        .create(folder)
        .map_err(|error| format!("it couldn't make `{}`: {error}", folder.display()))?;
    let mode = std::fs::metadata(folder)
        .map_err(|error| format!("it couldn't read `{}`: {error}", folder.display()))?
        .permissions()
        .mode();
    if mode & 0o022 != 0 {
        return Err(format!(
            "`{}` can be changed by other users, so its control socket isn't put there; set `{variable}` to a folder only the app's user can change",
            folder.display()
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn answer(stream: std::os::unix::net::UnixStream, controlled: &dyn Controlled, stop: &AtomicBool) {
    let Ok(reader) = stream.try_clone() else {
        return;
    };
    let mut request = String::new();
    if BufReader::new(reader).read_line(&mut request).is_err() {
        return;
    }
    let mut stream = stream;
    let mut send = |value: Value| -> bool {
        let mut line = value.to_string();
        line.push('\n');
        stream.write_all(line.as_bytes()).is_ok() && stream.flush().is_ok()
    };
    let request: Value = serde_json::from_str(&request).unwrap_or(Value::Null);
    let service = request
        .get("service")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let refused = |refusal: Refusal| json!({"refused": refusal.code, "message": refusal.message});
    match request.get("do").and_then(Value::as_str) {
        Some("list") => {
            send(json!({"services": controlled.list()}));
        }
        Some(act @ ("start" | "stop" | "restart")) => {
            send(match controlled.act(act, service) {
                Ok(status) => json!({"service": status}),
                Err(refusal) => refused(refusal),
            });
        }
        Some("logs") => {
            let since = request.get("since").and_then(Value::as_f64);
            let follow = request
                .get("follow")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut open = true;
            let read = controlled.logs(service, since, follow, &mut |line| {
                if stop.load(Ordering::SeqCst) {
                    return false;
                }
                match line {
                    // A quiet moment: a line nobody reads, so a reader
                    // that went away is noticed.
                    None => {
                        open = send(Value::Null);
                        open
                    }
                    Some(line) => {
                        open = send(json!({
                            "stream": line.output.word(),
                            "at": line.at,
                            "line": line.text,
                        }));
                        open
                    }
                }
            });
            if open {
                send(match read {
                    Ok(()) => json!({"end": true}),
                    Err(refusal) => refused(refusal),
                });
            }
        }
        Some("shell") => {
            send(match controlled.shell(service) {
                Ok((container, engine)) => json!({"container": container, "engine": engine}),
                Err(refusal) => refused(refusal),
            });
        }
        _ => {
            send(
                json!({"refused": "request_unknown", "message": "The request isn't one a control socket answers"}),
            );
        }
    }
}

/// Sends `request` to the process at `path`, handing each line of its
/// answer to `each` until it ends or `each` says to stop.
#[cfg(unix)]
pub fn ask(
    path: &Path,
    request: &Value,
    each: &mut dyn FnMut(Value) -> bool,
) -> std::io::Result<()> {
    let mut stream = std::os::unix::net::UnixStream::connect(path)?;
    let mut line = request.to_string();
    line.push('\n');
    stream.write_all(line.as_bytes())?;
    stream.flush()?;
    for line in BufReader::new(stream).lines() {
        let line = line?;
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if value.is_null() {
            continue;
        }
        if !each(value) {
            break;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
pub fn ask(
    _path: &Path,
    _request: &Value,
    _each: &mut dyn FnMut(Value) -> bool,
) -> std::io::Result<()> {
    Err(std::io::Error::other(
        "a control socket needs a Unix system",
    ))
}
