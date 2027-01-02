//! `jadpo dev` (area 14): runs the application in the interpreter and
//! serves its routes on a local port, checking again on every save and
//! swapping in the new version when it checks cleanly; while a save has
//! errors, the last good version keeps serving. Each request it answers is
//! one line, with its request id (area 17, "The request timeline").
//!
//! The settings `config.jadpo` declares are read first, from the process's
//! environment over `.env.local`, and every one is checked against its type:
//! a missing or invalid value stops the app starting, naming the setting and
//! its variable and never the value, and a save of `.env.local` is checked
//! like a save of source (area 10, "Checking values before the app
//! starts"). Each database store opens at the address its connection's
//! `url:` setting holds; `--url` names the database instead, and a store
//! whose address no variable gives gets a database on a disposable
//! PostgreSQL started for the session, as `jadpo test` starts one; its
//! pending migrations are applied when it starts and after each save that
//! adds one, and the erasure log is replayed as it starts. With `--no-run` it
//! only checks on every save and writes
//! `build/`.
//!
//! The screen follows the CLI design language: a command header, a status
//! line saying where it listens, one line per request (id, method and
//! path, status in its colour, the failure code, the time), a muted rule
//! for each save, and errors drawn as `jadpo check` draws them. With
//! `--json`, every step is one envelope on one line.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use jadpo_diag::{Diagnostic, rule};
use jadpo_host_native::files::DiskFiles;
use jadpo_host_native::http::{AppHandler, Handler, MakeHandler, Server, WorkerThread};
use jadpo_host_native::{NativeHost, Runtime, postgres_secured};
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::Executor;
use jadpo_runtime::Host;
use jadpo_runtime::config::{ConfigValues, Mode, Variables};
use jadpo_runtime::schedules::Ticked;
use jadpo_runtime::serve::{Answered, Observer};
use jadpo_term::{
    Block, ColorChoice, Environment, Fact, Json, Outcome, Screen, Stream, Style, Token, envelope,
};
use jadpo_test::watch::{EditKind, Poller};

use crate::run::{Call, Reply, Session};

/// Where `jadpo dev` keeps every store of files, a folder each (area 16,
/// "Files"; chunk 6.4b).
pub(crate) const DEV_FILES: &str = ".jadpo/files";

/// The port `jadpo dev` listens on unless `--port` says otherwise.
pub const DEFAULT_PORT: u16 = 3000;

/// What `jadpo dev` was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevArgs {
    pub cwd: PathBuf,
    pub port: u16,
    pub url: Option<String>,
    pub no_run: bool,
    pub json: bool,
    pub choice: ColorChoice,
    /// `--fake <connection>`: keeps all its provider calls faked for this
    /// session (chunk 7.2d).
    pub fake: Vec<String>,
    /// `--sandbox <operation>`: lets it through to the sandbox for this
    /// session.
    pub sandbox: Vec<String>,
    /// `--export-telemetry`: sends the app's traces, metrics and logs to
    /// the collector `telemetry:` names, as a deployable does (chunk O1).
    pub export_telemetry: bool,
}

pub fn dev(call: &Call) -> Reply {
    match call.arguments.first().map(String::as_str) {
        None => {}
        Some("token") => return crate::dev_token::token(call),
        Some("grants") => return crate::dev_grants::grants(call),
        Some(other) => {
            return Reply::failed(
                Diagnostic::new(
                    &rule::CLI_DEV_ARGUMENTS,
                    format!("`jadpo dev` has no `{other}`"),
                )
                .reason("`jadpo dev` serves the app; `jadpo dev token <user-id>` signs a token from its local issuer, and `jadpo dev grants add <connection> --owner <id>` gives a record a fake OAuth grant.")
                .next("Run `jadpo dev`, `jadpo dev token <user-id>` or `jadpo dev grants add <connection> --owner <id>`"),
            );
        }
    }
    let port = match call.value("--port") {
        None => DEFAULT_PORT,
        Some(written) => match written.parse::<u16>() {
            Ok(port) => port,
            Err(_) => {
                return Reply::failed(
                    Diagnostic::new(
                        &rule::CLI_DEV_PORT_INVALID,
                        format!("`{written}` isn't a port"),
                    )
                    .reason("A port is a whole number from 0 to 65535; 0 lets the system choose a free one.")
                    .next(match written.rsplit_once(':') {
                        // A host and port, `localhost:8080`: the port alone.
                        Some((_, port)) if port.parse::<u16>().is_ok() => {
                            format!("Give the port alone: `--port {port}`")
                        }
                        _ => format!("Use a port such as `--port {DEFAULT_PORT}`"),
                    }),
                );
            }
        },
    };
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    if jadpo_db::find_root(&cwd).is_none() {
        return crate::fmt::project_not_found("dev");
    }
    Reply::Session(Session::Dev(Box::new(DevArgs {
        cwd,
        port,
        url: call.value("--url").map(str::to_string),
        no_run: call.flag("--no-run"),
        json: false,
        choice: ColorChoice::Auto,
        fake: call.all("--fake").into_iter().map(str::to_string).collect(),
        sandbox: call
            .all("--sandbox")
            .into_iter()
            .map(str::to_string)
            .collect(),
        export_telemetry: call.flag("--export-telemetry"),
    })))
}

/// One request answered, for its line.
struct Line {
    id: String,
    method: String,
    path: String,
    status: u16,
    code: Option<String>,
    route: Option<String>,
    millis: u128,
    /// The address the request counted as (area 10, "Client addresses").
    address: Option<String>,
    /// The fault behind a 500: what it was and where, innermost first.
    fault: Option<(String, Vec<String>)>,
    /// The calls it made outside the process (chunk 7.2d).
    calls: Vec<jadpo_runtime::capability::Logged>,
    /// Why a sign-in it answered was refused (chunk 7.3b4).
    refused: Option<jadpo_runtime::SignInRefused>,
    /// The steps its action reached under a record (chunk 7.5f).
    steps: Vec<jadpo_runtime::steps::RunSteps>,
    /// What it is flagged for (chunk E0).
    flags: crate::trace::Flags,
}

/// What the session prints, as it happens: a request answered, a
/// schedule's run or skipped tick (area 12, "Watching schedules"), or an
/// alert that has just started.
enum Event {
    Request(Line),
    Schedule {
        name: String,
        due: jadpo_runtime::schedules::Due,
    },
    Alert {
        alert: jadpo_runtime::schedules::watch::Alert,
        now: i64,
    },
    /// A mail the inbox caught (chunk 7.3c2): its id, its email and its
    /// address, never its subject or words, which may hold a sign-in code.
    Mail {
        id: String,
        email: String,
        to: String,
    },
    /// A delivery whose action reached steps under a record, as an attempt
    /// at it ended (chunk 7.5f).
    Delivery(StepsLine),
    /// An event published outward, logged in place of being sent (area
    /// 12, "Where events travel"): its id, the type it is named by
    /// outside and its connection, never its payload.
    Published {
        id: String,
        type_name: String,
        connection: String,
    },
}

/// `jadpo dev`'s stand-in for every connection that publishes events
/// outward, and for the addresses customers register: each event is logged
/// on the screen and delivered, and nothing leaves the machine (area 11, "Nothing leaves the machine in `jadpo
/// dev`").
struct PublishLog(Arc<Shared>);

impl jadpo_runtime::capability::Capability for PublishLog {
    fn call<'a>(
        &'a self,
        call: &'a jadpo_runtime::capability::Call,
    ) -> jadpo_runtime::LocalFuture<'a, jadpo_runtime::capability::Answer> {
        Box::pin(async move {
            // An event for a connection's address, or one signed for an
            // address a customer registered (area 16; chunk C1b).
            let Some(published) = jadpo_runtime::publishing::Published::from_value(&call.input)
                .or_else(|| {
                    jadpo_runtime::outgoing::Outgoing::from_value(&call.input)
                        .map(|outgoing| outgoing.published)
                })
            else {
                return jadpo_runtime::capability::Answer::Misconfigured;
            };
            if let Ok(log) = self.0.log.lock() {
                let _ = log.send(Event::Published {
                    id: published.id,
                    type_name: published.type_name,
                    connection: call.connection.clone(),
                });
            }
            jadpo_runtime::capability::Answer::Value(jadpo_value::Value::Unit)
        })
    }

    fn source(&self) -> jadpo_runtime::capability::Source {
        jadpo_runtime::capability::Source::Fake
    }

    fn catches_published(&self) -> bool {
        true
    }
}

/// A delivery's attempt with steps, for its line (chunk 7.5f).
struct StepsLine {
    id: [u8; 16],
    subscriber: String,
    state: String,
    steps: Vec<jadpo_runtime::steps::RunSteps>,
}

/// `jadpo dev`'s call log: each call kept in the log file, and each
/// delivery whose action reached steps under a record sent to the screen
/// (chunk 7.5f).
struct DevCalls {
    log: crate::dev_calls::DevLog,
    shared: Arc<Shared>,
}

impl jadpo_runtime::call_log::CallLog for DevCalls {
    fn seen(&self, seen: &jadpo_runtime::call_log::Seen<'_>) {
        self.log.seen(seen);
    }

    fn watched(&self, watched: &jadpo_runtime::call_log::Watched<'_>) {
        let mut document = watched.document.clone();
        // Each read named as the code calls it, as a request's are.
        let known = match self.shared.known.lock() {
            Ok(known) => Arc::clone(&known),
            Err(poisoned) => Arc::clone(&poisoned.into_inner()),
        };
        crate::trace::name_reads(&mut document, &|file| known.texts.get(file).cloned(), None);
        if let Some(object) = document.as_object_mut() {
            object.insert(
                "steps".to_string(),
                crate::trace::json_of(&steps_json(watched.steps)),
            );
        }
        self.shared.timelines.watched(document);
    }

    fn attempt_ended(&self, attempt: &jadpo_runtime::call_log::DeliveryAttempt<'_>) {
        self.shared
            .timelines
            .delivery(&crate::trace::delivery_document(attempt));
        if attempt.steps.is_empty() {
            return;
        }
        if let Ok(log) = self.shared.log.lock() {
            let _ = log.send(Event::Delivery(StepsLine {
                id: attempt.delivery,
                subscriber: attempt.subscriber.to_string(),
                state: attempt.state.to_string(),
                steps: attempt.steps.to_vec(),
            }));
        }
    }
}

/// The timelines a worker's host hands over, by request id (chunk E0).
type Timelines = Rc<RefCell<BTreeMap<String, Box<jadpo_runtime::timeline::Timeline>>>>;

/// What every worker reads: the version being served and where its
/// stores are.
struct Shared {
    current: Mutex<(Arc<Prepared>, Arc<ConfigValues>)>,
    generation: AtomicU64,
    urls: BTreeMap<String, String>,
    /// How each store's connection says it is secured (chunk 8.1n).
    secured: BTreeMap<String, jadpo_host_native::Security>,
    log: Mutex<Sender<Event>>,
    /// Where each request's timeline is kept (chunk E0).
    timelines: crate::trace::DevTimelines,
    /// The queries no index serves in the version being served, which a
    /// request's line is flagged for running (area 17, "What gets
    /// flagged").
    known: Mutex<Arc<crate::trace::Known>>,
}

/// A worker's view of the program: the version it last served, rebuilt
/// when a save swaps in a new one.
struct Current {
    shared: Arc<Shared>,
    program: RefCell<Option<(u64, Rc<Program>)>>,
}

/// The project version being served now, poisoned or not.
fn lock_current(shared: &Shared) -> Arc<Prepared> {
    match shared.current.lock() {
        Ok(current) => Arc::clone(&current.0),
        Err(poisoned) => Arc::clone(&poisoned.into_inner().0),
    }
}

impl Current {
    fn program(&self) -> Rc<Program> {
        let generation = self.shared.generation.load(Ordering::SeqCst);
        if let Some((seen, program)) = &*self.program.borrow()
            && *seen == generation
        {
            return Rc::clone(program);
        }
        let (prepared, values) = match self.shared.current.lock() {
            Ok(current) => (Arc::clone(&current.0), Arc::clone(&current.1)),
            Err(poisoned) => {
                let current = poisoned.into_inner();
                (Arc::clone(&current.0), Arc::clone(&current.1))
            }
        };
        let program = Rc::new(Program::new(prepared).with_config(&values));
        *self.program.borrow_mut() = Some((generation, Rc::clone(&program)));
        program
    }
}

/// What `jadpo dev` hears from the runtime's server handler (chunk 6.9),
/// which serves the application as a deployable does: a line for each
/// request it answers, each schedule's run or skipped tick, and each alert
/// the tick raised.
struct Lines {
    /// The timelines this worker's host handed over, by request id.
    timelines: Timelines,
    shared: Arc<Shared>,
    /// The schedules whose paused skip was printed, so a paused one prints
    /// once, not on every tick, until it runs again.
    paused: RefCell<std::collections::BTreeSet<String>>,
}

impl Lines {
    fn send(&self, events: Vec<Event>) {
        if let Ok(log) = self.shared.log.lock() {
            for event in events {
                let _ = log.send(event);
            }
        }
    }
}

impl Observer for Lines {
    fn answered(&self, answered: &Answered<'_>) {
        let (request, response) = (answered.request, answered.response);
        // Its timeline, kept for `jadpo trace` (chunk E0).
        let known = match self.shared.known.lock() {
            Ok(known) => Arc::clone(&known),
            Err(poisoned) => Arc::clone(&poisoned.into_inner()),
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| {
                i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
            });
        let id = response.header("x-request-id").unwrap_or_default();
        let timeline = self.timelines.borrow_mut().remove(id);
        // What `jadpo test new --from` replays it with (chunk E0c).
        if let Some(captured) = timeline
            .as_deref()
            .and_then(|timeline| crate::capture::document(answered, timeline))
        {
            self.shared.timelines.captured(&captured);
        }
        let document = timeline.as_deref().and_then(|timeline| {
            crate::trace::request_document(
                answered,
                timeline,
                &known,
                now,
                steps_json(&response.steps),
            )
        });
        let flags = match document {
            Some((document, flags)) => {
                self.shared.timelines.request(&document);
                // The request whole, with its values, for `jadpo watch`
                // (chunk E6).
                if let Some(timeline) = timeline.as_deref() {
                    self.shared
                        .timelines
                        .watched(crate::watching::request_run(document, timeline));
                }
                flags
            }
            None => crate::trace::Flags::default(),
        };
        self.send(vec![Event::Request(Line {
            flags,
            id: response
                .header("x-request-id")
                .unwrap_or_default()
                .to_string(),
            // A socket's message, and its `opened:` and `closed:`, are
            // each a request of its own (area 7, "WebSockets"), shown with
            // the route's own word.
            method: if request.socket.on_socket() {
                jadpo_std::http::WEBSOCKET.to_string()
            } else {
                request.method.clone()
            },
            path: request.path.clone(),
            status: response.status,
            code: response.code.clone(),
            route: response.route.as_deref().map(str::to_string),
            millis: u128::from(answered.ms),
            address: response.client.clone(),
            fault: response.fault.as_ref().map(|fault| {
                (
                    fault.kind.classification().to_string(),
                    jadpo_runtime::deployable::request_stack(answered, fault),
                )
            }),
            calls: response.calls.clone(),
            refused: response.refused.clone(),
            steps: response.steps.clone(),
        })]);
    }

