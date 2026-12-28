//! A PostgreSQL server for tests (docs/compiler-runtime.md §2.7): the one
//! `JADPO_TEST_DATABASE_URL` names, or a disposable one started from the
//! machine's own PostgreSQL tools on a Unix socket in a new temporary
//! folder, with durability off. Nothing else on the machine is touched.
//!
//! [`Server::start`] finds or starts it; [`Server::url`] names a database
//! on it, for `jadpo_host_native::postgres`; [`Server::admin`] runs what
//! must run outside a transaction, such as `CREATE DATABASE`.
//! [`Server::start_on_tcp`] starts a disposable one that also listens on
//! `127.0.0.1`, with TLS on when a test gives it a certificate it made
//! (chunk 8.1n).

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// The variable naming a server to use instead of a disposable one: an
/// admin URL, on which test databases are created.
pub const DATABASE_URL_VARIABLE: &str = "JADPO_TEST_DATABASE_URL";

/// The database every server has, to connect to while creating others.
pub const ADMIN_DATABASE: &str = "postgres";

/// The superuser a disposable server is made with.
const USER: &str = "jadpo";

/// The disposable server's port: only the name of its socket file, since
/// it listens on no TCP port.
const PORT: u16 = 5432;

/// Unix socket paths are limited to about 103 bytes on macOS.
const MAX_SOCKET_PATH: usize = 100;

/// Where PostgreSQL's tools are installed when they aren't on `PATH`; a
/// `*` is a version, and the newest is used.
const INSTALLS: [&str; 5] = [
    "/Applications/Postgres.app/Contents/Versions/*/bin",
    "/usr/lib/postgresql/*/bin",
    "/opt/homebrew/opt/postgresql@*/bin",
    "/usr/local/opt/postgresql@*/bin",
    "/usr/local/pgsql/bin",
];

/// The tools a disposable server needs.
const TOOLS: [&str; 3] = ["initdb", "pg_ctl", "postgres"];

/// A server tests can create databases on. A disposable one stops, and its
/// folder is removed, when the `Server` is dropped or, failing that, when
/// the process that started it ends.
pub struct Server {
    kind: Kind,
}

enum Kind {
    /// The server `JADPO_TEST_DATABASE_URL` names.
    External { url: String },
    /// A server this process started: its socket's port, and whether it
    /// also listens on `127.0.0.1` at that port.
    Disposable {
        root: PathBuf,
        bin: PathBuf,
        watchdog: Mutex<Option<Child>>,
        port: u16,
        tcp: bool,
    },
}

impl fmt::Debug for Server {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            // Never the URL: it may hold a password.
            Kind::External { .. } => f.write_str("Server(JADPO_TEST_DATABASE_URL)"),
            Kind::Disposable { root, .. } => write!(f, "Server({})", root.display()),
        }
    }
}

/// Why no server could be had.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerError {
    /// No `JADPO_TEST_DATABASE_URL`, and no PostgreSQL tools anywhere this
    /// looks.
    NotFound,
    /// A step of starting or using the server failed.
    Failed { step: String, detail: String },
}

impl fmt::Display for ServerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ServerError::NotFound => write!(
                f,
                "no PostgreSQL server for the tests: install PostgreSQL, put initdb and \
                 pg_ctl on PATH, or set {DATABASE_URL_VARIABLE} to a server's admin URL"
            ),
            ServerError::Failed { step, detail } => {
                write!(f, "PostgreSQL for the tests: {step} failed: {detail}")
            }
        }
    }
}

impl std::error::Error for ServerError {}

fn failed(step: &str, detail: impl fmt::Display) -> ServerError {
    ServerError::Failed {
        step: step.to_string(),
        detail: detail.to_string(),
    }
}

impl Server {
    /// The server `JADPO_TEST_DATABASE_URL` names, or else a new disposable
    /// one from the PostgreSQL tools found on `PATH`, through `pg_config`,
    /// or where PostgreSQL is usually installed.
    pub fn start() -> Result<Server, ServerError> {
        Server::start_preloading(false)
    }

