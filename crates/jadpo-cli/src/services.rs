//! `jadpo services` (area 11, "Services"; area 14, "`jadpo services`";
//! chunk K11b): the containers the app's packages run, asked of the
//! running app through its control socket
//! ([`jadpo_host_native::control`]), never of the container engine: the
//! running `jadpo dev` of the project, or with `--deployable` a native
//! deployable running on this machine.
//!
//! - `jadpo services` (or `list`) is a table of each service: its
//!   package, image, state, health, CPU and memory, restarts and uptime.
//! - `start`, `stop` and `restart <service>` manage one; a stopped
//!   service's calls answer as a provider that is down.
//! - `logs <service>` prints what it wrote, `--since` a time or a while
//!   ago, `--follow` as it writes more.
//! - `shell <service>` opens a shell inside one, in development only,
//!   through the engine's own command line.
//!
//! ```text
//! $ jadpo services
//!   service  package     image                  state      health  cpu   memory  restarts   up
//!   pdfs     AcmePdf.v1  acme/pdf:1@sha256:4a…  ● running  –       0.4%  48 MB          0  2 h
//!
//! ✓ 1 service  1 running
//! → jadpo services logs pdfs  shows what it wrote
//! ```

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use jadpo_diag::{Decider, Diagnostic, rule};
use jadpo_host_native::control;
use jadpo_term::{Block, Cell, Environment, Fact, Json, Outcome, Screen, Symbol, Table, Token};
use serde_json::{Value, json};

use crate::run::{Call, Reply, Session};

/// What `jadpo services` does besides listing.
pub const ACTIONS: &[crate::table::Value] = &[
    crate::table::Value {
        name: "list",
        description: "Show how each service stands",
    },
    crate::table::Value {
        name: "start",
        description: "Start a stopped service",
    },
    crate::table::Value {
        name: "stop",
        description: "Stop a service until it is started",
    },
    crate::table::Value {
        name: "restart",
        description: "Start a service afresh",
    },
    crate::table::Value {
        name: "logs",
        description: "Show what a service wrote",
    },
    crate::table::Value {
        name: "shell",
        description: "Open a shell in a service, in development",
    },
];

/// The options each action takes; any other is refused rather than
/// ignored.
const OPTIONS: &[(&str, &[&str])] = &[
    ("list", &["--deployable"]),
    ("start", &["--deployable"]),
    ("stop", &["--deployable"]),
    ("restart", &["--deployable"]),
    ("logs", &["--deployable", "--follow", "--since"]),
    ("shell", &[]),
];

/// Which running app is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Whose {
    Dev,
    Deployable(String),
}

/// `jadpo services logs --follow`, until the service stops or it is
/// stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogsArgs {
    pub socket: PathBuf,
    pub service: String,
    pub since: Option<String>,
    pub json: bool,
}

/// `jadpo services shell`: the engine's command line, run in the
/// service's container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellArgs {
    /// `docker` or `podman`, found on `PATH`.
    pub program: PathBuf,
    pub arguments: Vec<String>,
    /// The variables it is given: where the engine is.
    pub variables: Vec<(String, String)>,
}