    /// A line for each run, and for each alert the tick raised (chunk
    /// 6.2b; raised by the tick since chunk 6.9).
    fn ticked(&self, program: &dyn Executor, ticked: &Ticked, now: i64, _ms: u64) {
        let Some(plan) = program.plan().schedules() else {
            return;
        };
        let name = |key: &str| {
            plan.schedule(key)
                .map_or_else(|| key.to_string(), |schedule| schedule.name.clone())
        };
        let mut events = Vec::new();
        for due in &ticked.due {
            // A paused schedule's skipped ticks print once.
            let skipped_paused = matches!(
                due.ran,
                jadpo_runtime::schedules::Ran::Skipped(jadpo_runtime::schedules::Skipped::Paused)
            );
            if skipped_paused && !self.paused.borrow_mut().insert(due.schedule.clone()) {
                continue;
            }
            if !skipped_paused {
                self.paused.borrow_mut().remove(&due.schedule);
            }
            events.push(Event::Schedule {
                name: name(&due.schedule),
                due: due.clone(),
            });
        }
        for alert in &ticked.raised {
            events.push(Event::Alert {
                alert: alert.clone(),
                now,
            });
        }
        self.send(events);
    }
}

/// Writes to the session's streams.
struct Out<'a> {
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
    style: Style,
    err_style: Style,
    json: bool,
}

impl Out<'_> {
    fn screen(&mut self, screen: Screen) {
        let _ = self.out.write_all(screen.render(&self.style).as_bytes());
        let _ = self.out.flush();
    }

    fn json(&mut self, data: Json, diagnostics: &[Diagnostic], sources: &BTreeMap<String, String>) {
        let _ = self.out.write_all(
            envelope(Some("dev"), Some(data), diagnostics, sources)
                .to_line()
                .as_bytes(),
        );
        let _ = self.out.flush();
    }

    fn paint(&self, token: Token, text: &str) -> String {
        token.painted(text, &self.style)
    }

    fn event(&mut self, event: &Event) {
        match event {
            Event::Request(line) => self.line(line),
            Event::Schedule { name, due } => self.schedule(name, due),
            Event::Mail { id, email, to } => self.mail(id, email, to),
            Event::Alert { alert, now } => {
                let (text, data) = crate::schedules::dev_alert(alert, *now);
                if self.json {
                    self.json(data, &[], &BTreeMap::new());
                } else {
                    self.screen(Screen::new().with(Block::Alerts(vec![text])));
                }
            }
            Event::Delivery(line) => self.delivery(line),
            Event::Published {
                id,
                type_name,
                connection,
            } => self.published(id, type_name, connection),
        }
    }

    /// An event published outward (area 12, "Where events travel"), as a
    /// mail the inbox caught is: the end of its id, `publish` and its
    /// type, `logged` in success's colour, and the connection it would
    /// have left through, muted.
    fn published(&mut self, id: &str, type_name: &str, connection: &str) {
        if self.json {
            let data = Json::object([
                ("event", "published".into()),
                ("id", Json::from(id)),
                ("type", Json::from(type_name)),
                ("connection", Json::from(connection)),
            ]);
            self.json(data, &[], &BTreeMap::new());
            return;
        }
        let state = if self.style.mode == jadpo_term::Mode::Rich {
            self.paint(
                Token::Success,
                &format!(
                    "{} logged",
                    jadpo_term::Symbol::Success.text(self.style.symbols)
                ),
            )
        } else {
            self.paint(Token::Success, "logged")
        };
        let short: String = id.chars().filter(char::is_ascii_hexdigit).collect();
        let short = short
            .get(short.len().saturating_sub(8)..)
            .unwrap_or_default();
        let label = format!("publish {type_name}");
        let to = self.paint(Token::Muted, &format!("to {connection}"));
        let text = format!("{short:<8}  {label:<34} {state}   {to}\n");
        let _ = self.out.write_all(text.as_bytes());
        let _ = self.out.flush();
    }

    /// A delivery whose action reached steps under a record (chunk 7.5f):
    /// its id where a request has its request id, the subscriber, how the
    /// attempt left it as a symbol and a word in its colour, then each
    /// step, and the command that shows it when it needs an operator.
    fn delivery(&mut self, line: &StepsLine) {
        let id = jadpo_runtime::deliveries::short(&line.id);
        let (symbol, token, word) = attempt_state(&line.state);
        if self.json {
            let data = Json::object([
                ("event", "delivery".into()),
                (
                    "delivery",
                    Json::from(jadpo_value::encoding::to_hex(&line.id)),
                ),
                ("subscriber", Json::from(line.subscriber.as_str())),
                ("state", Json::from(line.state.as_str())),
                ("steps", steps_json(&line.steps)),
            ]);
            self.json(data, &[], &BTreeMap::new());
            return;
        }
        let state = if self.style.mode == jadpo_term::Mode::Rich {
            self.paint(
                token,
                &format!("{} {word}", symbol.text(self.style.symbols)),
            )
        } else {
            self.paint(token, word)
        };
        let label = format!("subscriber {}", line.subscriber);
        let mut text = format!("{id}  {label:<34} {state}\n");
        let paint = |token: Token, text: &str| self.paint(token, text);
        for run in &line.steps {
            for shown in &run.steps {
                text.push_str(&step_line(shown, &paint));
            }
        }
        if matches!(
            line.state.as_str(),
            "failed" | "outcome_unknown" | "diverged"
        ) {
            let command = format!("jadpo deliveries show {id}");
            text.push_str(&if self.style.mode == jadpo_term::Mode::Rich {
                format!(
                    "  {}\n",
                    self.paint(
                        Token::Accent,
                        &format!(
                            "{} {command}",
                            jadpo_term::Symbol::Next.text(self.style.symbols)
                        )
                    )
                )
            } else {
                format!("  next: {command}\n")
            });
        }
        let _ = self.out.write_all(text.as_bytes());
        let _ = self.out.flush();
    }

    /// A schedule's run: its trace's id where a request has its request
    /// id, the schedule where a request has its method and path, its
    /// outcome as a symbol and a word in its colour where a request has
    /// its status, what it emitted or why it failed, then its time.
    fn schedule(&mut self, name: &str, due: &jadpo_runtime::schedules::Due) {
        use jadpo_runtime::schedules::Ran;
        let (detail, data) = crate::schedules::dev_line(name, due);
        if self.json {
            self.json(data, &[], &BTreeMap::new());
            return;
        }
        let id: String = due
            .trace
            .as_deref()
            .and_then(|trace| trace.get(3..11))
            .map_or_else(|| " ".repeat(8), str::to_string);
        let (symbol, token, word) = match due.ran {
            Ran::Succeeded { .. } => (jadpo_term::Symbol::Success, Token::Success, "succeeded"),
            Ran::Failed { .. } => (jadpo_term::Symbol::Failure, Token::Failure, "failed"),
            Ran::Skipped(_) => (jadpo_term::Symbol::Skipped, Token::Muted, "skipped"),
        };
        let state = if self.style.mode == jadpo_term::Mode::Rich {
            self.paint(
                token,
                &format!("{} {word}", symbol.text(self.style.symbols)),
            )
        } else {
            self.paint(token, word)
        };
        let label = format!("schedule {name}");
        let time = match due.ran {
            Ran::Skipped(_) => String::new(),
            _ => format!(
                "   {}",
                self.paint(
                    Token::Muted,
                    &crate::schedules::dev_duration(due.duration_ms())
                )
            ),
        };
        let text = format!("{id}  {label:<34} {state} {detail}{time}\n");
        let _ = self.out.write_all(text.as_bytes());
        let _ = self.out.flush();
    }

    /// A caught mail: its id where a request has its request id, its
    /// email where a request has its method and path, then where it went.
    fn mail(&mut self, id: &str, email: &str, to: &str) {
        if self.json {
            let data = Json::object([
                ("event", "mail".into()),
                ("id", Json::from(id)),
                ("email", Json::from(email)),
                ("to", Json::from(to)),
            ]);
            self.json(data, &[], &BTreeMap::new());
            return;
        }
        let state = if self.style.mode == jadpo_term::Mode::Rich {
            self.paint(
                Token::Success,
                &format!(
                    "{} caught",
                    jadpo_term::Symbol::Success.text(self.style.symbols)
                ),
            )
        } else {
            self.paint(Token::Success, "caught")
        };
        let label = format!("email {email}");
        let to = self.paint(Token::Muted, &format!("to {to}"));
        let text = format!("{id:<8}  {label:<34} {state}   {to}\n");
        let _ = self.out.write_all(text.as_bytes());
        let _ = self.out.flush();
    }

    fn line(&mut self, line: &Line) {
        if self.json {
            let data = Json::object([
                ("event", "request".into()),
                ("requestId", Json::from(line.id.as_str())),
                ("method", Json::from(line.method.as_str())),
                ("path", Json::from(line.path.as_str())),
                (
                    "route",
                    line.route.as_deref().map_or(Json::Null, Json::from),
                ),
                ("status", Json::from(line.status as usize)),
                ("code", line.code.as_deref().map_or(Json::Null, Json::from)),
                ("ms", Json::from(line.millis as usize)),
                (
                    "address",
                    line.address.as_deref().map_or(Json::Null, Json::from),
                ),
                ("steps", steps_json(&line.steps)),
                (
                    "flags",
                    Json::object([
                        ("queries", Json::from(line.flags.queries)),
                        (
                            "unindexed",
                            Json::array(line.flags.unindexed.iter().map(String::as_str)),
                        ),
                    ]),
                ),
                (
                    "calls",
                    Json::array(line.calls.iter().map(|call| {
                        Json::object([
                            (
                                "call",
                                Json::from(format!("{}.{}", call.connection, call.operation)),
                            ),
                            ("source", Json::from(call.source.word())),
                            ("ended", Json::from(ended_word(&call.ended))),
                        ])
                    })),
                ),
                (
                    "refused",
                    line.refused.as_ref().map_or(Json::Null, |refused| {
                        Json::object([
                            ("reason", Json::from(refused.reason)),
                            (
                                "failure",
                                refused.failure.as_deref().map_or(Json::Null, Json::from),
                            ),
                        ])
                    }),
                ),
                (
                    "fault",
                    line.fault.as_ref().map_or(Json::Null, |(kind, frames)| {
                        Json::object([
                            ("classification", Json::from(kind.as_str())),
                            ("frames", Json::array(frames.iter().map(String::as_str))),
                        ])
                    }),
                ),
            ]);
            self.json(data, &[], &BTreeMap::new());
            return;
        }
        let short_id: String = line.id.chars().take(8).collect();
        let request = format!("{} {}", line.method, shorten(&line.path));
        let token = match line.status {
            200..=399 => Token::Success,
            400..=499 => Token::Warning,
            _ => Token::Failure,
        };
        let status = self.paint(token, &line.status.to_string());
        let code = line
            .code
            .as_deref()
            .map_or_else(String::new, |code| format!(" {code}"));
        let time = self.paint(Token::Muted, &format!("{} ms", line.millis));
        let address = line.address.as_deref().map_or_else(String::new, |address| {
            format!("   {}", self.paint(Token::Muted, address))
        });
        // Several queries, or one no index serves (area 17, "What gets
        // flagged"; chunk E0).
        let flagged = if line.flags.any() {
            let symbol = jadpo_term::Symbol::Warning.text(self.style.symbols);
            let words = if self.style.mode == jadpo_term::Mode::Rich {
                format!("{symbol} {}", line.flags.words())
            } else {
                line.flags.words()
            };
            format!("   {}", self.paint(Token::Warning, &words))
        } else {
            String::new()
        };
        let mut text =
            format!("{short_id}  {request:<34} {status}{code}   {time}{flagged}{address}\n");
        // Each call it made, as a muted line of its trace (chunk 7.2d),
        // only a failed one in its colour; a step's call as its step, below.
        for call in line.calls.iter().filter(|call| call.step.is_none()) {
            let ended = ended_word(&call.ended);
            let word = match &call.ended {
                jadpo_runtime::capability::Ended::Answered => self.paint(Token::Muted, &ended),
                _ => self.paint(Token::Failure, &ended),
            };
            text.push_str(&format!(
                "  {} {}\n",
                self.paint(
                    Token::Muted,
                    &format!(
                        "└─ {}.{} · {} ·",
                        call.connection,
                        call.operation,
                        call.source.word()
                    )
                ),
                word
            ));
        }
        // Each step its action reached under a record, with what became of
        // it (chunk 7.5f).
        for run in &line.steps {
            for shown in &run.steps {
                text.push_str(&step_line(shown, &|token, text| self.paint(token, text)));
            }
        }
        // Why a sign-in was refused, which the person was never told
        // (area 8, "Events"): a muted line of its trace, the reason in
        // the colour of the refusal's status.
        if let Some(refused) = &line.refused {
            text.push_str(&refusal_line(refused, &|token, text| {
                self.paint(token, text)
            }));
        }
        if let Some((kind, frames)) = &line.fault {
            text.push_str(&format!(
                "  {} {kind}\n",
                self.paint(Token::Failure, "fault")
            ));
            for frame in frames {
                text.push_str(&format!("    {}\n", self.paint(Token::Muted, frame)));
            }
        }
        let _ = self.out.write_all(text.as_bytes());
        let _ = self.out.flush();
    }
}

/// A sign-in refusal's line under its request: `└─ sign-in refused ·
/// refused_by_app · SignUpClosed`, the reason painted as a warning.
fn refusal_line(
    refused: &jadpo_runtime::SignInRefused,
    paint: &dyn Fn(Token, &str) -> String,
) -> String {
    let failure = refused
        .failure
        .as_deref()
        .map_or_else(String::new, |failure| {
            format!(" {}", paint(Token::Muted, &format!("· {failure}")))
        });
    format!(
        "  {} {}{failure}\n",
        paint(Token::Muted, "└─ sign-in refused ·"),
        paint(Token::Warning, refused.reason),
    )
}