    /// [`Server::start`], a disposable server loading TimescaleDB when it
    /// starts, when `timescaledb` and the machine's PostgreSQL has it
    /// installed (area 5, "Time-series entities on TimescaleDB"; chunk
    /// TS1): what `jadpo dev` and `jadpo test` start for a project with a
    /// time-series entity. Without it installed the server starts all the
    /// same, and migrating says what is missing.
    pub fn start_preloading(timescaledb: bool) -> Result<Server, ServerError> {
        if let Ok(url) = std::env::var(DATABASE_URL_VARIABLE)
            && !url.trim().is_empty()
        {
            return Ok(Server {
                kind: Kind::External { url },
            });
        }
        let bin = find_tools().ok_or(ServerError::NotFound)?;
        start_disposable(bin, Listen::Socket, timescaledb)
    }

    /// A new disposable server, from the machine's PostgreSQL tools, that
    /// also listens on `127.0.0.1` at a port of its own ([`Server::tcp_port`]):
    /// with `tls`, a certificate and its key as PEM, which a test made with
    /// an authority of its own, it offers TLS with them, and otherwise none
    /// (chunk 8.1n). It takes plain connections either way.
    pub fn start_on_tcp(tls: Option<(&str, &str)>) -> Result<Server, ServerError> {
        let bin = find_tools().ok_or(ServerError::NotFound)?;
        start_disposable(bin, Listen::Tcp(tls), false)
    }

    /// The port a server [`Server::start_on_tcp`] started listens on.
    pub fn tcp_port(&self) -> Option<u16> {
        match &self.kind {
            Kind::Disposable {
                port, tcp: true, ..
            } => Some(*port),
            _ => None,
        }
    }

    /// A URL for `database` on this server over TCP, which a Worker under
    /// workerd reaches through `connect()` (chunk 8.2e): the server
    /// `JADPO_TEST_DATABASE_URL` names when it names one by a URL, as CI's
    /// does, or one [`Server::start_on_tcp`] started; `None` for one
    /// reached only through a Unix socket.
    pub fn tcp_url(&self, database: &str) -> Option<String> {
        match &self.kind {
            Kind::External { url } => {
                let url = url.trim();
                (url.starts_with("postgres://") || url.starts_with("postgresql://"))
                    .then(|| with_database(url, database))
            }
            Kind::Disposable {
                port, tcp: true, ..
            } => Some(with_database(
                &format!("postgresql://{USER}@127.0.0.1:{port}/{ADMIN_DATABASE}"),
                database,
            )),
            Kind::Disposable { .. } => None,
        }
    }

    /// A URL for `database` on this server, as `jadpo_host_native::postgres`
    /// takes it. [`ADMIN_DATABASE`] always exists.
    pub fn url(&self, database: &str) -> String {
        match &self.kind {
            Kind::External { url } => with_database(url, database),
            Kind::Disposable { root, port, .. } => format!(
                "host={} port={port} user={USER} dbname={}",
                literal(&root.to_string_lossy()),
                literal(database)
            ),
        }
    }

    /// `database` on this server as a `postgresql://` URL, the form a
    /// connection's `PostgresUrl` setting takes: what the docs check's
    /// runs are given in `DATABASE_URL` (docs/compiler-runtime.md §2.7,
    /// "Command examples"). A disposable server's socket is named in the
    /// query.
    pub fn address(&self, database: &str) -> String {
        let database = encoded(database);
        match &self.kind {
            Kind::External { url } => {
                let url = url.trim();
                let Some(scheme) = url.find("://").map(|at| at + 3) else {
                    return keywords_as_url(url, &database);
                };
                let (rest, query) = match url[scheme..].find('?') {
                    Some(at) => (&url[scheme..scheme + at], &url[scheme + at..]),
                    None => (&url[scheme..], ""),
                };
                let authority = rest.split('/').next().unwrap_or_default();
                format!("{}{authority}/{database}{query}", &url[..scheme])
            }
            Kind::Disposable { root, port, .. } => format!(
                "postgresql://{USER}@/{database}?host={}&port={port}",
                encoded_path(&root.to_string_lossy())
            ),
        }
    }