pub fn services(call: &Call) -> Reply {
    let action = call.arguments.first().map_or("list", String::as_str);
    let Some((_, allowed)) = OPTIONS.iter().find(|(name, _)| *name == action) else {
        let known: Vec<&str> = ACTIONS.iter().map(|value| value.name).collect();
        let near = jadpo_diag::nearest(action, known.iter().copied());
        return Reply::failed(arguments(
            format!("`{action}` isn't something `jadpo services` does"),
            "`jadpo services` lists the services, or manages one: `list`, `start`, `stop`, `restart`, `logs` or `shell`.".to_string(),
            match near {
                Some(near) => format!("Use `jadpo services {near}`"),
                None => "Run `jadpo services` to list them".to_string(),
            },
        ));
    };
    if let Some(given) = call
        .flags
        .iter()
        .copied()
        .chain(call.values.iter().map(|(flag, _)| *flag))
        .find(|given| !allowed.contains(given))
    {
        return Reply::failed(arguments(
            format!("`jadpo services {action}` takes no `{given}`"),
            if action == "shell" {
                "A shell inside a service is for development only, so it opens in a service the running `jadpo dev` runs, and takes nothing more.".to_string()
            } else {
                format!(
                    "`jadpo services {action}` takes {}.",
                    crate::run::either(&crate::run::quoted(allowed.iter()))
                )
            },
            format!("Run `jadpo services {action}` without `{given}`"),
        ));
    }
    let service = call.arguments.get(1);
    match (action, service) {
        ("list", Some(extra)) => {
            return Reply::failed(arguments(
                format!("`jadpo services` lists every service and takes no `{extra}`"),
                "To manage one, name what to do first: `start`, `stop`, `restart`, `logs` or `shell`.".to_string(),
                format!("Use `jadpo services logs {extra}`, or another action"),
            ));
        }
        ("list", None) => {}
        (_, None) => {
            return Reply::failed(arguments(
                format!("`jadpo services {action}` needs the service"),
                "A service is named by its connection in `app.jadpo`, as `jadpo services` lists them.".to_string(),
                format!("Run `jadpo services` to see them, then `jadpo services {action} <service>`"),
            ));
        }
        _ => {}
    }
    if call.arguments.len() > 2 {
        return Reply::failed(arguments(
            format!("`jadpo services {action}` takes one service"),
            format!("It was given `{}`.", call.arguments[2..].join(" ")),
            format!("Run `jadpo services {action}` once for each"),
        ));
    }
    let since = match call.value("--since") {
        Some(written) => match since_seconds(written, SystemTime::now()) {
            Some(_) => Some(written.to_string()),
            None => {
                return Reply::failed(arguments(
                    format!("`{written}` isn't a time `--since` reads"),
                    "`--since` takes a while ago, a number and a unit (`30s`, `10m`, `2h` or `1d`), or a time in UTC (`2026-12-03T09:30:00Z`).".to_string(),
                    "Give one such as `--since 10m`".to_string(),
                ));
            }
        },
        None => None,
    };
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return crate::fmt::project_not_found("services");
    };
    let loaded = jadpo_db::load(&root);
    let whose = match call.value("--deployable") {
        None => Whose::Dev,
        Some(name) => {
            let declared = jadpo_check::deployables::deployables(&loaded.db, loaded.project);
            if declared.get(name).is_none() {
                let names = declared.names();
                let near = jadpo_diag::nearest(name, names.iter().copied());
                let listed: Vec<String> = names.iter().map(|name| format!("`{name}`")).collect();
                return Reply::failed(arguments(
                    format!("`{name}` isn't one of the app's deployables"),
                    format!("The app's deployables are {}.", listed.join(", ")),
                    match near {
                        Some(near) => format!("Use `--deployable {near}`"),
                        None => "Name one of them with `--deployable`".to_string(),
                    },
                ));
            }
            Whose::Deployable(name.to_string())
        }
    };
    // An app whose packages run nothing has nothing to ask about.
    let runs: Vec<String> =
        jadpo_check::connections::package_connections(&loaded.db, loaded.project)
            .connections
            .iter()
            .filter(|connection| connection.reach.runs_written && connection.host.is_none())
            .map(|connection| connection.name.clone())
            .collect();
    if runs.is_empty() {
        return none_run(action, service.map(String::as_str));
    }
    let folder = control::folder(&|name| call.environment.var(name).map(str::to_string));
    let network = match &whose {
        Whose::Dev => crate::dev_services::network_name(&root),
        Whose::Deployable(name) => format!(
            "jadpo-{}",
            jadpo_codegen::workers::worker_name(loaded.project.name(&loaded.db), name)
        ),
    };
    let socket = control::socket(&folder, &network);
    let service = service.cloned().unwrap_or_default();
    match action {
        "list" => list(&socket, &whose),
        "logs" if call.flag("--follow") => {
            if let Err(reply) = reachable(&socket, &whose) {
                return *reply;
            }
            Reply::Session(Session::ServiceLogs(Box::new(LogsArgs {
                socket,
                service,
                since,
                json: false,
            })))
        }
        "logs" => logs(&socket, &whose, &service, since.as_deref()),
        "shell" => shell(&socket, &whose, &service, &call.environment),
        act => acted(&socket, &whose, act, &service),
    }
}