/// A step under its request or delivery (chunk 7.5f): `└─ step 2 ·
/// pay.subscriptions.create · generated · in doubt`, muted but for what
/// went wrong, in its colour. Its place, operation, where its answer came
/// from and what became of it; never its request, answer or key.
fn step_line(shown: &jadpo_runtime::steps::Shown, paint: &dyn Fn(Token, &str) -> String) -> String {
    use jadpo_runtime::capability::Source;
    use jadpo_runtime::steps::StepState;
    let mut trace = format!("└─ step {} · {} ·", shown.position, shown.operation);
    if let Some(source) = shown.source.filter(|source| *source != Source::Replayed)
        && shown.state != StepState::Replayed
    {
        trace.push_str(&format!(" {} ·", source.word()));
    }
    let word = match &shown.state {
        StepState::Recorded => paint(Token::Warning, "recorded"),
        StepState::Sent => paint(Token::Warning, "sent"),
        StepState::Replayed => paint(Token::Muted, "replayed"),
        StepState::Answered => paint(Token::Muted, "answered"),
        StepState::Failed(code) => paint(Token::Failure, code),
        StepState::InDoubt => paint(Token::Warning, "in doubt"),
        StepState::Diverged => paint(Token::Decision, "diverged"),
        StepState::OutcomeUnknown => paint(Token::Decision, "outcome unknown"),
    };
    format!("  {} {word}\n", paint(Token::Muted, &trace))
}

/// The steps runs reached, as `--json` gives them (chunk 7.5f).
pub(crate) fn steps_json(runs: &[jadpo_runtime::steps::RunSteps]) -> Json {
    Json::array(runs.iter().flat_map(|run| {
        run.steps.iter().map(|shown| {
            Json::object([
                ("action", Json::from(run.action.as_str())),
                ("step", Json::from(shown.position as usize)),
                ("operation", Json::from(shown.operation.as_str())),
                ("state", Json::from(shown.state.word())),
                // The states it was under way in first (chunk E2).
                (
                    "trail",
                    Json::array(shown.trail.iter().map(|state| Json::from(state.word()))),
                ),
                (
                    "code",
                    match &shown.state {
                        jadpo_runtime::steps::StepState::Failed(code) => Json::from(code.as_str()),
                        _ => Json::Null,
                    },
                ),
                (
                    "source",
                    shown
                        .source
                        .map_or(Json::Null, |source| Json::from(source.word())),
                ),
            ])
        })
    }))
}

/// How a delivery's line says the state an attempt left it in: its
/// symbol, colour and word (chunk 7.5f).
pub(crate) fn attempt_state(state: &str) -> (jadpo_term::Symbol, Token, &'static str) {
    use jadpo_term::Symbol;
    match state {
        "succeeded" => (Symbol::Success, Token::Success, "succeeded"),
        "failed" => (Symbol::Failure, Token::Failure, "failed"),
        "outcome_unknown" => (Symbol::Decision, Token::Decision, "outcome unknown"),
        "diverged" => (Symbol::Decision, Token::Decision, "diverged"),
        // Tried again after a wait, or given back to run again at once.
        "pending" => (Symbol::Pending, Token::Warning, "retrying"),
        _ => (Symbol::Pending, Token::Muted, "pending"),
    }
}

/// How a call ended, as a request line says it.
pub(crate) fn ended_word(ended: &jadpo_runtime::capability::Ended) -> String {
    use jadpo_runtime::capability::Ended;
    match ended {
        Ended::InFlight => "in flight".to_string(),
        Ended::Answered => "answered".to_string(),
        Ended::Failed(code) => code.clone(),
        Ended::Unavailable => "unavailable".to_string(),
        Ended::Unknown => "outcome unknown".to_string(),
        Ended::Misconfigured => "misconfigured".to_string(),
        Ended::Refused => "refused".to_string(),
    }
}