    /// Runs `sql` (statements without parameters) on the admin database,
    /// outside any transaction. It runs on a thread of its own, so it may
    /// be called from anywhere, inside a runtime or not.
    pub fn admin(&self, sql: &str) -> Result<(), ServerError> {
        let url = self.url(ADMIN_DATABASE);
        let sql = sql.to_string();
        let ran = std::thread::spawn(move || -> Result<(), String> {
            let runtime = jadpo_host_native::Runtime::new().map_err(|error| error.to_string())?;
            let store = jadpo_host_native::postgres(&url).map_err(|error| format!("{error:?}"))?;
            runtime
                .block_on(store.batch_outside_transaction(&sql))
                .map_err(|error| format!("{error:?}"))
        })
        .join()
        .map_err(|_| failed("an admin statement", "its thread panicked"))?;
        ran.map_err(|detail| failed("an admin statement", detail))
    }

    /// Whether this is the server `JADPO_TEST_DATABASE_URL` names, which
    /// outlives the process and what it leaves there.
    pub(crate) fn outlives_the_process(&self) -> bool {
        matches!(self.kind, Kind::External { .. })
    }

    /// Creates a new, empty database named after `stem` and gives its URL.
    /// The name is made unique to this process and call.
    pub fn create_database(&self, stem: &str) -> Result<String, ServerError> {
        self.new_database(stem).map(|name| self.url(&name))
    }

    /// Creates a new, empty database named after `stem` and gives its
    /// name, unique to this process and call.
    pub fn new_database(&self, stem: &str) -> Result<String, ServerError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stem: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .take(30)
            .collect();
        let name = format!(
            "jadpo_{}_{}_{stem}",
            process_tag(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        self.admin(&format!("CREATE DATABASE \"{name}\""))?;
        Ok(name)
    }
}

/// A tag for the names of the databases this process creates: the moment it
/// first asked, in seconds, and a digest of that moment and its id, so
/// processes sharing a server, one after another or at once, never give two
/// databases the same name, and a later run can tell how old one is
/// ([`tagged_at`]).
pub fn process_tag() -> &'static str {
    static TAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TAG.get_or_init(|| {
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let mut hasher = blake3::Hasher::new();
        hasher.update(&std::process::id().to_le_bytes());
        hasher.update(&since.as_nanos().to_le_bytes());
        format!(
            "{:08x}{}",
            since.as_secs(),
            &hasher.finalize().to_hex()[..8]
        )
    })
}