/// What every action says of an app whose packages run nothing.
fn none_run(action: &str, service: Option<&str>) -> Reply {
    match service {
        Some(service) if action != "list" => Reply::failed(arguments(
            format!("There is no service `{service}`: the app runs none"),
            "A service is a container a provider package's `runs:` declares, started beside the app for a connection to it, and no connection in `app.jadpo` is to such a package.".to_string(),
            "Run `jadpo services` once a connection uses a package with `runs:`".to_string(),
        )),
        _ => Reply::screen(
            Screen::new().with(Block::summary(
                Outcome::Success,
                "No services".to_string(),
                vec![Fact::plain("no connection's package runs one")],
            )),
            Json::object([("services", Json::array(Vec::<Json>::new()))]),
        ),
    }
}

// --- asking the running app --------------------------------------------------

/// The one answer to `request`, or why there is none.
fn asked(socket: &Path, whose: &Whose, request: &Value) -> Result<Value, Box<Reply>> {
    let mut answer = Value::Null;
    control::ask(socket, request, &mut |value| {
        answer = value;
        false
    })
    .map_err(|error| Box::new(Reply::failed(unreachable(&error, whose))))?;
    refused(&answer, whose)?;
    Ok(answer)
}

/// Whether the running app answers at `socket`.
fn reachable(socket: &Path, whose: &Whose) -> Result<(), Box<Reply>> {
    asked(socket, whose, &json!({"do": "list"})).map(|_| ())
}

/// The answer as a failure, when it is a refusal.
fn refused(answer: &Value, whose: &Whose) -> Result<(), Box<Reply>> {
    let Some(code) = answer.get("refused").and_then(Value::as_str) else {
        return Ok(());
    };
    let message = answer
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Err(Box::new(Reply::failed(match code {
        "unknown_service" => arguments(
            message,
            "A service is named by its connection in `app.jadpo`.".to_string(),
            "Run `jadpo services` to list them".to_string(),
        ),
        _ => unavailable(
            format!("{} couldn't do it", running(whose)),
            format!("{message}."),
            match code {
                "no_engine" => {
                    "Install and start Docker Desktop or Podman on this machine".to_string()
                }
                "not_started" => "Run `jadpo services` to see how each stands".to_string(),
                _ => "Run `jadpo services` to see how it stands, then try again".to_string(),
            },
            Decider::Human,
        ),
    })))
}

/// What is asked, in words: `jadpo dev`, or the deployable.
fn running(whose: &Whose) -> String {
    match whose {
        Whose::Dev => "`jadpo dev`".to_string(),
        Whose::Deployable(name) => format!("`{name}`"),
    }
}

/// Nothing was asked, for `error`: nothing answers at the socket, or the
/// folder it is in isn't this user's alone, so whoever answers there might
/// not be the app.
fn unreachable(error: &std::io::Error, whose: &Whose) -> Diagnostic {
    if error.kind() == std::io::ErrorKind::PermissionDenied {
        return unavailable(
            "The folder the app listens in isn't yours alone".to_string(),
            format!(
                "{error}. `jadpo services` asks only through a folder no other user can change, since whoever answers in another might not be the app."
            ),
            format!(
                "Run it as the user the app runs as, with the `{}` it was started with",
                control::FOLDER_VARIABLE
            ),
            Decider::Human,
        );
    }
    match whose {
        Whose::Dev => unavailable(
            "No `jadpo dev` is running for this project".to_string(),
            "`jadpo services` asks the running app about its services, never the container engine, and in development they run only while `jadpo dev` runs them.".to_string(),
            "Start `jadpo dev`, then run `jadpo services` again".to_string(),
            Decider::Agent,
        ),
        Whose::Deployable(name) => unavailable(
            format!("`{name}` isn't running on this machine"),
            format!(
                "`jadpo services --deployable {name}` asks the running deployable, which supervises its services, never the container engine, and nothing answers where it listens. A deployable started with another `{}` listens in that folder instead.",
                control::FOLDER_VARIABLE
            ),
            format!(
                "Run it on the machine `{name}` runs on, with the `{}` it was started with",
                control::FOLDER_VARIABLE
            ),
            Decider::Human,
        ),
    }
}