/// A path as a request line shows it: a long segment, such as an id, cut
/// to its first four characters (`/todos/0192…/complete`).
pub(crate) fn shorten(path: &str) -> String {
    path.split('/')
        .map(|segment| {
            if segment.chars().count() > 12 {
                let head: String = segment.chars().take(4).collect();
                format!("{head}…")
            } else {
                segment.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Runs the session on the process's streams until it is stopped with
/// ctrl-c or SIGTERM, when the server drains, its background work giving
/// back what it holds (chunk 6.7); the exit code when it can't start. A
/// second signal ends it at once.
pub fn serve(args: &DevArgs, env: &Environment) -> u8 {
    let watched = jadpo_host_native::stop_signals();
    let unwatched = watched.as_ref().err().map(ToString::to_string);
    let stop = watched.ok();
    serve_unwatched_to(
        args,
        env,
        &mut std::io::stdout(),
        &mut std::io::stderr(),
        &|| {
            stop.as_ref()
                .is_some_and(|stop| stop.load(Ordering::SeqCst))
        },
        unwatched.as_deref(),
    )
}

/// [`serve`] on any streams until `stop` says so.
pub fn serve_to(
    args: &DevArgs,
    env: &Environment,
    out: &mut dyn Write,
    err: &mut dyn Write,
    stop: &dyn Fn() -> bool,
) -> u8 {
    serve_unwatched_to(args, env, out, err, stop, None)
}

/// [`serve_to`], when SIGTERM and ctrl-c couldn't be watched, for the
/// reason `unwatched` gives: the session says so with
/// `cli.signal_handler_failed` and runs without them, a signal ending it
/// at once (area 12, "Running background work").
pub fn serve_unwatched_to(
    args: &DevArgs,
    env: &Environment,
    out: &mut dyn Write,
    err: &mut dyn Write,
    stop: &dyn Fn() -> bool,
    unwatched: Option<&str>,
) -> u8 {
    let mut out = Out {
        out,
        err,
        style: Style::detect(env, args.json, args.choice, Stream::Stdout),
        err_style: Style::detect(env, args.json, args.choice, Stream::Stderr),
        json: args.json,
    };
    let Some(root) = jadpo_db::find_root(&args.cwd) else {
        return 1;
    };
    ignore_build(&root);
    let started = crate::watch::time_now();
    if !args.json {
        out.screen(Screen::new().with(Block::header("jadpo dev", [format!("started {started}")])));
    }
    if let Some(why) = unwatched {
        report_unwatched(&mut out, why);
    }
    // The project, kept for the session: each save sets what it changed
    // and checks what that reaches (chunk 9.5).
    let mut kept = None;
    // The first version that checks cleanly; until then, what's wrong.
    let mut poller = Poller::new(&root, true).watching(crate::local::FILE);
    let first = loop {
        match prepare_kept(&mut kept, &root, env, !args.no_run) {
            Ok(ready) => break ready,
            Err((problems, sources)) => {
                report_errors(&mut out, &root, &args.cwd, &problems, &sources, false);
                if poller.wait(stop).is_none() {
                    return 1;
                }
            }
        }
    };
    if args.no_run {
        report_ready(
            &mut out,
            None,
            &first,
            Databases::Disposable,
            None,
            &[],
            None,
            None,
        );
        return watch_only(
            &mut out,
            &root,
            &args.cwd,
            env,
            &mut poller,
            &mut kept,
            stop,
        );
    }
    // Every request is answered under the system clock, so without one
    // the server doesn't start, rather than serve as though it were 1970
    // (chunk 5.8a).
    if NativeHost::new().now_ms().is_none() {
        report_failure(
            &mut out,
            Diagnostic::new(&rule::CLI_DEV_START_FAILED, "The system clock can't be read")
                .reason("Every request reads the time, and the clock reads before 1970, so the server won't answer with a wrong one.")
                .next("Set the system clock, then run `jadpo dev` again"),
        );
        return 1;
    }
    // What each provider connection's calls do (chunk 7.2d): faked, or
    // let through to the sandbox, never live.
    let session = crate::dev_calls::Session {
        fake: args.fake.clone(),
        sandbox: args.sandbox.clone(),
    };
    let setup =
        match crate::dev_calls::setup(&first.prepared, &first.config, &first.unset, &session) {
            Ok(setup) => Arc::new(Mutex::new(setup)),
            Err(problem) => {
                report_failure(&mut out, *problem);
                return 1;
            }
        };
    // The Matter connection's fabric, read once for every worker, or the
    // stand-in while none is set (area 11, "Matter in development and
    // tests"; chunk MT1); a setting that isn't one stops the start.
    let fabric = match dev_fabric(&first) {
        Ok(fabric) => fabric,
        Err(problem) => {
            report_failure(&mut out, *problem);
            return 1;
        }
    };
    // `jadpo matter` asks this session through a socket of its own, as
    // `jadpo services` does; another `jadpo dev` of this project
    // answering there keeps it.
    let _matter_control = fabric.as_ref().and_then(|fabric| {
        let folder = jadpo_host_native::matter::folder(&|name| env.var(name).map(str::to_string));
        let socket =
            jadpo_host_native::matter::socket(&folder, &crate::dev_services::network_name(&root));
        fabric.simulating();
        jadpo_host_native::matter::listen(&socket, fabric).ok()
    });
    let make_fabric = fabric.clone();
    let call_log = Arc::new(Mutex::new(crate::dev_calls::LogFile::open(&root)));
    // Where `--export-telemetry` sends the app's telemetry (chunk O1): the
    // collector `telemetry:` names, or the standard variables', read as
    // the session starts.
    let exporting = match exported(args, &first) {
        Ok(exporting) => exporting.map(Arc::new),
        Err(problem) => {
            report_failure(&mut out, *problem);
            return 1;
        }
    };
    let telemetry_lock = Arc::new(Mutex::new(()));
    // What the collector can't be sent while it is down waits on this
    // machine, as a native deployable's does (chunk O6).
    let unsent = exporting.as_ref().map(|_| dev_unsent(&root));
    // The stores, and their migrations applied.
    let mut disposable = None;
    let urls = match stores(&first, args.url.as_deref(), &mut disposable) {
        Ok(urls) => urls,
        Err(problem) => {
            report_failure(&mut out, *problem);
            return 1;
        }
    };
    let secured = crate::database::securities(first.prepared.plan().connections(), &first.config);
    // A database started for this session holds nothing to lose.
    let throwaway = args.url.is_none() && disposable.is_some() && first.configured.is_empty();
    if !throwaway && let Some(problem) = first.unaccepted.first() {
        report_failure(&mut out, problem.clone());
        return 1;
    }
    // Each D1 store's database on this machine, workerd's local D1 kept
    // under `.jadpo/d1/`, as `jadpo migrate` keeps it (chunk Q20).
    let local_d1 = if first.d1.is_empty() {
        None
    } else {
        match jadpo_test::local_d1::LocalD1::start(Some(&root.join(".jadpo").join("d1"))) {
            Ok(local) => Some(local),
            Err(error) => {
                report_failure(
                    &mut out,
                    Diagnostic::new(&rule::CLI_DEV_START_FAILED, "The local D1 didn't start")
                        .reason(format!(
                            "Each D1 store runs on workerd's local D1 on this machine, and starting it failed: {error}"
                        ))
                        .next("Run `jadpo dev` again"),
                );
                return 1;
            }
        }
    };
    let d1 = local_d1.as_ref().map(|local| (local, &first.d1));
    let mut applied = match migrate_all(&urls, &secured, d1, &first.steps, &first.prepared) {
        Ok(applied) => applied,
        Err(problem) => {
            report_failure(&mut out, *problem);
            return 1;
        }
    };
    let make_d1 = local_d1
        .as_ref()
        .map(jadpo_test::local_d1::LocalD1::databases);
    // The erasure log replayed, before anything is served (area 15; chunk
    // P4c).
    if let Err(problem) = replay_erasures(&first.prepared, &urls, &secured, &root.join(DEV_FILES)) {
        report_failure(&mut out, *problem);
        return 1;
    }
    // And the field key checked against what each sealed field holds, so a
    // restored database sealed with a key `.env.local` doesn't hold stops
    // here rather than at each read (area 15, "What a restore needs"; chunk
    // O5).
    if let Err(problem) = check_field_keys(&first.prepared, &first.config, &urls, &secured) {
        report_failure(&mut out, *problem);
        return 1;
    }
    // The listener.
    let listener = match TcpListener::bind(("127.0.0.1", args.port)) {
        Ok(listener) => listener,
        Err(error) => {
            report_failure(&mut out, listen_failed(args.port, &error));
            return 1;
        }
    };
    let port = listener
        .local_addr()
        .map_or(args.port, |address| address.port());
    // The services the app's connections run beside it (area 11,
    // "Services"; chunk K11), started before anything is served and
    // removed when the session ends.
    let mut services = crate::dev_services::DevServices::new(&root, env);
    services.sync(&first.prepared, &args.fake);
    let make_addresses = services.addresses();
    let (sender, receiver): (Sender<Event>, Receiver<Event>) = channel();
    let shared = Arc::new(Shared {
        current: Mutex::new((Arc::clone(&first.prepared), Arc::clone(&first.config))),
        generation: AtomicU64::new(0),
        urls: urls.clone(),
        secured: secured.clone(),
        log: Mutex::new(sender),
        timelines: crate::trace::DevTimelines::new(&root),
        known: Mutex::new(Arc::clone(&first.known)),
    });
    let make_shared = Arc::clone(&shared);
    // Every store of files on this machine's disk, under `.jadpo/files/`
    // (area 16, "Files"; chunk 6.4b), so nothing leaves it.
    let files = root.join(DEV_FILES);
    if jadpo_std::connections::files(first.prepared.plan().connections())
        .next()
        .is_some()
    {
        let _ = crate::suggestions::local_folder(&root);
    }
    // The local issuer in `external_token`'s configured issuer's place
    // (area 8, "External tokens in tests and `jadpo dev`"): its key made
    // for this session, which every worker's host holds, and kept for
    // `jadpo dev token` while the session runs.
    let issuer = crate::dev_token::new_issuer();
    if let Some(issuer) = &issuer {
        crate::dev_token::remember(&root, &first.prepared, &first.config, issuer);
    }
    let make_seed: Option<Arc<str>> = issuer.as_ref().map(|issuer| Arc::from(issuer.seed()));
    // The local issuer's account-chooser page, where a sign-in provider's
    // start route sends the browser in the provider's place (area 8,
    // "Providers"; chunk A7c): on its own port on this machine, two up
    // from the app's or one the system chooses. Every local issuer of the
    // session shares the codes it gives.
    let codes = jadpo_runtime::http::local_issuer::Codes::default();
    let page_listener = make_seed.as_ref().and_then(|_| listen_beside(port, 2));
    let page_url: Option<Arc<str>> = page_listener
        .as_ref()
        .and_then(|listener| listener.local_addr().ok())
        .map(|address| Arc::from(format!("http://localhost:{}", address.port())));
    let make_codes = codes.clone();
    let make_page = page_url.clone();
    let page_seed = make_seed.clone();
    let make_setup = Arc::clone(&setup);
    let make_log = Arc::clone(&call_log);
    let make_root = root.clone();
    let make_inbox_lock = Arc::new(Mutex::new(()));
    let make_exporting = exporting.clone();
    let make_telemetry_lock = Arc::clone(&telemetry_lock);
    let make_unsent = unsent.clone();
    let make: MakeHandler = Arc::new(move |worker: &WorkerThread| {
        let current = Current {
            shared: Arc::clone(&make_shared),
            program: RefCell::new(None),
        };
        // Each connection's driver, built by the factory from the program
        // running as the worker starts (chunk 8.1d): the model `ai:`
        // names reached on this machine with no key at all (area 21;
        // chunk 5.5v3). The fakes below stand in front of the rest.
        let started = current.program();
        // Each D1 store on the local D1 (chunk Q20).
        let supplies = match &make_d1 {
            Some(databases) => jadpo_host_native::supplies().with_d1(Rc::new(databases.clone())),
            None => jadpo_host_native::supplies(),
        };
        let drivers = jadpo_host_native::Drivers::build(
            started.runtime_plan().connections,
            started.started(),
            &supplies,
        );
        // Every store of files on this machine's disk, under
        // `.jadpo/files/`: only the connections the program running now
        // keeps files in.
        let stores = Arc::clone(&make_shared);
        // Each store keeps free the share of the disk its
        // `free_space_floor:` says, as a deployable's does (chunk B2).
        let floors = Arc::clone(&make_shared);
        let kept = DiskFiles::under(&files).with_floors(move |connection| {
            let current = lock_current(&floors);
            jadpo_std::connections::files(current.plan().connections())
                .find(|(name, _, _)| *name == connection)
                .map_or(0, |(_, _, floor)| floor)
        });
        // Each request's timeline, which the host hands over as it is
        // answered and its line takes (chunk E0).
        let timelines: Timelines = Rc::default();
        let handed = Rc::clone(&timelines);
        // Counting rate limits in the one table every worker shares
        // (chunk 8.1l).
        let mut native = worker
            .host()
            .with_drivers(drivers)
            // Every cache in this process's memory (area 11, "In
            // development"; chunk Q9).
            .caching_in_memory()
            .with_files(kept, move |connection| {
                let current = lock_current(&stores);
                jadpo_std::connections::files(current.plan().connections())
                    .any(|(name, _, _)| name == connection)
            })
            .keeping_timelines(Rc::new(move |id: &str, timeline| {
                handed.borrow_mut().insert(id.to_string(), timeline);
            }))
            .with_services(make_addresses.clone())
            .with_call_log(Rc::new(DevCalls {
                log: crate::dev_calls::DevLog(Arc::clone(&make_log)),
                shared: Arc::clone(&make_shared),
            }))
            .with_telemetry(Rc::new(dev_telemetry(
                &make_root,
                &make_telemetry_lock,
                make_exporting.as_deref(),
                make_unsent.clone(),
            )));
        if let Some(fabric) = &make_fabric {
            native = native.with_matter(fabric);
        }
        if let Some(issuer) = make_seed
            .as_deref()
            .and_then(jadpo_runtime::http::local_issuer::LocalIssuer::from_seed)
        {
            let issuer = issuer.with_codes(make_codes.clone());
            let issuer = match make_page.as_deref() {
                Some(page) => issuer.with_page(page),
                None => issuer,
            };
            native = native.with_local_issuer(issuer);
        }
        for (store, url) in &make_shared.urls {
            let security = make_shared.secured.get(store).cloned().unwrap_or_default();
            if let Ok(database) = postgres_secured(url, security) {
                let most = jadpo_runtime::serve::most_at_once(make_shared.urls.len());
                native = native.with_store(store.clone(), database.for_work(most));
            }
        }
        // Every provider connection the program running now has: faked,
        // or let through to the sandbox, each call logged (chunk 7.2d).
        let fakes: Rc<dyn jadpo_runtime::capability::Capability> = Rc::new(
            crate::dev_calls::DevProviders::new(&make_root, Arc::clone(&make_setup)),
        );
        // Every mail, through the connection `email:` names, caught in the
        // inbox in place of being sent (chunk 7.3c2).
        let told = Arc::clone(&make_shared);
        let catcher: Rc<dyn jadpo_runtime::capability::Capability> =
            Rc::new(crate::dev_inbox::Catcher {
                root: make_root.clone(),
                lock: Arc::clone(&make_inbox_lock),
                caught: Arc::new(move |caught: &crate::dev_inbox::Mail| {
                    if let Ok(log) = told.log.lock() {
                        let _ = log.send(Event::Mail {
                            id: caught.id.clone(),
                            email: caught.email.clone(),
                            to: caught.to.clone(),
                        });
                    }
                }),
                other: Some(Rc::clone(&fakes)),
                // SpamAssassin, when installed, on this machine only
                // (chunk 7.3c3).
                spam: Rc::new(crate::spam::SystemSpamAssassin),
            });
        // The fakes, chosen from the program running now as each
        // connection is asked for, since saving the project changes them:
        // the inbox first, so a mail package's connection is caught too.
        let chosen = Arc::clone(&make_shared);
        let served = Arc::clone(&make_setup);
        // Every event published outward, logged in place of being sent.
        let publish: Rc<dyn jadpo_runtime::capability::Capability> =
            Rc::new(PublishLog(Arc::clone(&make_shared)));
        // A search engine's connection searches on PostgreSQL in the
        // engine's place, its own operations faked as any provider's
        // (area 16, "An engine instead of PostgreSQL"; chunk C4).
        let searching: Rc<dyn jadpo_runtime::capability::Capability> = Rc::new(
            jadpo_runtime::search::PostgresSearch::new(Rc::clone(&fakes)),
        );
        // The connection `documents:` names answers every render with the
        // placeholder PDF, its own operations faked as any provider's
        // (area 16, "Documents"; chunk C6b).
        let rendering: Rc<dyn jadpo_runtime::capability::Capability> = Rc::new(
            jadpo_runtime::documents::PlaceholderDocuments::new(Rc::clone(&fakes)),
        );
        // Every bot check passes through the local driver (area 16, "Bot
        // protection"; chunk C5); the package's own operations stay faked.
        let bots: Rc<dyn jadpo_runtime::capability::Capability> = Rc::new(
            jadpo_runtime::bot_check::LocalBotChecks::new(Some(Rc::clone(&fakes))),
        );
        let host = jadpo_runtime::capability::Faked::new(native).choosing(
            vec![catcher, fakes, publish, searching, rendering, bots],
            move |connection| {
                let current = lock_current(&chosen);
                let plan = current.plan();
                if plan
                    .routes()
                    .bot_check
                    .as_ref()
                    .is_some_and(|checking| checking.connection == connection)
                {
                    return Some(5);
                }
                // Every kind of mail is caught, bulk mail's with the rest
                // (chunk L2e).
                if plan
                    .events()
                    .emails
                    .connections()
                    .any(|mail| mail == connection)
                {
                    return Some(0);
                }
                // Every event published outward, the addresses customers
                // register among them, is logged, never sent.
                if connection == jadpo_std::outgoing::CONNECTION
                    || jadpo_std::connections::publishers(plan.connections())
                        .any(|name| name == connection)
                    || plan.events().package_publishers().contains(&connection)
                {
                    return Some(2);
                }
                if plan
                    .events()
                    .search
                    .engines
                    .iter()
                    .any(|engine| engine.connection == connection)
                {
                    return Some(3);
                }
                // A documents connection to a service Jadpo runs renders
                // through the service, as every call to one goes there;
                // `--fake` keeps the placeholder (chunk C6c).
                if plan
                    .runtime()
                    .documents
                    .as_ref()
                    .is_some_and(|documents| documents.connection == connection)
                    && !lock(&served).services.iter().any(|name| name == connection)
                {
                    return Some(4);
                }
                plan.package_connection(connection).is_some().then_some(1)
            },
        );
        let lines = Lines {
            timelines,
            shared: Arc::clone(&make_shared),
            paused: RefCell::new(Default::default()),
        };
        Box::new(
            AppHandler::new(host, move || current.program() as Rc<dyn Executor>)
                .observed_by(Rc::new(lines)),
        ) as Box<dyn Handler>
    });
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get().min(8));
    let server: Server = match jadpo_host_native::http::serve(listener, workers, make) {
        Ok(server) => server,
        Err(error) => {
            report_failure(
                &mut out,
                Diagnostic::new(&rule::CLI_DEV_START_FAILED, "The server couldn't start")
                    .reason(format!("Starting it failed: {error}."))
                    .next("Run `jadpo dev` again"),
            );
            return 1;
        }
    };
    let url = format!("http://localhost:{port}");
    // The developer console, on its own port on this machine (chunk V1):
    // the next one up, or one the system chooses when that is taken.
    let console = serve_console(&root, port, &url);
    let sign_in = match (page_listener, &page_seed) {
        (Some(listener), Some(seed)) => serve_sign_in(
            listener,
            &root,
            Arc::clone(seed),
            codes,
            Arc::clone(&shared),
        ),
        _ => None,
    };
    let databases = match (
        args.url.is_some(),
        disposable.is_some(),
        first.configured.is_empty(),
    ) {
        (true, ..) => Databases::Url,
        (false, true, false) => Databases::Mixed,
        (false, true, true) => Databases::Disposable,
        (false, false, _) => Databases::Configured,
    };
    // The databases started for this session, so `jadpo schedules` and
    // `jadpo why` in another terminal find them (chunk 6.2b).
    if args.url.is_none() {
        let started: BTreeMap<String, String> = urls
            .iter()
            .filter(|(store, _)| !first.configured.contains_key(*store))
            .map(|(store, url)| (store.clone(), url.clone()))
            .collect();
        remember_stores(&root, &started);
    }
    let console_url = console
        .as_ref()
        .map(|server| format!("http://localhost:{}", server.address().port()));
    if let Some(url) = &console_url {
        crate::console::remember(&root, url);
    }
    report_ready(
        &mut out,
        Some(&url),
        &first,
        databases,
        Some(&lock(&setup)),
        &services.shown(),
        console_url.as_deref(),
        sign_in.as_ref().and(page_url.as_deref()),
    );
    let mut current = first;
    // Request lines are written as they come, between looks for saves.
    loop {
        let drain = |out: &mut Out<'_>| {
            while let Ok(event) = receiver.try_recv() {
                out.event(&event);
            }
        };
        let edits = {
            let out_cell = RefCell::new(&mut out);
            poller.wait(&|| {
                if let Ok(mut out) = out_cell.try_borrow_mut() {
                    drain(&mut out);
                }
                stop()
            })
        };
        drain(&mut out);
        let Some(edits) = edits else {
            server.stop();
            if let Some(console) = console {
                crate::console::forget(&root);
                console.stop();
            }
            if let Some(sign_in) = sign_in {
                sign_in.stop();
            }
            services.stop_all();
            forget_stores(&root);
            crate::dev_token::forget(&root);
            return 0;
        };
        let time = crate::watch::time_now();
        let saved: Vec<String> = edits
            .iter()
            .map(|edit| {
                format!(
                    "{} {}",
                    match edit.kind {
                        EditKind::Added => "added",
                        EditKind::Saved => "saved",
                        EditKind::Removed => "removed",
                    },
                    edit.path
                )
            })
            .collect();
        match prepare_kept(&mut kept, &root, env, true) {
            Err((problems, sources)) => {
                rule_line(&mut out, &time, &saved, "not reloaded");
                report_errors(&mut out, &root, &args.cwd, &problems, &sources, true);
            }
            Ok(ready) => {
                let reset = match crate::dev_calls::setup(
                    &ready.prepared,
                    &ready.config,
                    &ready.unset,
                    &session,
                ) {
                    Ok(reset) => reset,
                    Err(problem) => {
                        rule_line(&mut out, &time, &saved, "not reloaded");
                        report_failure(&mut out, *problem);
                        continue;
                    }
                };
                if ready.steps != current.steps {
                    if !throwaway && let Some(problem) = ready.unaccepted.first() {
                        rule_line(&mut out, &time, &saved, "not reloaded");
                        report_failure(&mut out, problem.clone());
                        continue;
                    }
                    let secured = crate::database::securities(
                        ready.prepared.plan().connections(),
                        &ready.config,
                    );
                    let d1 = local_d1.as_ref().map(|local| (local, &ready.d1));
                    match migrate_all(&urls, &secured, d1, &ready.steps, &ready.prepared) {
                        Ok(ran) => applied += ran,
                        Err(problem) => {
                            rule_line(&mut out, &time, &saved, "not reloaded");
                            report_failure(&mut out, *problem);
                            continue;
                        }
                    }
                }
                if let Ok(mut slot) = shared.current.lock() {
                    *slot = (Arc::clone(&ready.prepared), Arc::clone(&ready.config));
                }
                if let Ok(mut slot) = shared.known.lock() {
                    slot.clone_from(&ready.known);
                }
                if let Some(issuer) = &issuer {
                    crate::dev_token::remember(&root, &ready.prepared, &ready.config, issuer);
                }
                let changed = *lock(&setup) != reset;
                *lock(&setup) = reset;
                // The services kept in step with the program (chunk K11).
                let services_changed = services.sync(&ready.prepared, &args.fake);
                shared.generation.fetch_add(1, Ordering::SeqCst);
                rule_line(&mut out, &time, &saved, "reloaded");
                if changed {
                    report_providers(&mut out, &lock(&setup));
                }
                if services_changed {
                    report_services(&mut out, &services.shown());
                }
                if out.json {
                    let data = Json::object([
                        ("event", "reloaded".into()),
                        ("routes", Json::from(ready.routes)),
                        ("migrationsApplied", Json::from(applied)),
                    ]);
                    out.json(data, &[], &BTreeMap::new());
                }
                current = ready;
            }
        }
    }
}

/// Writes the address of each database started for the session to
/// [`crate::schedules::DEV_STORES`]; nothing when there are none.
/// Makes sure `.gitignore` in `root` names `build/`, where the session's
/// inbox and call log are kept with every prompt and mail in full, so
/// they are never committed (area 14, "The `build/` folder"; chunk 7.9c).
/// A file that can't be written is left alone.
fn ignore_build(root: &Path) {
    let path = root.join(".gitignore");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let ignored = text
        .lines()
        .any(|line| matches!(line.trim(), "build" | "build/" | "/build" | "/build/"));
    if ignored {
        return;
    }
    let mut added = text;
    if !added.is_empty() && !added.ends_with('\n') {
        added.push('\n');
    }
    added.push_str("build/\n");
    let _ = std::fs::write(&path, added);
}

fn remember_stores(root: &Path, started: &BTreeMap<String, String>) {
    let path = root.join(crate::schedules::DEV_STORES);
    if started.is_empty() {
        let _ = std::fs::remove_file(&path);
        return;
    }
    let stores: serde_json::Map<String, serde_json::Value> = started
        .iter()
        .map(|(store, url)| (store.clone(), serde_json::Value::from(url.as_str())))
        .collect();
    let document = serde_json::json!({
        "pid": std::process::id(),
        "stores": stores,
    });
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let _ = std::fs::write(&path, format!("{document}\n"));
}

/// Removes what [`remember_stores`] wrote, when the session stops.
fn forget_stores(root: &Path) {
    let _ = std::fs::remove_file(root.join(crate::schedules::DEV_STORES));
}

/// `--no-run`: checks on every save and writes `build/`, serving nothing.
fn watch_only(
    out: &mut Out<'_>,
    root: &Path,
    cwd: &Path,
    env: &Environment,
    poller: &mut Poller,
    kept: &mut Option<jadpo_db::Loaded>,
    stop: &dyn Fn() -> bool,
) -> u8 {
    while let Some(edits) = poller.wait(stop) {
        let time = crate::watch::time_now();
        let saved: Vec<String> = edits
            .iter()
            .map(|edit| format!("saved {}", edit.path))
            .collect();
        match prepare_kept(kept, root, env, false) {
            Ok(_) => rule_line(out, &time, &saved, "checked"),
            Err((problems, sources)) => {
                rule_line(out, &time, &saved, "errors");
                report_errors(out, root, cwd, &problems, &sources, false);
            }
        }
    }
    0
}

/// Where `--export-telemetry` sends: the endpoint, its headers and what
/// the section sends.
type Exporting = (
    String,
    Vec<(String, String)>,
    jadpo_std::telemetry::TelemetryPlan,
);

/// Where the session sends the app's telemetry: nowhere without
/// `--export-telemetry`; with it, the endpoint and credential `telemetry:`
/// names, or with no section the standard OpenTelemetry variables, or
/// the problem that stops the start, naming the variable to set.
fn exported(args: &DevArgs, first: &Ready) -> Result<Option<Exporting>, Box<Diagnostic>> {
    if !args.export_telemetry {
        return Ok(None);
    }
    let runtime = first.prepared.plan().runtime();
    let plan = runtime.telemetry.clone().unwrap_or_default();
    let variable = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    match jadpo_runtime::telemetry::destination(
        &plan,
        Some(&runtime.config),
        Some(&first.config),
        &variable,
    ) {
        Ok((endpoint, headers)) => Ok(Some((endpoint, headers, plan))),
        Err(unsendable) => Err(Box::new(
            Diagnostic::new(
                &rule::CLI_DEV_START_FAILED,
                "`--export-telemetry` has nowhere to send".to_string(),
            )
            .reason(format!(
                "{}. `jadpo dev` keeps its traces, metrics and logs on this machine either way; `--export-telemetry` also sends them, to the collector `telemetry: {{ endpoint: }}` names, or `OTEL_EXPORTER_OTLP_ENDPOINT`.",
                upper_first(&unsendable.message())
            ))
            .next("Set the collector's address, or run `jadpo dev` without `--export-telemetry`"),
        )),
    }
}

pub(crate) fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}

/// Where `jadpo dev --export-telemetry` keeps what its collector can't be
/// sent (chunk O6): `build/dev/telemetry/unsent/`, on disk as a native
/// deployable's, or memory when that folder can't be used.
fn dev_unsent(root: &Path) -> Arc<dyn jadpo_runtime::telemetry::unsent::Unsent + Send + Sync> {
    match jadpo_host_native::unsent::OnDisk::at(
        &root.join("build/dev/telemetry/unsent"),
        jadpo_host_native::unsent::DISK_BOUND,
    ) {
        Ok(disk) => Arc::new(disk),
        Err(_) => Arc::new(jadpo_runtime::telemetry::unsent::InMemory::default()),
    }
}

/// One worker's telemetry: kept in `build/dev/telemetry/`, and sent where
/// `exporting` says, keeping what can't be sent in `unsent`.
fn dev_telemetry(
    root: &Path,
    lock: &Arc<Mutex<()>>,
    exporting: Option<&Exporting>,
    unsent: Option<Arc<dyn jadpo_runtime::telemetry::unsent::Unsent + Send + Sync>>,
) -> jadpo_runtime::telemetry::Telemetry {
    let resource = jadpo_runtime::telemetry::Resource {
        service: root.file_name().map_or_else(
            || "app".to_string(),
            |name| name.to_string_lossy().to_string(),
        ),
        build: "dev".to_string(),
        compiler: env!("CARGO_PKG_VERSION").to_string(),
        target: "dev".to_string(),
        instance: jadpo_runtime::instance::named()
            .unwrap_or("jadpo-dev")
            .to_string(),
    };
    let telemetry = jadpo_runtime::telemetry::Telemetry::new(resource).keeping(Rc::new(
        crate::telemetry::DevTelemetry::new(root, Arc::clone(lock)),
    ));
    let telemetry = match unsent {
        Some(unsent) => telemetry.keeping_unsent(Rc::new(unsent)),
        None => telemetry,
    };
    match exporting {
        Some((endpoint, headers, plan)) => telemetry.sending(jadpo_runtime::telemetry::Sending {
            endpoint: endpoint.clone(),
            headers: headers.clone(),
            plan: plan.clone(),
            transport: Rc::new(jadpo_host_native::fetch::NativeFetch::new()),
        }),
        None => telemetry,
    }
}

/// A version of the project ready to serve.
pub(crate) struct Ready {
    pub(crate) prepared: Arc<Prepared>,
    /// Where its routes are and the queries no index serves (chunk E0).
    pub(crate) known: Arc<crate::trace::Known>,
    /// Each store's migrations.
    pub(crate) steps: BTreeMap<String, Vec<jadpo_std::Migration>>,
    /// The stores its entities live in, but D1's.
    pub(crate) stores: Vec<String>,
    /// Each D1 store, with its tables (chunk Q20): run on the local D1.
    pub(crate) d1: BTreeMap<String, jadpo_std::sqlite::Tables>,
    routes: usize,
    /// The settings it starts with (area 10).
    pub(crate) config: Arc<ConfigValues>,
    /// The address each database store's connection reads, where a
    /// variable gives one.
    pub(crate) configured: BTreeMap<String, String>,
    /// The settings each provider connection reads that nothing gives
    /// (chunk 7.2d).
    pub(crate) unset: crate::dev_calls::Unset,
    /// Each removal in its migrations that no acceptance allows, which
    /// stops them reaching a database anyone else's data could be in
    /// (area 5, "Migrations"; chunk V3).
    pub(crate) unaccepted: Vec<Diagnostic>,
}

/// Loads and checks the project, writes `build/`, and prepares it to run;
/// the problems that stop it otherwise.
pub(crate) fn prepare(
    root: &Path,
    env: &Environment,
    run: bool,
) -> Result<Ready, (Vec<Diagnostic>, BTreeMap<String, String>)> {
    prepare_allowing(root, env, run, &|_| false)
}

/// [`prepare`], running whatever `allowed` lets through as well as what
/// never stops a run: `jadpo package record`'s judgement calls in the
/// types it has just written from an answer (chunk K5), which `jadpo
/// check` then shows.
pub(crate) fn prepare_allowing(
    root: &Path,
    env: &Environment,
    run: bool,
    allowed: &dyn Fn(&Diagnostic) -> bool,
) -> Result<Ready, (Vec<Diagnostic>, BTreeMap<String, String>)> {
    prepare_built(root, env, run, allowed, false)
}

/// [`prepare`] for `jadpo call` (area 17; chunk E0d): its plan holds what
/// each query's and action's values are read and written with.
pub(crate) fn prepare_for_calls(
    root: &Path,
    env: &Environment,
) -> Result<Ready, (Vec<Diagnostic>, BTreeMap<String, String>)> {
    prepare_built(root, env, true, &|_| false, true)
}

/// [`prepare`] for a session that keeps the project between saves: loaded
/// the first time and brought up to date with the disk after, which gives
/// what loading it again would (docs/compiler-runtime.md §2.4).
fn prepare_kept(
    kept: &mut Option<jadpo_db::Loaded>,
    root: &Path,
    env: &Environment,
    run: bool,
) -> Result<Ready, (Vec<Diagnostic>, BTreeMap<String, String>)> {
    // Git answers while the project is read and checked.
    let commit = crate::stamp::Asked::of(root);
    if let Some(loaded) = kept {
        loaded.catch_up(root);
    }
    let loaded = kept.get_or_insert_with(|| jadpo_db::load(root));
    prepare_loaded(loaded, commit, root, env, run, &|_| false, false)
}

fn prepare_built(
    root: &Path,
    env: &Environment,
    run: bool,
    allowed: &dyn Fn(&Diagnostic) -> bool,
    calls: bool,
) -> Result<Ready, (Vec<Diagnostic>, BTreeMap<String, String>)> {
    let commit = crate::stamp::Asked::of(root);
    let loaded = jadpo_db::load(root);
    prepare_loaded(&loaded, commit, root, env, run, allowed, calls)
}

fn prepare_loaded(
    loaded: &jadpo_db::Loaded,
    commit: crate::stamp::Asked,
    root: &Path,
    env: &Environment,
    run: bool,
    allowed: &dyn Fn(&Diagnostic) -> bool,
    calls: bool,
) -> Result<Ready, (Vec<Diagnostic>, BTreeMap<String, String>)> {
    let (db, project) = (&loaded.db, loaded.project);
    let diagnostics = jadpo_check::check(db, project);
    let errors = diagnostics.len();
    let graph = jadpo_check::graph::graph(db, project);
    let openapi = crate::derived::openapi(db, project);
    let permissions = jadpo_check::policy::policy_clean(db, project)
        .then(|| jadpo_check::policy::report::report(db, project));
    let mut surfaces = crate::derived::surfaces(db, project);
    surfaces.extend(crate::derived::network(db, project));
    // The program the app runs, with the latest migration's backfills
    // worked out in Jadpo, which applying its migrations runs (chunk
    // 5.6b2). The query report reads the same plan (chunk 9.5b).
    let prepare = || {
        if calls {
            Prepared::checked_for_calls(db, project)
        } else {
            Prepared::checked_with_backfills(db, project)
        }
    };
    let mut prepared = None;
    if errors == 0 {
        let program = prepared.insert(prepare());
        surfaces.extend(crate::derived::database_and_queries(
            db,
            project,
            graph,
            program.plan(),
        ));
    } else {
        crate::derived::remove_database_and_queries(root);
    }
    surfaces.extend(crate::derived::views(graph));
    surfaces.push(crate::derived::diagnostics(db, project, &diagnostics));
    if let Some(rules) = crate::derived::monitoring(db, project) {
        crate::derived::remove_stale_monitoring(root, &rules);
        surfaces.extend(rules);
    }
    let stamp = crate::derived::stamp_at(db, project, root, errors, commit);
    let _ = crate::derived::write(
        root,
        graph,
        &stamp,
        &openapi,
        permissions.as_ref(),
        &surfaces,
    );
    let mut blocking: Vec<Diagnostic> = diagnostics
        .into_iter()
        .filter(|diagnostic| jadpo_check::blocks_running(diagnostic) && !allowed(diagnostic))
        .collect();
    if !blocking.is_empty() {
        // A linked package's problems show in its checkout (area 11).
        let mut sources = jadpo_db::source_texts(db, project);
        jadpo_db::show_in_checkouts(&loaded.links, &mut blocking, &mut sources);
        return Err((blocking, sources));
    }
    let set = jadpo_check::data::migrations::migrations(db, project);
    let steps = jadpo_check::data::migrations::store_steps(set);
    let model = jadpo_check::data::data_model(db, project);
    let mut stores: Vec<String> = model
        .entities
        .iter()
        .filter_map(|entity| entity.store.clone())
        .collect();
    stores.extend(steps.keys().cloned());
    stores.sort();
    stores.dedup();
    let prepared = prepared.unwrap_or_else(prepare);
    let known = Arc::new(crate::trace::Known::of(db, project));
    let routes = prepared.plan().routes().routes.len();
    // A D1 store needs no address: it runs on the local D1 (chunk Q20).
    let d1 = jadpo_test::database::d1_stores(prepared.plan().connections());
    stores.retain(|store| !d1.contains_key(store));
    let (config, configured, unset) = if run {
        let model = jadpo_check::config::config(db, project);
        let types = |field: &str| {
            model
                .setting(field)
                .map_or_else(String::new, |setting| setting.ty.to_string())
        };
        start_config(&prepared, root, env, &stores, &types)
            .map_err(|problems| (problems, BTreeMap::new()))?
    } else {
        (
            Arc::new(ConfigValues::default()),
            BTreeMap::new(),
            BTreeMap::new(),
        )
    };
    Ok(Ready {
        prepared,
        known,
        steps,
        stores,
        d1,
        routes,
        config,
        configured,
        unset,
        unaccepted: jadpo_check::acceptances::data::unaccepted(db, project),
    })
}

/// The settings the app starts with and the address each database store's
/// connection reads, where a variable gives one.
type StartConfig = (
    Arc<ConfigValues>,
    BTreeMap<String, String>,
    crate::dev_calls::Unset,
);

/// The settings the app starts with, every one checked: from the
/// environment over `.env.local`. A database store's address that no
/// variable gives is not a problem here: `jadpo dev` gives that store a
/// disposable database, which is what a project with a fresh clone wants
/// (area 14); any other missing or invalid value is, and stops the app
/// starting.
fn start_config(
    prepared: &Prepared,
    root: &Path,
    env: &Environment,
    stores: &[String],
    types: &dyn Fn(&str) -> String,
) -> Result<StartConfig, Vec<Diagnostic>> {
    let plan = prepared.plan().config();
    if plan.is_empty() {
        return Ok((
            Arc::new(ConfigValues::default()),
            BTreeMap::new(),
            BTreeMap::new(),
        ));
    }
    let layered = crate::config::Layered::new(root, env).map_err(|problem| vec![*problem])?;
    // The addresses of the stores this project uses that a variable doesn't
    // give: a placeholder stands in so the rest can be checked, and the
    // store gets a database of its own.
    let wanted: Vec<_> = plan
        .connections
        .iter()
        .filter(|connection| stores.contains(&connection.connection))
        .filter_map(|connection| {
            let field = plan.fields.get(connection.field as usize)?;
            let missing = field.default.is_none() && layered.variable(&field.variable).is_none();
            Some((
                connection.connection.clone(),
                field.variable.clone(),
                missing,
            ))
        })
        .collect();
    let mut placeholders: BTreeMap<String, String> = wanted
        .iter()
        .filter(|(_, _, missing)| *missing)
        .map(|(_, variable, _)| {
            (
                variable.clone(),
                "postgres://disposable.invalid/dev".to_string(),
            )
        })
        .collect();
    // A provider connection's settings that nothing gives: a stand-in
    // lets the app start, and the connection's calls stay faked, so no
    // credential is needed (area 11, "Provider calls in development").
    let mut unset: crate::dev_calls::Unset = BTreeMap::new();
    for (connection, read) in crate::dev_calls::provider_settings(prepared) {
        for at in read {
            let Some(field) = plan.fields.get(at as usize) else {
                continue;
            };
            if field.default.is_some() || layered.variable(&field.variable).is_some() {
                continue;
            }
            placeholders.insert(
                field.variable.clone(),
                crate::dev_calls::stand_in(&types(&field.name)),
            );
            unset
                .entry(connection.clone())
                .or_default()
                .push(field.variable.clone());
        }
    }
    // A sign-in provider's settings that nothing gives: the local issuer
    // stands in for the provider and its account-chooser page signs people
    // in, so the provider is never reached (chunk A7c).
    let providers = prepared
        .plan()
        .routes()
        .identity
        .as_ref()
        .and_then(|identity| identity.providers.as_ref());
    for provider in providers.iter().flat_map(|providers| &providers.providers) {
        for name in [
            provider.issuer.as_ref(),
            Some(&provider.client_id),
            Some(&provider.client_secret),
            provider.organisation.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            let Some(field) = plan.fields.iter().find(|field| field.name == *name) else {
                continue;
            };
            if field.default.is_some() || layered.variable(&field.variable).is_some() {
                continue;
            }
            placeholders.insert(
                field.variable.clone(),
                crate::dev_calls::stand_in(&types(&field.name)),
            );
        }
    }
    // An SMTP connection's settings that nothing gives: the inbox catches
    // every mail, so its server is never reached (chunk 7.3c2).
    for (_, smtp) in jadpo_std::connections::smtp(prepared.plan().connections()) {
        let host = match smtp.host {
            jadpo_std::email::SmtpHost::Setting(at) => Some(at),
            jadpo_std::email::SmtpHost::Written(_) => None,
        };
        for at in [host, smtp.username, smtp.password].into_iter().flatten() {
            let Some(field) = plan.fields.get(at as usize) else {
                continue;
            };
            if field.default.is_some() || layered.variable(&field.variable).is_some() {
                continue;
            }
            placeholders.insert(
                field.variable.clone(),
                crate::dev_calls::stand_in(&types(&field.name)),
            );
        }
    }
    // A webhook's, a Kafka connection's, a WebSocket connection's or an
    // MQTT connection's settings that nothing gives: every event it
    // publishes is logged, and `jadpo dev` reads no topic, opens no socket
    // and connects to no broker, so its address is never reached. A Matter
    // connection's fabric that nothing gives is an empty stand-in, so the
    // app runs before a fabric is made (chunk MT1); it pairs nothing, so
    // the rest of the connection's settings may be missing with it, and
    // only with it: a real fabric would give a device a made-up network.
    for at in prepared
        .plan()
        .connections()
        .iter()
        .flat_map(|connection| match &connection.driver {
            jadpo_std::connections::ConnectionDriver::Webhook(target) => target
                .url
                .setting()
                .into_iter()
                .chain([target.secret])
                .collect(),
            jadpo_std::connections::ConnectionDriver::Kafka(plan) => plan.settings(),
            jadpo_std::connections::ConnectionDriver::WebSocket(plan) => plan.settings(),
            jadpo_std::connections::ConnectionDriver::Matter(matter) => {
                let given = plan
                    .fields
                    .get(matter.fabric as usize)
                    .is_some_and(|field| {
                        field.default.is_some() || layered.variable(&field.variable).is_some()
                    });
                if given { Vec::new() } else { matter.settings() }
            }
            jadpo_std::connections::ConnectionDriver::Mqtt(plan) => plan.settings(),
            _ => Vec::new(),
        })
    {
        let Some(field) = plan.fields.get(at as usize) else {
            continue;
        };
        if field.default.is_some() || layered.variable(&field.variable).is_some() {
            continue;
        }
        placeholders.insert(
            field.variable.clone(),
            crate::dev_calls::stand_in(&types(&field.name)),
        );
    }
    let stand_in = |name: &str| {
        layered
            .variable(name)
            .or_else(|| placeholders.get(name).cloned())
    };
    let values = prepared
        .config(&stand_in, Mode::Environment, &crate::config::random)
        .map_err(|problems| crate::config::start_diagnostics(&problems, types))?;
    let configured = wanted
        .iter()
        .filter(|(_, _, missing)| !*missing)
        .filter_map(|(store, ..)| {
            let connection = plan
                .connections
                .iter()
                .find(|connection| &connection.connection == store)?;
            let text = values.text_at(connection.field)?;
            Some((store.clone(), text.to_string()))
        })
        .collect();
    Ok((Arc::new(values), configured, unset))
}

/// The Matter connection's fabric `ready` starts with: the stand-in while
/// no fabric is set, else the one its setting holds. `Err` naming the
/// setting, never its value, for one that isn't a fabric.
fn dev_fabric(
    ready: &Ready,
) -> Result<Option<Arc<jadpo_host_native::matter::MatterFabric>>, Box<Diagnostic>> {
    let plan = ready.prepared.plan().runtime();
    let Some((connection, matter)) = jadpo_std::connections::matter_plan(&plan.connections) else {
        return Ok(None);
    };
    if ready.config.text_at(matter.fabric) == Some(crate::dev_calls::NO_FABRIC) {
        return Ok(Some(jadpo_host_native::matter::MatterFabric::stand_in(
            connection,
        )));
    }
    jadpo_host_native::matter::fabric(plan, &ready.config, jadpo_host_native::matter::now_unix())
        .map_err(|problem| {
            let message = problem["message"].as_str().unwrap_or_default().to_string();
            let variable = problem["variable"].as_str().unwrap_or_default().to_string();
            let is = |setting: u32| {
                let field = plan.config.fields.get(setting as usize);
                field.is_some_and(|field| field.variable == variable)
            };
            let (title, next) = if is(matter.fabric) {
                (
                    "The app's Matter fabric can't be read",
                    format!(
                        "Give `{variable}` the setting `jadpo matter fabric new` wrote, or remove it to start with no fabric"
                    ),
                )
            } else if matter.thread.as_ref().is_some_and(|thread| is(thread.dataset)) {
                (
                    "The Thread network for new Matter devices can't be used",
                    format!("Give `{variable}` your network's active dataset in `.env.local`"),
                )
            } else if matter.thread.as_ref().and_then(|thread| thread.radio).is_some_and(is) {
                (
                    "The app's own Thread radio can't be used",
                    if cfg!(feature = "radio") || !cfg!(unix) {
                        format!("Give `{variable}` the radio's serial device in `.env.local`, or leave `radio:` out")
                    } else {
                        "Use a released `jadpo`, or build this one with `--features radio`, which takes CMake, a C++ compiler and libclang".to_string()
                    },
                )
            } else {
                (
                    "The Wi-Fi network for new Matter devices can't be used",
                    format!("Give `{variable}` your network's in `.env.local`"),
                )
            };
            Box::new(
                Diagnostic::new(&rule::CLI_DEV_START_FAILED, title)
                    .reason(message)
                    .next(next),
            )
        })
}

/// Each store's database URL: `--url` for the one store, else the address
/// its connection's setting holds, else a database of its own on a
/// disposable server.
fn stores(
    ready: &Ready,
    url: Option<&str>,
    disposable: &mut Option<jadpo_test::postgres::Server>,
) -> Result<BTreeMap<String, String>, Box<Diagnostic>> {
    let mut out = BTreeMap::new();
    if ready.stores.is_empty() {
        return Ok(out);
    }
    if let Some(url) = url {
        if ready.stores.len() > 1 {
            return Err(Box::new(
                Diagnostic::new(
                    &rule::CLI_DEV_ARGUMENTS,
                    "`--url` names one database, and the project has several stores",
                )
                .reason(format!(
                    "The stores {} each need a database, and each connection takes its address from a setting: `url: config.<name>` in `app.jadpo`, with the value in `.env.local`.",
                    crate::run::both(&ready.stores)
                ))
                .next("Leave out `--url`, and give each connection a `url:`; stores with none get a disposable PostgreSQL"),
            ));
        }
        for store in &ready.stores {
            out.insert(store.clone(), url.to_string());
        }
        return Ok(out);
    }
    for store in &ready.stores {
        if let Some(configured) = ready.configured.get(store) {
            out.insert(store.clone(), configured.clone());
        }
    }
    let wanting: Vec<&String> = ready
        .stores
        .iter()
        .filter(|store| !out.contains_key(*store))
        .collect();
    if wanting.is_empty() {
        return Ok(out);
    }
    // A project with a time-series entity gets TimescaleDB preloaded,
    // when the machine has it (area 5; chunk TS1).
    let timescaledb = jadpo_test::database::needs_timescaledb(ready.steps.values().flatten());
    let server = jadpo_test::postgres::Server::start_preloading(timescaledb).map_err(|error| {
        Box::new(
            Diagnostic::new(&rule::CLI_DEV_START_FAILED, "No PostgreSQL to run the app on")
                .reason(format!(
                    "`jadpo dev` starts a disposable PostgreSQL for a store whose address no setting gives and `--url` doesn't name, and starting one failed: {error}."
                ))
                .next("Install PostgreSQL, set the connection's address with `jadpo config set`, or name a database with `--url`"),
        )
    })?;
    for store in wanting {
        let url = server
            .create_database(&format!("dev_{store}"))
            .map_err(|error| {
                Box::new(
                    Diagnostic::new(
                        &rule::CLI_DEV_START_FAILED,
                        format!("No database for store `{store}`"),
                    )
                    .reason(format!("Creating it failed: {error}."))
                    .next("Run `jadpo dev` again"),
                )
            })?;
        out.insert(store.clone(), url);
    }
    *disposable = Some(server);
    Ok(out)
}

/// Why `jadpo dev` can't listen on `port`. A port already taken, the
/// usual case, says so in words, without the operating system's error
/// number, which differs between macOS and Linux.
fn listen_failed(port: u16, error: &std::io::Error) -> Diagnostic {
    if error.kind() == std::io::ErrorKind::AddrInUse {
        return Diagnostic::new(
            &rule::CLI_DEV_START_FAILED,
            format!("Port {port} is already in use"),
        )
        .reason(format!(
            "Another program is listening on port {port}, such as another `jadpo dev`, and only one program can listen on a port."
        ))
        .next(format!(
            "Stop what is using port {port}, or choose another with `--port`"
        ));
    }
    Diagnostic::new(
        &rule::CLI_DEV_START_FAILED,
        format!("Port {port} can't be listened on"),
    )
    .reason(format!("Listening failed: {error}."))
    .next("Choose another port with `--port`")
}

/// Replays the erasure log on this machine's stores before anything is
/// served, as a deployable does as it starts (area 15, "What erasure doesn't
/// rewrite"; chunk P4c).
fn replay_erasures(
    prepared: &Arc<Prepared>,
    urls: &BTreeMap<String, String>,
    secured: &BTreeMap<String, jadpo_host_native::Security>,
    files: &Path,
) -> Result<(), Box<Diagnostic>> {
    let plan = prepared.plan();
    let events = plan.events();
    if events.erasure.log.is_none() {
        return Ok(());
    }
    let failed = |why: String| {
        Box::new(
            Diagnostic::new(
                &rule::CLI_DEV_START_FAILED,
                "The erasure log couldn't be replayed",
            )
            .reason(why)
            .next("Check that each store can be reached, then run `jadpo dev` again"),
        )
    };
    let runtime =
        Runtime::new().map_err(|error| failed(format!("Starting it failed: {error}.")))?;
    let mut host = jadpo_host_native::NativeHost::new();
    for (store, url) in urls {
        let security = secured.get(store).cloned().unwrap_or_default();
        if let Ok(database) = postgres_secured(url, security) {
            host = host.with_store(store.clone(), database);
        }
    }
    let kept: Vec<String> = jadpo_std::connections::files(plan.connections())
        .map(|(name, _, _)| name.to_string())
        .collect();
    let host = host.with_files(DiskFiles::under(files), move |connection| {
        kept.iter().any(|name| name == connection)
    });
    runtime
        .block_on(jadpo_runtime::erasure::replay(
            &host,
            &events.erasure,
            &events.files,
        ))
        .map(|_| ())
        .map_err(|stopped| failed(format!("In `{}`: {}.", stopped.store, stopped.why)))
}

/// Whether the field key this machine gives opens what each sealed field
/// holds, as a deployable checks as it starts (area 15, "What a restore
/// needs"; chunk O5).
fn check_field_keys(
    prepared: &Arc<Prepared>,
    config: &ConfigValues,
    urls: &BTreeMap<String, String>,
    secured: &BTreeMap<String, jadpo_host_native::Security>,
) -> Result<(), Box<Diagnostic>> {
    let program = Program::new(Arc::clone(prepared)).with_config(config);
    let plan = jadpo_runtime::Executor::plan(&program);
    if plan.reseals.is_empty() {
        return Ok(());
    }
    let Some(started) = jadpo_runtime::Executor::started(&program) else {
        return Ok(());
    };
    let failed = |title: &str, why: String, next: &str| {
        Box::new(
            Diagnostic::new(&rule::CLI_DEV_START_FAILED, title.to_string())
                .reason(why)
                .next(next.to_string()),
        )
    };
    let runtime = Runtime::new().map_err(|error| {
        failed(
            "The sealed fields couldn't be checked",
            format!("Starting it failed: {error}."),
            "Run `jadpo dev` again",
        )
    })?;
    let mut host = jadpo_host_native::NativeHost::new();
    for (store, url) in urls {
        let security = secured.get(store).cloned().unwrap_or_default();
        if let Ok(database) = postgres_secured(url, security) {
            host = host.with_store(store.clone(), database);
        }
    }
    let checked = runtime.block_on(jadpo_runtime::deployable::check_field_keys(
        &host, plan, &started,
    ));
    let Err(problem) = checked else {
        return Ok(());
    };
    let message = problem["message"].as_str().unwrap_or_default().to_string();
    Err(if problem["problem"] == "field_key_missing" {
        failed(
            "A sealed field holds a value no key this machine has opens",
            message,
            "Give the key it was sealed with in `.env.local`, then run `jadpo dev` again",
        )
    } else {
        failed(
            "The sealed fields couldn't be checked",
            message,
            "Check that each store can be reached, then run `jadpo dev` again",
        )
    })
}

/// Applies each store's pending migrations, working out in Jadpo with
/// `prepared` a backfill that has no SQL form (chunk 5.6b2); how many ran.
fn migrate_all(
    urls: &BTreeMap<String, String>,
    secured: &BTreeMap<String, jadpo_host_native::Security>,
    d1: Option<(
        &jadpo_test::local_d1::LocalD1,
        &BTreeMap<String, jadpo_std::sqlite::Tables>,
    )>,
    steps: &BTreeMap<String, Vec<jadpo_std::Migration>>,
    prepared: &Arc<Prepared>,
) -> Result<usize, Box<Diagnostic>> {
    let program = Program::new(Arc::clone(prepared));
    crate::migrate::with_backfills(Some(&program), |backfills| {
        let ran = migrate_stores(urls, secured, steps, backfills)?;
        Ok(ran
            + d1.map_or(Ok(0), |(local, tables)| {
                migrate_d1(local, tables, steps, backfills)
            })?)
    })
}

/// Applies each D1 store's pending migrations to its database on the
/// local D1 (chunk Q20).
fn migrate_d1(
    local: &jadpo_test::local_d1::LocalD1,
    tables: &BTreeMap<String, jadpo_std::sqlite::Tables>,
    steps: &BTreeMap<String, Vec<jadpo_std::Migration>>,
    backfills: &dyn jadpo_runtime::Backfills,
) -> Result<usize, Box<Diagnostic>> {
    let runtime = Runtime::new().map_err(|error| {
        Box::new(
            Diagnostic::new(&rule::CLI_DEV_START_FAILED, "The runtime couldn't start")
                .reason(format!("Starting it failed: {error}."))
                .next("Run `jadpo dev` again"),
        )
    })?;
    let mut ran = 0;
    for (store, tables) in tables {
        let Some(migrations) = steps.get(store) else {
            continue;
        };
        let database = local.store(store, tables.clone());
        let done = runtime
            .block_on(jadpo_runtime::migrate_with(
                &database,
                migrations,
                backfills,
                &mut |_| std::ops::ControlFlow::Continue(()),
            ))
            .map_err(|error| Box::new(crate::migrate::migrate_failed(store, error)))?;
        ran += done.len();
    }
    Ok(ran)
}

/// Applies each store's pending migrations with `backfills`.
fn migrate_stores(
    urls: &BTreeMap<String, String>,
    secured: &BTreeMap<String, jadpo_host_native::Security>,
    steps: &BTreeMap<String, Vec<jadpo_std::Migration>>,
    backfills: &dyn jadpo_runtime::Backfills,
) -> Result<usize, Box<Diagnostic>> {
    let runtime = Runtime::new().map_err(|error| {
        Box::new(
            Diagnostic::new(&rule::CLI_DEV_START_FAILED, "The runtime couldn't start")
                .reason(format!("Starting it failed: {error}."))
                .next("Run `jadpo dev` again"),
        )
    })?;
    let mut ran = 0;
    for (store, url) in urls {
        let Some(migrations) = steps.get(store) else {
            continue;
        };
        let security = secured.get(store).cloned().unwrap_or_default();
        let database = postgres_secured(url, security).map_err(|error| {
            Box::new(
                Diagnostic::new(
                    &rule::CLI_DEV_START_FAILED,
                    format!("Store `{store}` can't be reached"),
                )
                .reason(format!("Connecting failed: {error:?}."))
                .next("Check the database URL, then run `jadpo dev` again"),
            )
        })?;
        let done = runtime
            .block_on(jadpo_runtime::migrate_with(
                &database,
                migrations,
                backfills,
                &mut |_| std::ops::ControlFlow::Continue(()),
            ))
            .map_err(|error| Box::new(crate::migrate::migrate_failed(store, error)))?;
        // The start-up check: the store has every extension its
        // migrations created, pgvector's among them (area 21).
        runtime
            .block_on(jadpo_runtime::has_extensions(&database, migrations))
            .map_err(|error| Box::new(crate::migrate::migrate_failed(store, error)))?;
        ran += done.len();
    }
    Ok(ran)
}

/// Where the databases the app runs on came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Databases {
    /// The one `--url` names.
    Url,
    /// The addresses the connections' settings hold.
    Configured,
    /// A disposable PostgreSQL, for every store.
    Disposable,
    /// Some stores configured, the rest on a disposable PostgreSQL.
    Mixed,
}