/// When the process that named a database started, in seconds since 1970,
/// read from the [`process_tag`] in the database's name; `None` for a name
/// without one.
pub(crate) fn tagged_at(name: &str) -> Option<u64> {
    name.split('_')
        .filter(|part| part.len() == 16 && part.bytes().all(|b| b.is_ascii_hexdigit()))
        .find_map(|part| u64::from_str_radix(&part[..8], 16).ok())
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Kind::Disposable {
            root,
            bin,
            watchdog,
            ..
        } = &self.kind
        {
            stop(bin, root);
            if let Ok(mut watchdog) = watchdog.lock()
                && let Some(mut child) = watchdog.take()
            {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

/// `url` with its database replaced by `database`, in either of libpq's
/// forms: a later `dbname` wins in both.
fn with_database(url: &str, database: &str) -> String {
    let url = url.trim();
    if url.starts_with("postgres://") || url.starts_with("postgresql://") {
        let joiner = if url.contains('?') { '&' } else { '?' };
        format!("{url}{joiner}dbname={}", encoded(database))
    } else {
        format!("{url} dbname={}", literal(database))
    }
}

/// libpq's `host=… port=… user=…` form as a `postgresql://` URL for
/// `database` (already encoded), a socket folder named in its query: the
/// form [`Server::url`] gives a disposable server, which `tools/verify.py`
/// names to every step in `JADPO_TEST_DATABASE_URL`.
fn keywords_as_url(keywords: &str, database: &str) -> String {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut chars = keywords.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let key: String =
            std::iter::from_fn(|| chars.next_if(|c| *c != '=' && !c.is_whitespace())).collect();
        if key.is_empty() {
            break;
        }
        while chars.peek().is_some_and(|c| c.is_whitespace() || *c == '=') {
            chars.next();
        }
        let mut value = String::new();
        if chars.peek() == Some(&'\'') {
            chars.next();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => value.extend(chars.next()),
                    '\'' => break,
                    other => value.push(other),
                }
            }
        } else {
            value = std::iter::from_fn(|| chars.next_if(|c| !c.is_whitespace())).collect();
        }
        found.push((key, value));
    }
    let get = |name: &str| {
        found
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    let user = get("user").map(encoded).unwrap_or_default();
    let password = get("password")
        .map(|p| format!(":{}", encoded(p)))
        .unwrap_or_default();
    let at = if user.is_empty() {
        String::new()
    } else {
        format!("{user}{password}@")
    };
    let port = get("port");
    match get("host") {
        Some(host) if host.starts_with('/') => {
            let port = port.map(|p| format!("&port={p}")).unwrap_or_default();
            format!(
                "postgresql://{at}/{database}?host={}{port}",
                encoded_path(host)
            )
        }
        host => {
            let port = port.map(|p| format!(":{p}")).unwrap_or_default();
            format!(
                "postgresql://{at}{}{port}/{database}",
                host.unwrap_or("localhost")
            )
        }
    }
}

/// `value` percent-encoded for a URL: all but letters, digits, `_` and `-`.
fn encoded(value: &str) -> String {
    value
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// A folder's path in a URL's query, its `/`s and `.`s kept.
fn encoded_path(path: &str) -> String {
    path.split('/')
        .map(|part| part.split('.').map(encoded).collect::<Vec<_>>().join("."))
        .collect::<Vec<_>>()
        .join("/")
}

/// A value in libpq's key=value form.
fn literal(value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('\'', "\\'");
    format!("'{escaped}'")
}

/// The folder holding PostgreSQL's tools: on `PATH`, then where
/// `pg_config` says, then the newest of the usual installs.
fn find_tools() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("PATH")
        && let Some(dir) = std::env::split_paths(&path).find(|dir| has_tools(dir))
    {
        return Some(dir);
    }
    if let Ok(output) = Command::new("pg_config").arg("--bindir").output()
        && output.status.success()
    {
        let dir = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
        if has_tools(&dir) {
            return Some(dir);
        }
    }
    INSTALLS.iter().find_map(|pattern| newest(pattern))
}

fn has_tools(dir: &Path) -> bool {
    TOOLS.iter().all(|tool| dir.join(tool).is_file())
}

/// Whether the PostgreSQL whose tools are in `bin` has TimescaleDB's
/// library installed, in the folder `pg_config` names for libraries or,
/// failing that, where its installs usually keep them.
fn has_timescaledb(bin: &Path) -> bool {
    let mut folders = Vec::new();
    if let Ok(output) = Command::new(bin.join("pg_config"))
        .arg("--pkglibdir")
        .output()
        && output.status.success()
    {
        folders.push(PathBuf::from(
            String::from_utf8_lossy(&output.stdout).trim(),
        ));
    }
    if let Some(prefix) = bin.parent() {
        folders.push(prefix.join("lib/postgresql"));
        folders.push(prefix.join("lib"));
    }
    folders.iter().any(|folder| {
        ["timescaledb.so", "timescaledb.dylib"]
            .iter()
            .any(|library| folder.join(library).is_file())
    })
}

/// The newest folder matching `pattern` (one `*`, a version) that has the
/// tools; a version that isn't a number, such as Postgres.app's `latest`
/// link, comes last.
fn newest(pattern: &str) -> Option<PathBuf> {
    let Some((before, after)) = pattern.split_once('*') else {
        let dir = PathBuf::from(pattern);
        return has_tools(&dir).then_some(dir);
    };
    let (parent, prefix) = before.split_at(before.rfind('/')? + 1);
    let mut found: Vec<(Vec<u64>, PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(parent).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(version) = name.strip_prefix(prefix) else {
            continue;
        };
        let dir = PathBuf::from(format!("{before}{version}{after}"));
        if has_tools(&dir) {
            let number = version
                .split('.')
                .map(|part| part.parse::<u64>().ok())
                .collect::<Option<Vec<u64>>>()
                .unwrap_or_default();
            found.push((number, dir));
        }
    }
    found.sort();
    found.pop().map(|(_, dir)| dir)
}

/// A new folder for a cluster, short enough that its socket's path fits.
fn new_root() -> Result<PathBuf, ServerError> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = format!(
        "jadpo-pg-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let socket = format!("/.s.PGSQL.{PORT}");
    let temp = std::env::temp_dir().join(&name);
    let root = if temp.as_os_str().len() + socket.len() <= MAX_SOCKET_PATH {
        temp
    } else {
        Path::new("/tmp").join(&name)
    };
    std::fs::create_dir_all(&root).map_err(|error| failed("making the server's folder", error))?;
    // Resolve links (/tmp is /private/tmp on macOS), so the path the server
    // writes is the path clients look for.
    root.canonicalize()
        .map_err(|error| failed("making the server's folder", error))
}

/// A free port on `127.0.0.1`, as the system hands one out.
fn free_port() -> Result<u16, ServerError> {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(|error| failed("finding a free port", error))
}

/// Writes `text` to `path`, readable only by its owner, as PostgreSQL
/// wants its key.
fn private(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// Where a disposable server listens: on its Unix socket only, or on
/// `127.0.0.1` too, with TLS when given a certificate and its key.
#[derive(Clone, Copy)]
enum Listen<'a> {
    Socket,
    Tcp(Option<(&'a str, &'a str)>),
}

fn start_disposable(
    bin: PathBuf,
    listen: Listen<'_>,
    timescaledb: bool,
) -> Result<Server, ServerError> {
    let root = new_root()?;
    let data = root.join("data");
    let port = match listen {
        Listen::Tcp(_) => free_port()?,
        Listen::Socket => PORT,
    };
    let run = |step: &str, command: &mut Command| -> Result<(), ServerError> {
        let output = command
            .stdin(Stdio::null())
            .output()
            .map_err(|error| failed(step, error))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(failed(
                step,
                format!(
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                ),
            ))
        }
    };
    let started = (|| {
        run(
            "initdb",
            Command::new(bin.join("initdb")).arg("-D").arg(&data).args([
                "-U",
                USER,
                "-A",
                "trust",
                "-E",
                "UTF8",
                "--locale=C",
                "--no-sync",
            ]),
        )?;
        let quoted = |path: &Path| path.to_string_lossy().replace('\'', "''");
        let listening = match listen {
            Listen::Tcp(Some((certificate, key))) => {
                let (crt, pem) = (root.join("server.crt"), root.join("server.key"));
                private(&crt, certificate)
                    .and_then(|()| private(&pem, key))
                    .map_err(|error| failed("writing the server's certificate", error))?;
                format!(
                    "listen_addresses = '127.0.0.1'\nssl = on\nssl_cert_file = '{}'\nssl_key_file = '{}'\n",
                    quoted(&crt),
                    quoted(&pem)
                )
            }
            Listen::Tcp(None) => "listen_addresses = '127.0.0.1'\n".to_string(),
            Listen::Socket => "listen_addresses = ''\n".to_string(),
        };
        // TimescaleDB is loaded as the server starts, and reports nothing
        // anywhere from a disposable server.
        let preloaded = if timescaledb && has_timescaledb(&bin) {
            "shared_preload_libraries = 'timescaledb'\ntimescaledb.telemetry_level = off\n"
        } else {
            ""
        };
        let settings = format!(
            "\n# Written by jadpo-test: a disposable server for tests.\n\
             {listening}\
             {preloaded}\
             unix_socket_directories = '{}'\n\
             port = {port}\n\
             fsync = off\n\
             synchronous_commit = off\n\
             full_page_writes = off\n\
             max_connections = 300\n",
            quoted(&root)
        );
        append(&data.join("postgresql.conf"), &settings)
            .map_err(|error| failed("configuring the server", error))?;
        run(
            "pg_ctl start",
            Command::new(bin.join("pg_ctl"))
                .arg("-D")
                .arg(&data)
                .arg("-l")
                .arg(root.join("server.log"))
                .args(["-w", "-t", "60", "start"]),
        )
    })();
    if let Err(error) = started {
        let log = std::fs::read_to_string(root.join("server.log")).unwrap_or_default();
        stop(&bin, &root);
        return Err(match error {
            ServerError::Failed { step, detail } if !log.is_empty() => ServerError::Failed {
                step,
                detail: format!("{detail}\n{log}"),
            },
            other => other,
        });
    }
    let watchdog = watchdog(&bin, &root);
    Ok(Server {
        kind: Kind::Disposable {
            root,
            bin,
            watchdog: Mutex::new(watchdog),
            port,
            tcp: matches!(listen, Listen::Tcp(_)),
        },
    })
}