// --- list ---------------------------------------------------------------------

fn list(socket: &Path, whose: &Whose) -> Reply {
    let answer = match asked(socket, whose, &json!({"do": "list"})) {
        Ok(answer) => answer,
        Err(reply) => return *reply,
    };
    let services: Vec<Value> = answer
        .get("services")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let data = Json::object([("services", Json::array(services.iter().map(service_json)))]);
    let mut screen = Screen::new();
    let mut table = Table::new([
        "service", "package", "image", "state", "health", "cpu", "memory", "restarts", "up",
    ])
    .right(5)
    .right(6)
    .right(7)
    .right(8)
    .cut(2);
    let text = |service: &Value, key: &str| {
        service
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    for service in &services {
        table = table.row(vec![
            Cell::text(text(service, "connection")),
            Cell::text(text(service, "package")),
            Cell::muted(text(service, "image")),
            state_cell(&text(service, "state")),
            Cell::muted(
                service
                    .get("health")
                    .and_then(Value::as_str)
                    .unwrap_or("–")
                    .to_string(),
            ),
            Cell::muted(
                service
                    .get("cpu_percent")
                    .and_then(Value::as_f64)
                    .map_or_else(|| "–".to_string(), |cpu| format!("{cpu:.1}%")),
            ),
            Cell::muted(
                service
                    .get("memory_bytes")
                    .and_then(Value::as_u64)
                    .map_or_else(
                        || "–".to_string(),
                        |bytes| crate::build::size(usize::try_from(bytes).unwrap_or(usize::MAX)),
                    ),
            ),
            Cell::text(
                service
                    .get("restarts")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    .to_string(),
            ),
            Cell::muted(
                service
                    .get("uptime_s")
                    .and_then(Value::as_u64)
                    .map_or_else(|| "–".to_string(), uptime),
            ),
        ]);
    }
    screen.push(Block::Table(table));
    let alerts: Vec<String> = services
        .iter()
        .filter_map(|service| service.get("alert").and_then(Value::as_str))
        .filter(|alert| !alert.is_empty())
        .map(str::to_string)
        .collect();
    if !alerts.is_empty() {
        screen.push(Block::Alerts(alerts));
    }
    let count = |state: &str| {
        services
            .iter()
            .filter(|service| service.get("state").and_then(Value::as_str) == Some(state))
            .count()
    };
    let mut facts = vec![Fact::plain(format!("{} running", count("running")))];
    for (state, words, tone) in [
        ("stopped", "stopped", None),
        ("starting", "starting", None),
        ("restarting", "restarting", Some(Token::Warning)),
        ("failed", "failed", Some(Token::Failure)),
        ("waiting", "waiting for a person", Some(Token::Decision)),
        ("no_engine", "no engine", Some(Token::Warning)),
        ("faked", "faked", None),
    ] {
        let counted = count(state);
        if counted > 0 {
            facts.push(Fact {
                text: format!("{counted} {words}"),
                tone,
            });
        }
    }
    screen.push(
        Block::summary(
            Outcome::Success,
            match services.len() {
                1 => "1 service".to_string(),
                n => format!("{n} services"),
            },
            facts,
        )
        .with_plain_headline("services"),
    );
    if let Some(first) = services.first() {
        screen.push(Block::hint(
            format!(
                "jadpo services logs {}{}",
                text(first, "connection"),
                deployable_flag(whose)
            ),
            "shows what it wrote",
        ));
    }
    Reply::screen(screen, data)
}

fn deployable_flag(whose: &Whose) -> String {
    match whose {
        Whose::Dev => String::new(),
        Whose::Deployable(name) => format!(" --deployable {name}"),
    }
}

/// A service's state as a symbol and a word.
fn state_cell(state: &str) -> Cell {
    match state {
        "running" => Cell::state(Symbol::Running, "running"),
        "stopped" => Cell::state(Symbol::Paused, "stopped"),
        "failed" => Cell::state(Symbol::Failure, "failed"),
        "waiting" => Cell::state(Symbol::Decision, "waiting"),
        "no_engine" => Cell::state(Symbol::Warning, "no engine"),
        "faked" => Cell::state(Symbol::Skipped, "faked"),
        other => Cell::state(Symbol::Pending, other.replace('_', " ")),
    }
}

/// How long a service has run: `40 s`, `5 min`, `2 h`, `3 d`.
fn uptime(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min", seconds / 60),
        3600..86_400 => format!("{} h", seconds / 3600),
        _ => format!("{} d", seconds / 86_400),
    }
}