impl Databases {
    fn word(self) -> &'static str {
        match self {
            Databases::Url => "url",
            Databases::Configured => "config",
            Databases::Disposable => "disposable",
            Databases::Mixed => "mixed",
        }
    }

    fn describe(self) -> &'static str {
        match self {
            Databases::Url => "the one --url names",
            Databases::Configured => "from the connections' settings",
            Databases::Disposable => "disposable PostgreSQL, gone when dev stops",
            Databases::Mixed => "from settings, and a disposable PostgreSQL for the rest",
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn report_ready(
    out: &mut Out<'_>,
    url: Option<&str>,
    ready: &Ready,
    databases: Databases,
    providers: Option<&crate::dev_calls::Setup>,
    services: &[crate::dev_services::Shown],
    console: Option<&str>,
    sign_in: Option<&str>,
) {
    // The account-chooser page, once the app signs in through a provider.
    let sign_in = sign_in.filter(|_| signs_in_through_providers(&ready.prepared));
    if out.json {
        let data = Json::object([
            ("event", "listening".into()),
            ("url", url.map_or(Json::Null, Json::from)),
            ("routes", Json::from(ready.routes)),
            (
                "database",
                if ready.stores.is_empty() {
                    Json::Null
                } else {
                    databases.word().into()
                },
            ),
            ("settings", Json::from(ready.config.len())),
            ("providers", providers.map_or(Json::Null, providers_json)),
            (
                "services",
                if services.is_empty() {
                    Json::Null
                } else {
                    services_json(services)
                },
            ),
            ("console", console.map_or(Json::Null, Json::from)),
            (
                "inbox",
                console.map_or(Json::Null, |url| format!("{url}/mail").into()),
            ),
            ("signIn", sign_in.map_or(Json::Null, Json::from)),
            (
                "tokens",
                if url.is_some() && crate::dev_token::takes_external_tokens(&ready.prepared) {
                    "local".into()
                } else {
                    Json::Null
                },
            ),
        ]);
        out.json(data, &[], &BTreeMap::new());
        return;
    }
    let routes = if ready.routes == 1 {
        "1 route".to_string()
    } else {
        format!("{} routes", ready.routes)
    };
    let mut rows = vec![("routes".to_string(), routes)];
    if !ready.config.is_empty() {
        rows.push((
            "settings".to_string(),
            format!("{} checked", ready.config.len()),
        ));
    }
    if !ready.stores.is_empty() && url.is_some() {
        rows.push(("database".to_string(), databases.describe().to_string()));
    }
    let providers = providers.filter(|setup| !setup.connections.is_empty());
    if let Some(setup) = providers {
        rows.push(("providers".to_string(), providers_row(setup)));
    }
    if !services.is_empty() {
        rows.push(("services".to_string(), services_row(services)));
    }
    if let Some(console) = console {
        rows.push((
            "console".to_string(),
            format!("{console} · what each request did"),
        ));
        // The inbox, once the app sends mail.
        if ready.prepared.plan().events().emails.connection.is_some() {
            rows.push((
                "inbox".to_string(),
                format!("{console}/mail · mail caught, never sent"),
            ));
        }
    }
    if let Some(page) = sign_in {
        rows.push((
            "sign-in".to_string(),
            format!("{page} · test accounts in the provider's place"),
        ));
    }
    // External tokens, from the session's local issuer in the
    // provider's place.
    if url.is_some() && crate::dev_token::takes_external_tokens(&ready.prepared) {
        rows.push((
            "tokens".to_string(),
            "local issuer · jadpo dev token <user-id>".to_string(),
        ));
    }
    let text = match url {
        Some(url) => format!("listening on {url}"),
        None => "checked; serving nothing (--no-run)".to_string(),
    };
    let mut screen = Screen::new().with(Block::Status {
        outcome: Outcome::Success,
        text,
        rows,
    });
    let mut alerts = providers.map(providers_alerts).unwrap_or_default();
    alerts.extend(services.iter().filter_map(|service| service.alert.clone()));
    if !alerts.is_empty() {
        screen.push(Block::Alerts(alerts));
    }
    out.screen(screen);
    let keys = Screen::new().with(Block::KeyBar {
        label: "serving".to_string(),
        facts: vec![Fact::plain("saves reload")],
        keys: vec![("ctrl-c".to_string(), "quit".to_string())],
    });
    let _ = out.err.write_all(keys.render(&out.err_style).as_bytes());
    let _ = out.err.flush();
}

/// Serves the developer console on this machine, on the port after `port`,
/// or one the system chooses when that is taken, for the app at `app`;
/// `None` when neither can be listened on, and the commands still read
/// what it would show.
fn serve_console(root: &Path, port: u16, app: &str) -> Option<Server> {
    let listener = listen_beside(port, 1)?;
    let console = crate::console::Console::new(root, app.to_string());
    let make: MakeHandler = Arc::new(move |_: &WorkerThread| {
        Box::new(ConsoleHandler(console.clone())) as Box<dyn Handler>
    });
    jadpo_host_native::http::serve(listener, 1, make).ok()
}

/// A listener on this machine `step` ports up from `port`, or on one the
/// system chooses when that is taken or `port` was the system's choice.
fn listen_beside(port: u16, step: u16) -> Option<TcpListener> {
    port.checked_add(step)
        .filter(|_| port != 0)
        .and_then(|next| TcpListener::bind(("127.0.0.1", next)).ok())
        .or_else(|| TcpListener::bind(("127.0.0.1", 0)).ok())
}

/// Whether the program signs people in through a provider.
fn signs_in_through_providers(prepared: &Prepared) -> bool {
    prepared
        .plan()
        .routes()
        .identity
        .as_ref()
        .and_then(|identity| identity.providers.as_ref())
        .is_some_and(|providers| !providers.providers.is_empty())
}

/// Serves the local issuer's account-chooser page on `listener` (chunk
/// A7c), its issuer made from the session's key `seed` and giving codes
/// from `codes`, which the app's workers take them from; `None` when it
/// can't be served, and sign-in through a provider stops at the start.
fn serve_sign_in(
    listener: TcpListener,
    root: &Path,
    seed: Arc<str>,
    codes: jadpo_runtime::http::local_issuer::Codes,
    shared: Arc<Shared>,
) -> Option<Server> {
    let accounts = crate::dev_accounts::KeptAccounts::under(root);
    let make: MakeHandler = Arc::new(move |_: &WorkerThread| {
        let issuer = jadpo_runtime::http::local_issuer::LocalIssuer::from_seed(&seed)
            .map(|issuer| issuer.with_codes(codes.clone()));
        Box::new(SignInHandler {
            issuer,
            accounts: accounts.clone(),
            current: Current {
                shared: Arc::clone(&shared),
                program: RefCell::new(None),
            },
        }) as Box<dyn Handler>
    });
    jadpo_host_native::http::serve(listener, 1, make).ok()
}

/// Answers the account-chooser page from the program being served now.
struct SignInHandler {
    issuer: Option<jadpo_runtime::http::local_issuer::LocalIssuer>,
    accounts: crate::dev_accounts::KeptAccounts,
    current: Current,
}

impl Handler for SignInHandler {
    fn handle(
        &self,
        request: jadpo_runtime::http::Request,
    ) -> jadpo_runtime::LocalFuture<'_, jadpo_runtime::http::Response> {
        use jadpo_runtime::http::account_chooser::{Chooser, registrations};
        let response = match &self.issuer {
            Some(issuer) => {
                let program = self.current.program();
                let registrations =
                    registrations(program.started(), program.plan().routes().identity.as_ref());
                let host = NativeHost::new();
                Chooser {
                    issuer,
                    registrations: &registrations,
                    accounts: &self.accounts,
                    random: &|bytes: &mut [u8]| host.random(bytes),
                    now: host.now_ms().unwrap_or_default(),
                }
                .answer(&request)
            }
            None => jadpo_runtime::http::Response {
                status: 503,
                ..jadpo_runtime::http::Response::default()
            },
        };
        Box::pin(async move { response })
    }
}