fn append(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new().append(true).open(path)?;
    file.write_all(text.as_bytes())
}

/// Stops the server in `root`, if it runs, and removes the folder.
fn stop(bin: &Path, root: &Path) {
    let data = root.join("data");
    if data.join("postmaster.pid").exists() {
        let _ = Command::new(bin.join("pg_ctl"))
            .arg("-D")
            .arg(&data)
            .args(["-m", "immediate", "-w", "stop"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = std::fs::remove_dir_all(root);
}

/// A process that stops the server and removes its folder once this
/// process has ended, however it ended: a server shared by a test binary
/// lives in a static, which is never dropped. It ignores the interrupt a
/// terminal sends the whole process group, so it still cleans up after
/// Ctrl-C.
fn watchdog(bin: &Path, root: &Path) -> Option<Child> {
    let script = r#"trap '' INT HUP
while kill -0 "$0" 2>/dev/null; do sleep 1; done
"$1" -D "$2" -m immediate -w stop >/dev/null 2>&1
rm -rf "$3""#;
    Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .arg(std::process::id().to_string())
        .arg(bin.join("pg_ctl"))
        .arg(root.join("data"))
        .arg(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_replaces_the_one_an_admin_url_names() {
        assert_eq!(
            with_database("postgres://u:p@localhost:5432/postgres", "t 1"),
            "postgres://u:p@localhost:5432/postgres?dbname=t%201"
        );
        assert_eq!(
            with_database("postgresql://localhost/postgres?sslmode=disable", "t"),
            "postgresql://localhost/postgres?sslmode=disable&dbname=t"
        );
        assert_eq!(
            with_database("host=/tmp user=me", "it's"),
            "host=/tmp user=me dbname='it\\'s'"
        );
    }

    #[test]
    fn a_database_is_addressed_as_a_postgresql_url() {
        let external = |url: &str| Server {
            kind: Kind::External {
                url: url.to_string(),
            },
        };
        assert_eq!(
            external("postgresql://jadpo:jadpo@127.0.0.1:5432/postgres").address("docs_a"),
            "postgresql://jadpo:jadpo@127.0.0.1:5432/docs_a"
        );
        assert_eq!(
            external("postgres://u@db/postgres?sslmode=disable").address("t"),
            "postgres://u@db/t?sslmode=disable"
        );
        // The form a disposable server's admin URL takes.
        assert_eq!(
            external("host='/var/folders/x/T/jadpo-pg-1-0' port=5432 user=jadpo dbname='postgres'")
                .address("docs_b"),
            "postgresql://jadpo@/docs_b?host=/var/folders/x/T/jadpo-pg-1-0&port=5432"
        );
        assert_eq!(
            external("host=db.internal port=6432 user=app password='it\\'s'").address("c"),
            "postgresql://app:it%27s@db.internal:6432/c"
        );
    }

    #[test]
    fn the_newest_install_with_every_tool_is_found() {
        let root = std::env::temp_dir().join(format!("jadpo-find-{}", std::process::id()));
        for version in ["9.6", "16", "15", "latest"] {
            let bin = root.join(format!("pg{version}")).join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            for tool in TOOLS {
                std::fs::write(bin.join(tool), "").unwrap();
            }
        }
        std::fs::create_dir_all(root.join("pg17/bin")).unwrap();
        let pattern = format!("{}/pg*/bin", root.display());
        assert_eq!(newest(&pattern), Some(root.join("pg16/bin")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn nothing_found_says_how_to_get_a_server() {
        let message = ServerError::NotFound.to_string();
        assert!(message.contains("install PostgreSQL"));
        assert!(message.contains("initdb and pg_ctl on PATH"));
        assert!(message.contains(DATABASE_URL_VARIABLE));
    }
}