/// A service as `--json` gives it.
fn service_json(service: &Value) -> Json {
    let text = |key: &str| {
        service
            .get(key)
            .and_then(Value::as_str)
            .map_or(Json::Null, Json::from)
    };
    let whole = |key: &str| {
        service
            .get(key)
            .and_then(Value::as_u64)
            .and_then(|value| i64::try_from(value).ok())
            .map_or(Json::Null, Json::Int)
    };
    Json::object([
        ("service", text("connection")),
        ("package", text("package")),
        ("image", text("image")),
        ("state", text("state")),
        ("health", text("health")),
        (
            "cpu_percent",
            service
                .get("cpu_percent")
                .and_then(Value::as_f64)
                // Tenths of a per cent, as the screen gives it.
                .map_or(Json::Null, |cpu| Json::Str(format!("{cpu:.1}"))),
        ),
        ("memory_bytes", whole("memory_bytes")),
        ("restarts", whole("restarts")),
        ("uptime_s", whole("uptime_s")),
        ("address", text("address")),
        ("alert", text("alert")),
    ])
}

// --- start, stop and restart --------------------------------------------------

fn acted(socket: &Path, whose: &Whose, act: &str, service: &str) -> Reply {
    let answer = match asked(socket, whose, &json!({"do": act, "service": service})) {
        Ok(answer) => answer,
        Err(reply) => return *reply,
    };
    let status = answer.get("service").cloned().unwrap_or(Value::Null);
    let text = |key: &str| {
        status
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let state = text("state");
    let done = match act {
        "start" => "Started",
        "stop" => "Stopped",
        _ => "Restarted",
    };
    let mut rows = vec![("image".to_string(), text("image"))];
    let mut screen = Screen::new();
    if act == "stop" {
        rows.push((
            "calls".to_string(),
            "answer as a provider that is down until it starts".to_string(),
        ));
    } else if state == "running" {
        rows.insert(0, ("address".to_string(), text("address")));
        rows.push((
            "restarts".to_string(),
            status
                .get("restarts")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .to_string(),
        ));
    }
    let outcome = if act == "stop" || state == "running" {
        Outcome::Success
    } else {
        Outcome::Failure
    };
    screen.push(Block::Status {
        outcome,
        text: if outcome == Outcome::Success {
            format!("{done} `{service}`")
        } else {
            format!("`{service}` didn't start")
        },
        rows,
    });
    let alert = text("alert");
    if !alert.is_empty() {
        screen.push(Block::Alerts(vec![alert]));
    }
    if act == "stop" {
        screen.push(Block::hint(
            format!("jadpo services start {service}{}", deployable_flag(whose)),
            "starts it again",
        ));
    }
    Reply::screen(screen, Json::object([("service", service_json(&status))]))
}

// --- logs ---------------------------------------------------------------------

fn logs(socket: &Path, whose: &Whose, service: &str, since: Option<&str>) -> Reply {
    let mut request = json!({"do": "logs", "service": service, "follow": false});
    if let Some(since) = since.and_then(|since| since_seconds(since, SystemTime::now())) {
        request["since"] = json!(since);
    }
    let mut lines = Vec::new();
    let mut refusal = Value::Null;
    let read = control::ask(socket, &request, &mut |value| {
        if value.get("end").is_some() {
            return false;
        }
        if value.get("refused").is_some() {
            refusal = value;
            return false;
        }
        lines.push(value);
        true
    });
    if let Err(error) = read {
        return Reply::failed(unreachable(&error, whose));
    }
    if let Err(reply) = refused(&refusal, whose) {
        return *reply;
    }
    let data = Json::object([("lines", Json::array(lines.iter().map(line_json)))]);
    if lines.is_empty() {
        let mut facts = Vec::new();
        if let Some(since) = since {
            facts.push(Fact::plain(format!("since {since}")));
        }
        return Reply::screen(
            Screen::new().with(Block::summary(
                Outcome::Success,
                format!("`{service}` wrote nothing"),
                facts,
            )),
            data,
        );
    }
    let mut text = String::new();
    for line in &lines {
        text.push_str(line.get("line").and_then(Value::as_str).unwrap_or_default());
        text.push('\n');
    }
    Reply::raw(text, data)
}

/// One line a service wrote, as `--json` gives it.
fn line_json(line: &Value) -> Json {
    Json::object([
        (
            "stream",
            line.get("stream")
                .and_then(Value::as_str)
                .map_or(Json::Null, Json::from),
        ),
        (
            "at",
            line.get("at")
                .and_then(Value::as_f64)
                .map_or(Json::Null, |at| Json::Str(format!("{at:.3}"))),
        ),
        (
            "line",
            line.get("line")
                .and_then(Value::as_str)
                .map_or(Json::Null, Json::from),
        ),
    ])
}

/// `--since` in seconds since 1970: a while before `now`, or a time in
/// UTC.
pub(crate) fn since_seconds(written: &str, now: SystemTime) -> Option<f64> {
    if let Some(at) = jadpo_host_native::services::seconds(written) {
        return Some(at);
    }
    let unit = written.chars().last()?;
    let amount: u64 = written.get(..written.len() - 1)?.parse().ok()?;
    let seconds = match unit {
        's' => amount,
        'm' => amount.checked_mul(60)?,
        'h' => amount.checked_mul(3600)?,
        'd' => amount.checked_mul(86_400)?,
        _ => return None,
    };
    let now = now.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
    #[allow(clippy::cast_precision_loss)]
    Some(now.saturating_sub(seconds) as f64)
}

/// `jadpo services logs --follow`: what the service wrote, then each line
/// as it writes it, until it stops or the command is stopped. With
/// `--json`, each line is one envelope on one line.
pub fn follow(args: &LogsArgs, _env: &Environment) -> u8 {
    use std::io::Write as _;
    let mut request = json!({"do": "logs", "service": args.service, "follow": true});
    if let Some(since) = args
        .since
        .as_deref()
        .and_then(|since| since_seconds(since, SystemTime::now()))
    {
        request["since"] = json!(since);
    }
    let mut out = std::io::stdout();
    let mut code = 0;
    let read = control::ask(&args.socket, &request, &mut |value| {
        if value.get("end").is_some() {
            return false;
        }
        if value.get("refused").is_some() {
            let _ = writeln!(
                std::io::stderr(),
                "{}",
                value
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
            );
            code = 1;
            return false;
        }
        let written = if args.json {
            writeln!(
                out,
                "{}",
                jadpo_term::short_envelope(Some("services"), Some(line_json(&value)), &[], &())
                    .to_line()
            )
        } else {
            writeln!(
                out,
                "{}",
                value
                    .get("line")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
            )
        };
        written.is_ok() && out.flush().is_ok()
    });
    if read.is_err() {
        return 1;
    }
    code
}

// --- shell --------------------------------------------------------------------

fn shell(socket: &Path, whose: &Whose, service: &str, environment: &Environment) -> Reply {
    let answer = match asked(socket, whose, &json!({"do": "shell", "service": service})) {
        Ok(answer) => answer,
        Err(reply) => return *reply,
    };
    let field = |key: &str| {
        answer
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let (container, engine) = (field("container"), field("engine"));
    let path = environment.var("PATH").unwrap_or_default();
    let found = ["docker", "podman"].iter().find_map(|name| {
        std::env::split_paths(path)
            .map(|folder| folder.join(name))
            .find(|candidate| candidate.is_file())
            .map(|program| (*name, program))
    });
    let Some((name, program)) = found else {
        return Reply::failed(unavailable(
            format!("`jadpo services shell {service}` needs Docker's or Podman's command line"),
            "A shell inside a container is the engine's own: Jadpo runs `docker exec` or `podman exec` in it, and finds neither on `PATH`.".to_string(),
            "Install Docker Desktop or Podman, which bring their command line, and run it again".to_string(),
            Decider::Human,
        ));
    };
    let (arguments, variables) = if name == "podman" {
        (
            vec![
                "--url".to_string(),
                engine,
                "exec".to_string(),
                "-it".to_string(),
                container,
                "sh".to_string(),
            ],
            Vec::new(),
        )
    } else {
        (
            vec![
                "exec".to_string(),
                "-it".to_string(),
                container,
                "sh".to_string(),
            ],
            vec![("DOCKER_HOST".to_string(), engine)],
        )
    };
    Reply::Session(Session::ServiceShell(Box::new(ShellArgs {
        program,
        arguments,
        variables,
    })))
}

/// `jadpo services shell`: the engine's command line in the service's
/// container, owning the terminal until the shell ends; its exit code.
pub fn open_shell(args: &ShellArgs, _env: &Environment) -> u8 {
    let mut command = std::process::Command::new(&args.program);
    command.args(&args.arguments);
    for (name, value) in &args.variables {
        command.env(name, value);
    }
    match command.status() {
        Ok(status) => status
            .code()
            .and_then(|code| u8::try_from(code).ok())
            .unwrap_or(1),
        Err(_) => 1,
    }
}

// --- errors -------------------------------------------------------------------

fn arguments(message: String, reason: String, next: String) -> Diagnostic {
    Diagnostic::new(&rule::CLI_SERVICES_ARGUMENTS, message)
        .reason(reason)
        .next_for(next, Decider::Agent)
}

fn unavailable(message: String, reason: String, next: String, decider: Decider) -> Diagnostic {
    Diagnostic::new(&rule::SERVICES_UNAVAILABLE, message)
        .reason(reason)
        .next_for(next, decider)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn since_reads_a_while_ago_or_a_time() {
        let now = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        assert_eq!(since_seconds("30s", now), Some(999_970.0));
        assert_eq!(since_seconds("10m", now), Some(999_400.0));
        assert_eq!(since_seconds("2h", now), Some(992_800.0));
        assert_eq!(since_seconds("1d", now), Some(913_600.0));
        assert_eq!(
            since_seconds("2026-12-03T09:30:00Z", now),
            Some(1_796_290_200.0)
        );
        for not in ["", "10", "10w", "m", "yesterday", "-5m"] {
            assert_eq!(since_seconds(not, now), None, "{not}");
        }
    }

    #[test]
    fn uptime_is_said_in_its_largest_whole_unit() {
        assert_eq!(uptime(40), "40 s");
        assert_eq!(uptime(300), "5 min");
        assert_eq!(uptime(7300), "2 h");
        assert_eq!(uptime(3 * 86_400 + 5), "3 d");
    }
}