/// Answers the developer console's pages.
struct ConsoleHandler(crate::console::Console);

impl Handler for ConsoleHandler {
    fn handle(
        &self,
        request: jadpo_runtime::http::Request,
    ) -> jadpo_runtime::LocalFuture<'_, jadpo_runtime::http::Response> {
        let response = self.0.answer(&request);
        Box::pin(async move { response })
    }
}

fn lock<T>(held: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match held.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// What the provider connections' calls do (chunk 7.2d): one line for
/// those let through to the sandbox, and one alert for each that stays
/// faked because a setting its sandbox needs has no value.
fn report_providers(out: &mut Out<'_>, setup: &crate::dev_calls::Setup) {
    if setup.connections.is_empty() {
        return;
    }
    if out.json {
        let data = Json::object([
            ("event", "providers".into()),
            ("providers", providers_json(setup)),
        ]);
        out.json(data, &[], &BTreeMap::new());
        return;
    }
    let mut screen = Screen::new().with(Block::Status {
        outcome: Outcome::Success,
        text: "Provider calls changed".to_string(),
        rows: vec![("providers".to_string(), providers_row(setup))],
    });
    let alerts = providers_alerts(setup);
    if !alerts.is_empty() {
        screen.push(Block::Alerts(alerts));
    }
    out.screen(screen);
}

/// How the services stand changed on a reload (chunk K11): the
/// `services` row and what needs doing.
fn report_services(out: &mut Out<'_>, services: &[crate::dev_services::Shown]) {
    if out.json {
        let data = Json::object([
            ("event", "services".into()),
            ("services", services_json(services)),
        ]);
        out.json(data, &[], &BTreeMap::new());
        return;
    }
    let mut screen = Screen::new().with(Block::Status {
        outcome: Outcome::Success,
        text: "Services changed".to_string(),
        rows: vec![("services".to_string(), services_row(services))],
    });
    let alerts: Vec<String> = services
        .iter()
        .filter_map(|service| service.alert.clone())
        .collect();
    if !alerts.is_empty() {
        screen.push(Block::Alerts(alerts));
    }
    out.screen(screen);
}

/// Each service: its connection, image, state, address and what needs
/// doing.
fn services_json(services: &[crate::dev_services::Shown]) -> Json {
    Json::array(services.iter().map(|service| {
        Json::object([
            ("connection", Json::from(service.connection.as_str())),
            ("image", Json::from(service.image.as_str())),
            ("state", Json::from(service.state.word())),
            (
                "address",
                service.address.as_deref().map_or(Json::Null, Json::from),
            ),
            (
                "alert",
                service.alert.as_deref().map_or(Json::Null, Json::from),
            ),
        ])
    }))
}

/// Each service as one row says it: `pdfs on 127.0.0.1:55012 · scans
/// waits for acceptance`.
fn services_row(services: &[crate::dev_services::Shown]) -> String {
    use crate::dev_services::State;
    services
        .iter()
        .map(|service| {
            let name = &service.connection;
            match (service.state, &service.address) {
                (State::Running, Some(address)) => {
                    format!("{name} on {}", address.trim_start_matches("http://"))
                }
                (State::Running, None) => format!("{name} running"),
                (State::Waiting, _) => format!("{name} waits for acceptance"),
                (State::NoEngine, _) => format!("{name} not running"),
                (State::Faked, _) => format!("{name} faked"),
                (State::Failed, _) => format!("{name} didn't start"),
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Each provider connection, the operations let through to its sandbox
/// and the variables that keep it faked.
fn providers_json(setup: &crate::dev_calls::Setup) -> Json {
    Json::array(setup.connections.iter().map(|connection| {
        Json::object([
            ("connection", Json::from(connection.name.as_str())),
            (
                "sandbox",
                Json::array(connection.sandbox.iter().map(String::as_str)),
            ),
            (
                "unset",
                Json::array(connection.unset.iter().map(String::as_str)),
            ),
        ])
    }))
}

/// What each provider connection's calls do, as one row says it:
/// `couriers faked · ledger: bookings.get to the sandbox`.
fn providers_row(setup: &crate::dev_calls::Setup) -> String {
    setup
        .connections
        .iter()
        .map(|connection| {
            if setup.services.contains(&connection.name) {
                format!("{} to its service", connection.name)
            } else if connection.sandbox.is_empty() {
                format!("{} faked", connection.name)
            } else {
                format!(
                    "{}: {} to the sandbox",
                    connection.name,
                    connection.sandbox.join(", ")
                )
            }
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// An alert for each connection that stays faked because a setting its
/// sandbox needs has no value, naming the variable to set.
fn providers_alerts(setup: &crate::dev_calls::Setup) -> Vec<String> {
    setup
        .connections
        .iter()
        .filter(|connection| !connection.unset.is_empty())
        .map(|connection| {
            format!(
                "`{}` stays faked: set {} in `.env.local` for its sandbox",
                connection.name,
                connection
                    .unset
                    .iter()
                    .map(|variable| format!("`{variable}`"))
                    .collect::<Vec<_>>()
                    .join(" and ")
            )
        })
        .collect()
}

fn rule_line(out: &mut Out<'_>, time: &str, saved: &[String], what: &str) {
    if out.json {
        return;
    }
    let mut long = vec![time.to_string()];
    long.extend(saved.iter().cloned());
    long.push(what.to_string());
    let short = vec![
        time.to_string(),
        format!("{} files changed", saved.len()),
        what.to_string(),
    ];
    out.screen(Screen::new().with(Block::Rule {
        long,
        short,
        changes: Vec::new(),
        plain: "dev".to_string(),
    }));
}

fn report_errors(
    out: &mut Out<'_>,
    root: &Path,
    cwd: &Path,
    problems: &[Diagnostic],
    sources: &BTreeMap<String, String>,
    serving: bool,
) {
    if out.json {
        let data = Json::object([("event", "errors".into()), ("serving", serving.into())]);
        out.json(data, problems, sources);
        return;
    }
    let shown = jadpo_db::shown_root(cwd, root);
    let mut screen = Screen::new();
    for problem in problems {
        screen.push(Block::diagnostic_from(problem, sources, shown.as_deref()));
    }
    let errors = problems.len();
    let mut facts = vec![Fact::problem(format!(
        "{errors} {}",
        if errors == 1 { "error" } else { "errors" }
    ))];
    facts.push(Fact::plain(if serving {
        "still serving the last good version"
    } else {
        "waiting for a save that fixes them"
    }));
    screen.push(Block::summary(
        Outcome::Failure,
        "not running this version",
        facts,
    ));
    out.screen(screen);
}

fn report_failure(out: &mut Out<'_>, problem: Diagnostic) {
    if out.json {
        out.json(
            Json::object([("event", "stopped".into())]),
            &[problem],
            &BTreeMap::new(),
        );
        return;
    }
    let screen = Screen::new().with(Block::diagnostic(
        &problem,
        &BTreeMap::<String, String>::new(),
    ));
    let _ = out.err.write_all(screen.render(&out.err_style).as_bytes());
    let _ = out.err.flush();
}

/// SIGTERM and ctrl-c couldn't be watched, for the reason `why`: said once
/// as it starts, and the session carries on without them.
fn report_unwatched(out: &mut Out<'_>, why: &str) {
    let problem = unwatched(why);
    if out.json {
        out.json(
            Json::object([("event", "signals".into()), ("watched", false.into())]),
            &[problem],
            &BTreeMap::new(),
        );
        return;
    }
    let screen = Screen::new().with(Block::diagnostic(
        &problem,
        &BTreeMap::<String, String>::new(),
    ));
    let _ = out.err.write_all(screen.render(&out.err_style).as_bytes());
    let _ = out.err.flush();
}

/// The `cli.signal_handler_failed` diagnostic for the reason `why`.
fn unwatched(why: &str) -> Diagnostic {
    let why = why.trim_end_matches('.');
    Diagnostic::new(
        &rule::CLI_SIGNAL_HANDLER_FAILED,
        "SIGTERM and ctrl-c can't be watched, so `jadpo dev` runs without them",
    )
    .reason(format!(
        "Watching them failed: {why}. A signal now ends `jadpo dev` at once, and background work it was running waits for its lease to end before a tick runs it again."
    ))
    .next("Stop `jadpo dev` and run it again; if the reason says too many files are open, raise the limit first with `ulimit -n 4096`")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Signals that can't be watched are said once, and the session goes
    /// on (area 12, "Running background work").
    #[test]
    fn signals_that_cant_be_watched_are_said_with_their_rule() {
        let problem = unwatched("Too many open files (os error 24)");
        assert_eq!(problem.rule.id, "cli.signal_handler_failed");
        assert_eq!(
            problem.message,
            "SIGTERM and ctrl-c can't be watched, so `jadpo dev` runs without them"
        );
        let reason = problem.reason.expect("a reason");
        assert!(
            reason.starts_with("Watching them failed: Too many open files (os error 24). "),
            "{reason}"
        );
    }

    /// A taken port says so in words, the same on macOS and Linux, whose
    /// error numbers for it differ (roadmap D13b2c).
    #[test]
    fn a_taken_port_says_so_without_the_systems_number() {
        let held = TcpListener::bind(("127.0.0.1", 0)).expect("a port");
        let port = held.local_addr().expect("its address").port();
        let error = TcpListener::bind(("127.0.0.1", port)).expect_err("taken");
        let problem = listen_failed(port, &error);
        assert_eq!(problem.message, format!("Port {port} is already in use"));
        let reason = problem.reason.expect("a reason");
        assert!(
            reason.starts_with("Another program is listening"),
            "{reason}"
        );
        assert!(!reason.contains("os error"), "{reason}");
    }

    #[test]
    fn a_refused_sign_in_shows_its_reason_under_its_request() {
        let plain = |_: Token, text: &str| text.to_string();
        let refused = jadpo_runtime::SignInRefused {
            reason: "refused_by_app",
            failure: Some("SignUpClosed".to_string()),
        };
        assert_eq!(
            refusal_line(&refused, &plain),
            "  └─ sign-in refused · refused_by_app · SignUpClosed\n"
        );
        let refused = jadpo_runtime::SignInRefused {
            reason: "code_invalid",
            failure: None,
        };
        assert_eq!(
            refusal_line(&refused, &plain),
            "  └─ sign-in refused · code_invalid\n"
        );
    }

    fn shown(
        position: u32,
        operation: &str,
        state: jadpo_runtime::steps::StepState,
        source: Option<jadpo_runtime::capability::Source>,
    ) -> jadpo_runtime::steps::Shown {
        jadpo_runtime::steps::Shown {
            position,
            operation: operation.to_string(),
            state,
            trail: Vec::new(),
            source,
        }
    }

    /// Each step a run reached is a line of its trace: its place, its
    /// operation, where its answer came from and what became of it; a
    /// step given back from the record says only that (chunk 7.5f).
    #[test]
    fn a_step_shows_its_place_operation_source_and_state() {
        use jadpo_runtime::capability::Source;
        use jadpo_runtime::steps::StepState;
        let plain = |_: Token, text: &str| text.to_string();
        let cases = [
            (
                shown(
                    1,
                    "pay.customers.create",
                    StepState::Replayed,
                    Some(Source::Replayed),
                ),
                "  └─ step 1 · pay.customers.create · replayed\n",
            ),
            (
                shown(2, "sheets.put", StepState::Answered, Some(Source::Live)),
                "  └─ step 2 · sheets.put · live · answered\n",
            ),
            (
                shown(
                    3,
                    "pay.subscriptions.create",
                    StepState::InDoubt,
                    Some(Source::Generated),
                ),
                "  └─ step 3 · pay.subscriptions.create · generated · in doubt\n",
            ),
            (
                shown(
                    3,
                    "pay.subscriptions.create",
                    StepState::Failed("card_declined".into()),
                    Some(Source::Scripted),
                ),
                "  └─ step 3 · pay.subscriptions.create · scripted · card_declined\n",
            ),
            (
                shown(2, "sheets.put", StepState::Diverged, None),
                "  └─ step 2 · sheets.put · diverged\n",
            ),
            (
                shown(
                    3,
                    "pay.subscriptions.create",
                    StepState::OutcomeUnknown,
                    None,
                ),
                "  └─ step 3 · pay.subscriptions.create · outcome unknown\n",
            ),
        ];
        for (step, line) in cases {
            assert_eq!(step_line(&step, &plain), line);
        }
    }

    fn attempt(state: &str) -> StepsLine {
        use jadpo_runtime::capability::Source;
        use jadpo_runtime::steps::{RunSteps, StepState};
        let mut id = [0u8; 16];
        id[12..].copy_from_slice(&[0x41, 0xd7, 0xe0, 0x9a]);
        StepsLine {
            id,
            subscriber: "billing.start_subscription".into(),
            state: state.into(),
            steps: vec![RunSteps {
                action: "subscribe".into(),
                steps: vec![
                    shown(
                        1,
                        "pay.customers.create",
                        StepState::Replayed,
                        Some(Source::Replayed),
                    ),
                    shown(2, "pay.subscriptions.create", StepState::Diverged, None),
                ],
            }],
        }
    }

    /// Writes `event` as a terminal with colour off shows it, or as
    /// `--json`.
    fn written(event: &Event, json: bool) -> String {
        let env = Environment::empty()
            .with_terminals(true, true, true)
            .with_var("TERM", "xterm-256color")
            .with_var("NO_COLOR", "1");
        let (mut out, mut err) = (Vec::new(), Vec::new());
        {
            let mut screen = Out {
                out: &mut out,
                err: &mut err,
                style: Style::detect(&env, json, ColorChoice::Auto, Stream::Stdout),
                err_style: Style::detect(&env, json, ColorChoice::Auto, Stream::Stderr),
                json,
            };
            screen.event(event);
        }
        String::from_utf8(out).expect("text")
    }

    /// A delivery whose action reached steps is a line of its own, as a
    /// schedule's run is, with each step under it and, when it needs an
    /// operator, the command that shows it (chunk 7.5f).
    #[test]
    fn a_delivery_with_steps_is_a_line_with_its_steps_and_what_to_do() {
        assert_eq!(
            written(&Event::Delivery(attempt("diverged")), false),
            "41d7e09a  subscriber billing.start_subscription ◆ diverged\n  └─ step 1 · pay.customers.create · replayed\n  └─ step 2 · pay.subscriptions.create · diverged\n  → jadpo deliveries show 41d7e09a\n"
        );
        let succeeded = written(&Event::Delivery(attempt("succeeded")), false);
        assert!(
            succeeded.starts_with("41d7e09a  subscriber billing.start_subscription ✓ succeeded\n"),
            "{succeeded}"
        );
        assert!(!succeeded.contains("jadpo deliveries show"), "{succeeded}");
        let retrying = written(&Event::Delivery(attempt("pending")), false);
        assert!(retrying.contains("○ retrying\n"), "{retrying}");

        let json = written(&Event::Delivery(attempt("diverged")), true);
        let document: serde_json::Value = serde_json::from_str(json.trim()).expect("JSON");
        assert_eq!(document["data"]["event"], "delivery");
        assert_eq!(document["data"]["state"], "diverged");
        assert_eq!(
            document["data"]["delivery"],
            "00000000000000000000000041d7e09a"
        );
        assert_eq!(
            document["data"]["steps"],
            serde_json::json!([
                { "action": "subscribe", "step": 1, "operation": "pay.customers.create", "state": "replayed", "trail": [], "code": null, "source": "replayed" },
                { "action": "subscribe", "step": 2, "operation": "pay.subscriptions.create", "state": "diverged", "trail": [], "code": null, "source": null },
            ])
        );
    }

    /// A request whose action kept a record shows its steps in place of
    /// their calls; its other calls stay as they were (chunk 7.5f).
    #[test]
    fn a_requests_steps_show_in_place_of_their_calls() {
        use jadpo_runtime::capability::{Ended, Logged, Repeat, Source};
        use jadpo_runtime::steps::{RunSteps, StepState};
        let call = |operation: &str, step: Option<u32>| Logged {
            connection: "pay".into(),
            operation: operation.into(),
            repeat: Repeat::Keyed,
            source: Source::Generated,
            at: 0,
            took_ms: None,
            ended: Ended::Answered,
            step,
        };
        let line = Line {
            flags: crate::trace::Flags::default(),
            id: "9c1f0a2b-0000".into(),
            method: "POST".into(),
            path: "/partners/subscriptions".into(),
            status: 204,
            code: None,
            route: None,
            millis: 38,
            address: None,
            fault: None,
            calls: vec![call("plans.get", None), call("customers.create", Some(1))],
            refused: None,
            steps: vec![RunSteps {
                action: "subscribe_now".into(),
                steps: vec![shown(
                    1,
                    "pay.customers.create",
                    StepState::Answered,
                    Some(Source::Generated),
                )],
            }],
        };
        assert_eq!(
            written(&Event::Request(line), false),
            "9c1f0a2b  POST /partners/subs…               204   38 ms\n  └─ pay.plans.get · generated · answered\n  └─ step 1 · pay.customers.create · generated · answered\n"
        );
    }
}
