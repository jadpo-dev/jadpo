//! What a deployable's generated code hands its host, and what both hosts
//! start it with (roadmap chunks 8.1o, 8.2b, 8.2d and 8.4c;
//! docs/compiler-runtime.md §2.6, "A native deployable" and "A Workers
//! deployable"): the compiled program, the build stamp and each store's
//! migrations, as constants ([`Deployable`]). The native host's `main` and
//! the Workers host's handlers take the same [`Deployable`] and start it
//! through this module, so both start a program the same way and log
//! alike:
//!
//! - [`start`]: the program made, its settings read from what the host
//!   gives (the environment natively, the bindings on Workers) and its
//!   `client_address:` source accepted on the target, or every problem
//!   that stops the start, each with its `problem` code and a `message`
//!   naming a setting by its variable and never its value
//!   ([`setting_problem`], [`client_address_refused`]);
//! - [`compare_stores`]: each store compared with the migrations the
//!   build holds ([`compare_store`]), one behind, ahead or changed, or
//!   with no driver, a problem ([`pending`], [`diverged`], [`unaddressed`])
//!   and one it can't reach told apart, which the native host waits for
//!   ([`waiting`]), a Worker checks again at its next request and a tick
//!   doesn't wait for;
//! - [`unbuilt`]: each connection whose driver wasn't built
//!   ([`NotBuilt`]), as `runtime.started` and `runtime.ticked` list it;
//! - [`Log`]: each event one JSON object a line, its keys sorted,
//!   carrying the stamp, through the host's sink (standard output
//!   natively, the console on Workers, which Workers Logs reads);
//! - [`Logged`]: what `Serving` does, logged: each fault behind a 500 with
//!   its `.jadpo` frames (areas 4 and 17), and each tick's result as
//!   `runtime.ticked` ([`ticked_fields`]), so a store a tick can't work in
//!   is logged wherever it ticks: a native server's timer, its `tick`
//!   command and a Worker's cron.

use std::fmt;

use jadpo_std::Unreadable;
use jadpo_std::schedule::SchedulesPlan;
use serde_json::{Map, Value, json};

use crate::compiled::Program;
use crate::config::{self, ConfigValues, Mode, ProblemKind, StartProblem, Variables};
use crate::http::address::{ClientAddress, NotAccepted, Target};
use crate::schedules::{Ran, Ticked};
use crate::serve::{Answered, Observer};
use crate::{Database, Executor, MigrateError, StoreError};

/// What a generated deployable hands its host.
#[derive(Clone, Copy, Debug)]
pub struct Deployable {
    /// The compiled program on the calling thread: the generated crate's
    /// `program`, which decodes its plan once for the process.
    pub program: fn() -> Result<Program, Unreadable>,
    pub stamp: Stamp,
    /// Each database the project keeps migrations in, with its migrations
    /// in the order they apply, as the project held them when it was built.
    pub stores: &'static [Store],
    /// The app's name and the deployable's, as Cloudflare names a Worker
    /// (`repair-cafe-kiosk`): what its services' network and containers
    /// are named from (area 11, "Services"; chunk K11b).
    pub qualified: &'static str,
}

/// The build stamp (area 18, "Production builds"; docs/compiler-runtime.md
/// §2.8): a constant in the deployable, and on every event it logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    /// The build id, `b_` and twelve hex digits of a digest of the source
    /// the deployable reaches, the compiler, the target and the lock.
    pub build: &'static str,
    /// The commit it was built from, when the project is in git.
    pub commit: Option<&'static str>,
    /// Whether the tree held changes the commit doesn't, or had no commit.
    pub modified: bool,
    /// The Jadpo version that built it.
    pub compiler: &'static str,
    pub deployable: &'static str,
    /// `native` or `wasm`, as `target:` names it.
    pub target: &'static str,
}

impl Stamp {
    /// What one release is called apart from another: the commit it was
    /// built from, cut short, or its build when the commit isn't all of it.
    pub fn release(&self) -> String {
        match self.commit.filter(|_| !self.modified) {
            Some(commit) => commit.chars().take(12).collect(),
            None => self.build.to_string(),
        }
    }
}

/// A database the project keeps migrations in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Store {
    /// The store's connection.
    pub name: &'static str,
    pub migrations: &'static [Migration],
}

/// One migration of a store: its folder's name and the digest the store
/// records for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Migration {
    pub name: &'static str,
    pub digest: &'static str,
}

/// Where a deployable's lines go: standard output natively, the console
/// on Workers.
pub type Sink = fn(&str);

/// A deployable's log: one JSON object a line, each carrying the build
/// stamp.
#[derive(Clone, Copy)]
pub struct Log {
    stamp: Stamp,
    sink: Sink,
}

impl fmt::Debug for Log {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Log")
            .field("stamp", &self.stamp)
            .finish_non_exhaustive()
    }
}

impl Log {
    /// The log of the deployable stamped `stamp`, its lines given to
    /// `sink`.
    pub fn new(stamp: Stamp, sink: Sink) -> Log {
        Log { stamp, sink }
    }

    /// The stamp each line carries.
    pub fn stamp(&self) -> Stamp {
        self.stamp
    }

    /// Makes a panic, which is always Jadpo's own mistake, one line of
    /// this log, `runtime.panicked`, its frame the part of Jadpo it
    /// happened in (`runtime: http`, [`panicked_component`]) rather than
    /// the Rust file and line, and never the panic's message, which may
    /// hold a value (area 17, "Errors point at the `.jadpo` line"). On
    /// Workers the instance then aborts, as a panic always does there.
    pub fn on_panic(self) {
        std::panic::set_hook(Box::new(move |info| {
            let file = info.location().map(|location| location.file());
            self.event("runtime.panicked", panicked_fields(file));
        }));
    }

    /// Logs `event` with `fields`.
    pub fn event<const N: usize>(&self, event: &str, fields: [(&str, Value); N]) {
        (self.sink)(&self.line(event, fields));
    }

    /// Logs `event` with `fields` already put together.
    pub fn event_of(&self, event: &str, fields: Map<String, Value>) {
        (self.sink)(&self.line_of(event, fields));
    }

    /// `event` with the stamp, then `fields`, as one line of JSON, its
    /// keys sorted.
    pub fn line<const N: usize>(&self, event: &str, fields: [(&str, Value); N]) -> String {
        let mut map = Map::new();
        for (key, value) in fields {
            map.insert(key.into(), value);
        }
        self.line_of(event, map)
    }

    /// [`Self::line`], of `fields` already put together.
    pub fn line_of(&self, event: &str, mut fields: Map<String, Value>) -> String {
        let mut out = Map::new();
        out.insert("event".into(), event.into());
        out.insert("build".into(), self.stamp.build.into());
        out.insert(
            "commit".into(),
            self.stamp.commit.map_or(Value::Null, Value::from),
        );
        out.insert("modified".into(), self.stamp.modified.into());
        out.insert("compiler".into(), self.stamp.compiler.into());
        out.insert("deployable".into(), self.stamp.deployable.into());
        out.insert("target".into(), self.stamp.target.into());
        out.append(&mut fields);
        Value::Object(out).to_string()
    }
}

/// What `runtime.panicked` says of a panic in the Rust file `file`: its
/// one frame, `runtime: <component>`, and that it is a bug in Jadpo, with
/// where to report it. Nothing else of the panic.
pub fn panicked_fields(file: Option<&str>) -> [(&'static str, Value); 3] {
    [
        (
            "stack",
            Value::Array(vec![Value::from(format!(
                "{}{}",
                crate::RUNTIME_FRAME,
                panicked_component(file)
            ))]),
        ),
        ("bug_in_jadpo", true.into()),
        ("report", crate::fault::BUG_REPORT_URL.into()),
    ]
}

/// The part of Jadpo a Rust file is, as a frame names it, never its path:
/// a module of the runtime by its own name (`http` for
/// `jadpo-runtime/src/http/mod.rs`), one of another Jadpo crate after the
/// crate's (`drivers/postgres`), the program a build generated as
/// `compiled program`, Rust's own library as `rust std`, and a package
/// Jadpo depends on by its name (`tokio`).
pub fn panicked_component(file: Option<&str>) -> String {
    let Some(file) = file else {
        return "unknown".to_string();
    };
    let segments: Vec<&str> = file
        .split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .collect();
    let module = |rest: &[&str]| -> String {
        let mut parts: Vec<String> = rest
            .iter()
            .map(|part| part.strip_suffix(".rs").unwrap_or(part).to_string())
            .collect();
        if parts
            .last()
            .is_some_and(|last| matches!(last.as_str(), "mod" | "lib" | "main"))
        {
            parts.pop();
        }
        parts.join("/")
    };
    // The last `jadpo-<crate>/src/` in the path, and what follows it.
    let jadpo = segments
        .windows(2)
        .enumerate()
        .rev()
        .find_map(|(at, pair)| match pair {
            [krate, "src"] => krate
                .strip_prefix("jadpo-")
                .map(|krate| (krate, segments.get(at + 2..).unwrap_or_default())),
            _ => None,
        });
    // A package's folder before its `src/`: its name and version,
    // `tokio-1.40.0`.
    let package = segments
        .windows(2)
        .rev()
        .find_map(|pair| match pair {
            [folder, "src"] => Some(*folder),
            _ => None,
        })
        .map(|folder| match folder.rsplit_once('-') {
            Some((name, version)) if version.starts_with(|c: char| c.is_ascii_digit()) => {
                name.to_string()
            }
            _ => folder.to_string(),
        });
    let named = if let Some((krate, rest)) = jadpo {
        let module = module(rest);
        match (krate, module.is_empty()) {
            ("runtime", true) => "runtime".to_string(),
            ("runtime", false) => module,
            (_, true) => krate.to_string(),
            (_, false) => format!("{krate}/{module}"),
        }
    } else if matches!(segments.first(), Some(&"program" | &"deployable")) {
        "compiled program".to_string()
    } else if segments.contains(&"rustc") || segments.contains(&"library") {
        "rust std".to_string()
    } else if let Some(package) = package {
        package
    } else {
        "unknown".to_string()
    };
    // Only a name's own characters: nothing a path could carry.
    let clean: String = named
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/' | ' '))
        .take(64)
        .collect();
    if clean.is_empty() {
        "unknown".to_string()
    } else {
        clean
    }
}

/// What a deployable logs of what `Serving` does, on either host (chunk
/// 8.4c): each fault behind a 500 with its `.jadpo` frames (areas 4 and
/// 17) as `operation.failed`, and each tick's result as `runtime.ticked`
/// ([`ticked_fields`]), naming the connections whose drivers the host
/// serving it didn't build.
#[derive(Debug)]
pub struct Logged {
    log: Log,
    unbuilt: Value,
}

impl Logged {
    /// Logs to `log`, on a host whose factory didn't build `unbuilt`.
    pub fn new<U: NotBuilt>(log: Log, unbuilt: &[U]) -> Logged {
        Logged {
            log,
            unbuilt: self::unbuilt(unbuilt),
        }
    }
}

impl Logged {
    /// A 500 no fault is behind: what the runtime raises when a connection
    /// can't be used as deployed (`misconfigured`) or a call's outcome is
    /// unknown. Its answer says no more than its code, so this line is all
    /// an operator gets: the code, the route and the connection that failed.
    fn refused(&self, answered: &Answered<'_>) {
        if answered.response.status != 500 {
            return;
        }
        let code: Option<String> = serde_json::from_slice::<Value>(&answered.response.body)
            .ok()
            .and_then(|body| body.get("error")?.get("code")?.as_str().map(str::to_string));
        // A page's body is HTML, so what its route said is on the response.
        let code = code.or_else(|| {
            page_fault(answered)?;
            answered.response.code.clone()
        });
        let Some(code) = code else {
            return;
        };
        let connection = answered.spans.iter().find_map(|span| match &span.kind {
            crate::spans::Kind::Call { connection, .. }
                if span.ended != crate::spans::Ended::Value =>
            {
                Some(connection.clone())
            }
            _ => None,
        });
        self.failed(
            answered,
            [
                ("classification", code.as_str().into()),
                ("connection", connection.map_or(Value::Null, Value::from)),
                (
                    "route",
                    answered
                        .response
                        .route
                        .as_deref()
                        .map_or(Value::Null, Value::from),
                ),
                (
                    "request_id",
                    answered
                        .response
                        .header("x-request-id")
                        .map_or(Value::Null, Value::from),
                ),
                ("path", path(answered)),
                ("path_key", path_key(answered)),
            ],
        );
    }
}

/// Which of a page's routes went wrong, and the fingerprint its report has
/// too (area 17, "A page's report"; chunk PG12).
fn page_fault<'a>(answered: &'a Answered<'_>) -> Option<&'a crate::telemetry::incoming::PageFault> {
    answered.response.outside.as_ref()?.page.as_deref()
}

/// The path the request took (area 16, "Path IDs"; chunk E1), which the
/// build's manifest decodes.
fn path(answered: &Answered<'_>) -> Value {
    answered
        .response
        .path()
        .map_or(Value::Null, |id| Value::from(id.path.as_str()))
}

/// A request's fault's frames as area 17 logs them, innermost first: the
/// fault's own ([`crate::Fault::stack`]), then the route's, where every
/// request starts (`domains/ordering/routes/orders.jadpo:8  route POST
/// /orders`). A fault the runtime raised with no frame of the app's
/// happened in its own handling of the request: `runtime: requests`.
pub fn request_stack(answered: &Answered<'_>, fault: &crate::Fault) -> Vec<String> {
    let mut stack = fault.frames_logged(answered.program.places());
    if stack.is_empty() {
        stack.push(format!("{}requests", crate::RUNTIME_FRAME));
    }
    let plan = answered.program.plan();
    // A page has no line of its own to name: the route it called has.
    let label = page_fault(answered)
        .and_then(|page| page.called.as_deref())
        .or(answered.response.route.as_deref());
    let route = label.and_then(|label| {
        plan.routes?
            .routes
            .iter()
            .find(|route| route.label() == label)
    });
    if let Some(route) = route {
        stack.push(format!(
            "{}:{}  route {}",
            route.file,
            route.line,
            route.label()
        ));
    }
    crate::cut_stack(stack)
}

/// The path's key, which compares it across builds.
fn path_key(answered: &Answered<'_>) -> Value {
    answered
        .response
        .path()
        .map_or(Value::Null, |id| Value::from(id.key.as_str()))
}

impl Logged {
    /// Logs `operation.failed` for `answered` with `fields`, and for a
    /// socket's `opened:` or `closed:` the socket's id (area 7, "When a
    /// socket opens and closes").
    fn failed<const N: usize>(&self, answered: &Answered<'_>, fields: [(&str, Value); N]) {
        let mut map = Map::new();
        for (key, value) in fields {
            map.insert(key.into(), value);
        }
        if let Some(id) = crate::socket::hook_id(answered.request) {
            map.insert("socket_id".into(), id.into());
        }
        if let Some(page) = page_fault(answered) {
            map.insert(
                "called".into(),
                page.called.as_deref().map_or(Value::Null, Value::from),
            );
            map.insert("fingerprint".into(), page.fingerprint.as_str().into());
        }
        self.log.event_of("operation.failed", map);
    }
}

impl Observer for Logged {
    fn answered(&self, answered: &Answered<'_>) {
        let Some(fault) = &answered.response.fault else {
            self.refused(answered);
            return;
        };
        self.failed(
            answered,
            [
                ("classification", fault.kind.classification().into()),
                ("cause", fault.kind.cause().map_or(Value::Null, Value::from)),
                (
                    "route",
                    answered
                        .response
                        .route
                        .as_deref()
                        .map_or(Value::Null, Value::from),
                ),
                (
                    "request_id",
                    answered
                        .response
                        .header("x-request-id")
                        .map_or(Value::Null, Value::from),
                ),
                ("path", path(answered)),
                ("path_key", path_key(answered)),
                // A defect is a bug in Jadpo, not in the app: the line says
                // so and where to report it, with the build stamp's
                // `compiler` as the version. Never a request value.
                ("bug_in_jadpo", fault.kind.is_jadpo_bug().into()),
                (
                    "report",
                    if fault.kind.is_jadpo_bug() {
                        crate::fault::BUG_REPORT_URL.into()
                    } else {
                        Value::Null
                    },
                ),
                (
                    "stack",
                    Value::Array(
                        request_stack(answered, fault)
                            .into_iter()
                            .map(Value::from)
                            .collect(),
                    ),
                ),
            ],
        );
    }

    fn ticked(&self, program: &dyn Executor, ticked: &Ticked, _now: i64, ms: u64) {
        self.log.event(
            "runtime.ticked",
            ticked_fields(program.plan().schedules(), ticked, ms, self.unbuilt.clone()),
        );
    }
}

/// What `runtime.ticked` says of a tick that took `ms`: each schedule it
/// ran or skipped by name, how many deliveries it ran, what it received
/// and polled, how many rows it deleted, the alerts it raised as their
/// own events say them, each store it couldn't work in, and each
/// connection whose driver wasn't built (`unbuilt`, as [`unbuilt`] lists
/// them). Never a value from the app's data.
pub fn ticked_fields(
    plan: Option<&SchedulesPlan>,
    ticked: &Ticked,
    ms: u64,
    unbuilt: Value,
) -> [(&'static str, Value); 9] {
    let name = |key: &str| {
        plan.and_then(|plan| plan.schedule(key))
            .map_or_else(|| key.to_string(), |schedule| schedule.name.clone())
    };
    let ran = ticked
        .due
        .iter()
        .map(|due| {
            let mut run = Map::new();
            run.insert("schedule".into(), name(&due.schedule).into());
            run.insert("by_hand".into(), due.by_hand.into());
            run.insert("ms".into(), due.duration_ms().into());
            match &due.ran {
                Ran::Succeeded { events } => {
                    run.insert("outcome".into(), "succeeded".into());
                    run.insert("events".into(), (*events).into());
                }
                Ran::Failed { code, kind } => {
                    run.insert("outcome".into(), "failed".into());
                    run.insert("code".into(), code.as_str().into());
                    run.insert(
                        "kind".into(),
                        kind.as_deref().map_or(Value::Null, Value::from),
                    );
                }
                Ran::Skipped(why) => {
                    run.insert("outcome".into(), "skipped".into());
                    run.insert("reason".into(), why.word().into());
                }
            }
            if let Some(items) = due.items {
                run.insert("items".into(), items.into());
            }
            Value::Object(run)
        })
        .collect();
    let deleted = ticked.deleted;
    let rows = [
        deleted.keys,
        deleted.events,
        deleted.runs,
        deleted.handled,
        deleted.sessions,
        deleted.service_keys,
        deleted.deliveries,
        deleted.actions,
        deleted.received,
        deleted.answers,
        deleted.step_records,
        deleted.parked,
        deleted.ai_usage,
        deleted.ai_content,
        deleted.page_answers,
        deleted.analytics,
    ]
    .iter()
    .fold(0u64, |sum, rows| sum.saturating_add(*rows));
    let problems = ticked
        .problems
        .iter()
        .map(|(store, error)| {
            json!({
                "problem": "store_failed",
                "store": store,
                "message": format!(
                    "`{store}` couldn't be ticked: {}. The next tick tries again.",
                    store_error(error)
                ),
            })
        })
        .collect();
    [
        ("ms", ms.into()),
        ("ran", Value::Array(ran)),
        ("deliveries", ticked.deliveries.len().into()),
        (
            "received",
            ticked.received.map_or(Value::Null, |tally| {
                json!({
                    "kept": tally.kept,
                    "repeats": tally.repeats,
                    "parked": tally.parked,
                    "left": tally.left,
                })
            }),
        ),
        (
            "polled",
            ticked.polled.map_or(
                Value::Null,
                |(called, changed)| json!({ "called": called, "changed": changed }),
            ),
        ),
        ("deleted", rows.into()),
        (
            "alerts",
            Value::Array(ticked.raised.iter().map(|alert| alert.event()).collect()),
        ),
        ("problems", Value::Array(problems)),
        ("unbuilt", unbuilt),
    ]
}

/// The program `deployable` holds, started as both hosts start it (chunk
/// 8.4c): its plan read, its settings read from `variables` (the
/// environment natively, the bindings on Workers) and checked (area 10),
/// and its `client_address:` source one `target` accepts; with the values
/// read, which a native server's workers each start their program with.
/// `Err` with every problem that stops the start.
pub fn start(
    deployable: &Deployable,
    variables: &dyn Variables,
    target: Target,
) -> Result<(Program, ConfigValues), Vec<Value>> {
    let program = (deployable.program)().map_err(|error| {
        vec![problem(
            "plan_unreadable",
            format!("The program's plan can't be read: {error}."),
        )]
    })?;
    // A Worker is built without the parts its plan has no use for, so one
    // missing a part it names was built wrongly.
    let missing = jadpo_std::parts::Part::missing(program.runtime());
    if !missing.is_empty() {
        return Err(missing
            .iter()
            .map(|part| {
                problem(
                    "part_missing",
                    format!(
                        "The program was built `{}`, which it uses: this is Jadpo's own mistake.",
                        part.without()
                    ),
                )
            })
            .collect());
    }
    let values = config::load(
        &program.runtime().config,
        program.validators(),
        variables,
        Mode::Environment,
        &|_: &mut [u8]| false,
    )
    .map_err(|problems| problems.iter().map(setting_problem).collect::<Vec<_>>())?;
    let refused = ClientAddress::read(
        program
            .plan()
            .routes
            .and_then(|routes| routes.client_address.as_ref()),
        &values,
        target,
    )
    .err();
    if let Some(refused) = refused {
        return Err(vec![client_address_refused(&refused)]);
    }
    // A `telemetry:` with nowhere to send stops the start, naming the
    // variable that would say where (chunk O1).
    if let Some(plan) = program.plan().telemetry {
        let variable = |name: &str| variables.variable(name);
        if let Err(unsendable) = crate::telemetry::destination(
            plan,
            Some(&program.runtime().config),
            Some(&values),
            &variable,
        ) {
            return Err(vec![problem(unsendable.code(), unsendable.message())]);
        }
    }
    let program = program.with_config_on(&values, target);
    Ok((program, values))
}

/// Where a deployable's telemetry goes, the endpoint and the headers it
/// sends, read as [`telemetry`] reads them: `None` when it sends none.
pub fn telemetry_destination(
    program: &dyn Executor,
    values: &ConfigValues,
    variable: &dyn Fn(&str) -> Option<String>,
) -> Option<(String, Vec<(String, String)>)> {
    let plan = program.plan();
    crate::telemetry::destination(plan.telemetry?, plan.config, Some(values), variable).ok()
}

/// The telemetry a deployable stamped `stamp` sends for `program`, its
/// settings given `values` and the standard variables read through
/// `variable`, through `transport`, keeping what the collector can't be
/// sent in `unsent`, or in memory when that is `None` (chunk O6): `None`
/// when the program has no `telemetry:` section, or nowhere to send,
/// which its start has already reported (chunk O1).
pub fn telemetry(
    program: &dyn Executor,
    values: &ConfigValues,
    variable: &dyn Fn(&str) -> Option<String>,
    stamp: &Stamp,
    transport: std::rc::Rc<dyn crate::telemetry::Transport>,
    unsent: Option<std::rc::Rc<dyn crate::telemetry::unsent::Unsent>>,
) -> Option<crate::telemetry::Telemetry> {
    if !crate::parts::TELEMETRY {
        return None;
    }
    let plan = program.plan();
    let section = plan.telemetry?;
    let (endpoint, headers) =
        crate::telemetry::destination(section, plan.config, Some(values), variable).ok()?;
    let resource = crate::telemetry::Resource {
        service: stamp.deployable.to_string(),
        build: stamp.build.to_string(),
        compiler: stamp.compiler.to_string(),
        target: stamp.target.to_string(),
        instance: crate::instance::named().unwrap_or("jadpo").to_string(),
    };
    let telemetry = crate::telemetry::Telemetry::new(resource).sending(crate::telemetry::Sending {
        endpoint,
        headers,
        plan: section.clone(),
        transport,
    });
    Some(match unsent {
        Some(unsent) => telemetry.keeping_unsent(unsent),
        None => telemetry,
    })
}

/// A connection whose driver a host's factory didn't build
/// (`jadpo_drivers::factory::Unbuilt`), as a deployable reports it: the
/// runtime answers it `misconfigured` when it is used.
pub trait NotBuilt: fmt::Display {
    /// The connection's name.
    fn connection(&self) -> &str;

    /// Its driver's name.
    fn driver(&self) -> &str;

    /// Whether its connection names no address at all, rather than one
    /// the factory couldn't build a driver from.
    fn unaddressed(&self) -> bool;
}

/// Each connection whose driver wasn't built, as `runtime.started` and
/// `runtime.ticked` list them: its name, its driver and why, in words.
pub fn unbuilt<U: NotBuilt>(unbuilt: &[U]) -> Value {
    Value::Array(
        unbuilt
            .iter()
            .map(|unbuilt| {
                json!({
                    "connection": unbuilt.connection(),
                    "driver": unbuilt.driver(),
                    "message": unbuilt.to_string(),
                })
            })
            .collect(),
    )
}

/// A problem with its code and what to say about it.
pub fn problem(code: &str, message: impl Into<String>) -> Value {
    json!({ "problem": code, "message": message.into() })
}

/// A setting that stops the start, named with its variable, never its
/// value (area 10).
pub fn setting_problem(found: &StartProblem) -> Value {
    let (code, message) = match &found.kind {
        ProblemKind::Missing => (
            "setting_missing",
            format!(
                "`{}` isn't set: `{}` is required, so the app can't start without it.",
                found.variable, found.field
            ),
        ),
        ProblemKind::Invalid { rule } => (
            "setting_invalid",
            format!(
                "`{}` isn't a valid `{}`: it breaks `{rule}`.",
                found.variable, found.field
            ),
        ),
    };
    let mut out = Map::new();
    out.insert("problem".into(), code.into());
    out.insert("setting".into(), found.field.as_str().into());
    out.insert("variable".into(), found.variable.as_str().into());
    if let ProblemKind::Invalid { rule } = &found.kind {
        out.insert("rule".into(), rule.as_str().into());
    }
    out.insert("message".into(), message.into());
    Value::Object(out)
}

/// A `client_address:` source the deployable's target doesn't accept
/// (area 10, "Client addresses"): on Workers, anything but `cloudflare`.
pub fn client_address_refused(refused: &NotAccepted) -> Value {
    json!({
        "problem": "client_address_refused",
        "source": refused.source.name(),
        "message": format!(
            "`client_address:` reads `{}`, but {refused}: use `ClientAddressSource.cloudflare`, or leave `client_address:` out.",
            refused.source.name()
        ),
    })
}

/// A store whose database has no driver: its connection names no address
/// (`why` is `None`), or the factory couldn't build it, for `why`.
pub fn unaddressed(store: &str, why: Option<&dyn fmt::Display>) -> Value {
    let message = match why {
        None => format!(
            "`{store}` names no address: give its connection in `app.jadpo` a `url:` read from a setting."
        ),
        Some(why) => format!("{why}."),
    };
    json!({ "problem": "store_unbuilt", "store": store, "message": message })
}

/// What follows `jadpo migrate apply` before a deployable serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// A process that refused to start is started again.
    Restart,
    /// A Worker checks again at its next request.
    NextRequest,
    /// A native deployable's `tick` command runs again at the scheduler's
    /// next run (chunk 8.2g).
    NextTick,
}

impl Then {
    fn words(self) -> &'static str {
        match self {
            Then::Restart => "then start the app again",
            Then::NextRequest => "and the Worker serves from its next request",
            Then::NextTick => "and the next tick runs",
        }
    }
}

/// A store whose database hasn't applied every migration the build holds.
pub fn pending(store: &str, names: &[String], then: Then) -> Value {
    let count = names.len();
    json!({
        "problem": "migrations_pending",
        "store": store,
        "pending": names,
        "message": format!(
            "`{store}` hasn't applied {} the app was built with: run `jadpo migrate apply` against it, {}.",
            if count == 1 { "1 migration".to_string() } else { format!("{count} migrations") },
            then.words()
        ),
    })
}

/// A store whose database doesn't match the build's migrations, or
/// couldn't be read.
pub fn diverged(store: &str, error: &MigrateError) -> Value {
    let (code, message) = match error {
        MigrateError::Unknown { name } => (
            "migrations_diverged",
            format!(
                "`{store}` applied `{name}`, which this build doesn't have, and an older build can't be sure of working after it: start a build that has it."
            ),
        ),
        MigrateError::Changed { name } => (
            "migrations_diverged",
            format!(
                "`{store}` applied `{name}` as it was before it changed: the migration was edited after it ran."
            ),
        ),
        MigrateError::OutOfOrder { name, missing } => (
            "migrations_diverged",
            format!("`{store}` applied `{name}` but not `{missing}`, which comes before it."),
        ),
        MigrateError::Store(error) => (
            "store_refused",
            format!("`{store}` couldn't be read: {}.", store_error(error)),
        ),
        other => (
            "store_refused",
            format!("`{store}`'s migrations couldn't be checked: {other:?}."),
        ),
    };
    json!({ "problem": code, "store": store, "message": message })
}

/// A store's error in words, never an address.
pub fn store_error(error: &StoreError) -> String {
    match error {
        StoreError::Fault(why) | StoreError::Statement(why) => why.clone(),
        StoreError::Unavailable => "it can't be reached".into(),
        StoreError::ConcurrentChange => "another change got there first".into(),
        StoreError::Conflict { constraint } => format!("`{constraint}` refused it"),
    }
}

/// What comparing a store's database with the build's migrations found.
#[derive(Clone, Debug, PartialEq)]
pub enum Compared {
    /// Every migration the build holds is applied, and nothing else, and
    /// whether the erasure log there was asked about and is empty.
    Current { nobody_erased: bool },
    /// So is each of these later ones, which a build made before them can
    /// start after (area 5, "Going back to the build before").
    Ahead(Vec<String>),
    /// The database is behind, ahead or changed, or refused the check:
    /// the problem, which stops the start.
    Refused(Value),
    /// The database can't be reached yet, which is no configuration error
    /// (area 10): the native host waits for it, a Worker answers 503 and
    /// checks again at its next request.
    Unreachable,
}

/// Compares `database` with `store`'s migrations (area 5, "Migrations"),
/// a deployable that finds it behind serving once it is current, `then`.
/// `erasures` when the erasure log is there and should be asked about too.
pub async fn compare(
    database: &dyn Database,
    store: &Store,
    then: Then,
    erasures: bool,
) -> Compared {
    let migrations: Vec<jadpo_std::Migration> = store
        .migrations
        .iter()
        .map(|migration| jadpo_std::Migration {
            name: migration.name.to_string(),
            digest: migration.digest.to_string(),
            sql: String::new(),
        })
        .collect();
    match crate::starting(database, &migrations, erasures).await {
        Ok(found) if !found.standing.pending.is_empty() => {
            Compared::Refused(pending(store.name, &found.standing.pending, then))
        }
        Ok(found) if found.later.is_empty() => Compared::Current {
            nobody_erased: found.nobody_erased,
        },
        Ok(found) => Compared::Ahead(found.later),
        Err(MigrateError::Store(StoreError::Unavailable)) => Compared::Unreachable,
        Err(error) => Compared::Refused(diverged(store.name, &error)),
    }
}

/// Store `store` compared with the migrations the build holds through
/// `database`, its driver: `None` when the host's factory didn't build it,
/// `unbuilt` saying why, which stops the start as a problem.
pub async fn compare_store<U: NotBuilt>(
    database: Option<&dyn Database>,
    unbuilt: &[U],
    store: &Store,
    then: Then,
    erasures: bool,
) -> Compared {
    let Some(database) = database else {
        let why = unbuilt
            .iter()
            .find(|unbuilt| unbuilt.connection() == store.name)
            .filter(|unbuilt| !unbuilt.unaddressed());
        return Compared::Refused(unaddressed(
            store.name,
            why.map(|why| why as &dyn fmt::Display),
        ));
    };
    compare(database, store, then, erasures).await
}

/// What comparing each of a deployable's stores found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stores {
    /// What stops the start, as `runtime.startup_failed` lists them.
    pub problems: Vec<Value>,
    /// The stores it can't reach yet, which a server waits for and a
    /// Worker checks again at its next request.
    pub unreachable: Vec<&'static str>,
    /// The stores that applied later migrations than the build has, with
    /// their names, for the start to log ([`ahead`]).
    pub ahead: Vec<(&'static str, Vec<String>)>,
    /// Whether the erasure log was asked about and is empty, so that there
    /// is nobody to erase again ([`replay_erasures`]).
    pub nobody_erased: bool,
}

impl Stores {
    /// Whether every store is the build's.
    pub fn current(&self) -> bool {
        self.problems.is_empty() && self.unreachable.is_empty()
    }
}

/// How many stores are compared at once: as many connections as a Workers
/// invocation may be opening (§2.6, "Six connections an invocation"). A
/// connection's own timeout counts from when it is asked for, so one more
/// would spend it waiting behind stores that never answer, and be called
/// unreachable when it isn't.
pub const COMPARED_AT_ONCE: usize = 6;

/// Each of `deployable`'s stores compared ([`compare_store`]), `database`
/// giving each store's driver: [`COMPARED_AT_ONCE`] together, since none
/// needs anything of another, and what was found in the build's order. A
/// tick ([`Then::NextTick`]) waits for no database: one it can't reach is a
/// problem, `store_unreachable`, since the scheduler's next run is the next
/// try. `log` is the store that holds the erasure log ([`erasure_log`]),
/// for a host that would replay it next: it is asked about in the statement
/// that compares that store.
pub async fn compare_stores<'d, U: NotBuilt>(
    deployable: &Deployable,
    database: impl Fn(&str) -> Option<&'d dyn Database>,
    unbuilt: &[U],
    then: Then,
    log: Option<&str>,
) -> Stores {
    let comparing = deployable
        .stores
        .iter()
        .map(|store| {
            let erasures = log == Some(store.name);
            compare_store(database(store.name), unbuilt, store, then, erasures)
        })
        .collect();
    let compared = crate::race::join_at_most(COMPARED_AT_ONCE, comparing).await;
    let mut stores = Stores::default();
    for (store, compared) in deployable.stores.iter().zip(compared) {
        match compared {
            Compared::Current { nobody_erased } => stores.nobody_erased |= nobody_erased,
            Compared::Ahead(later) => stores.ahead.push((store.name, later)),
            Compared::Refused(problem) => stores.problems.push(problem),
            Compared::Unreachable if then == Then::NextTick => {
                stores.problems.push(json!({
                    "problem": "store_unreachable",
                    "store": store.name,
                    "message": format!(
                        "`{}` can't be reached: nothing was ticked, and the next tick tries again.",
                        store.name
                    ),
                }));
            }
            Compared::Unreachable => stores.unreachable.push(store.name),
        }
    }
    stores
}

/// The PostgreSQL store that keeps `plan`'s erasure log: `None` when it has
/// none, or keeps it in files.
pub fn erasure_log(plan: crate::Plan<'_>) -> Option<&str> {
    match plan.events()?.plan.erasure.log.as_ref()? {
        jadpo_std::erasure::ErasureLog::Database { store } => Some(store),
        jadpo_std::erasure::ErasureLog::Files { .. } => None,
    }
}

/// Replays the erasure log before a deployable serves anything (area 15,
/// "What erasure doesn't rewrite"; chunk P4c): `runtime.erasures_replayed`
/// when it found anyone logged still there, since a restored backup is
/// worth saying so. Why it couldn't finish.
pub async fn replay_erasures(
    host: &dyn crate::Host,
    plan: crate::Plan<'_>,
    log: &Log,
) -> Result<(), crate::erasure::ReplayStopped> {
    let Some(events) = plan.events() else {
        return Ok(());
    };
    if !crate::parts::ERASURE {
        return Ok(());
    }
    let replayed =
        crate::boxed(|| crate::erasure::replay(host, &events.plan.erasure, &events.plan.files))
            .await?;
    if replayed.erased > 0 {
        log.event(
            "runtime.erasures_replayed",
            [
                ("logged", Value::from(replayed.logged)),
                ("erased", Value::from(replayed.erased)),
            ],
        );
    }
    Ok(())
}

/// Whether the field key a deployable was given opens what each sealed
/// field holds (area 15, "What a restore needs"; chunk O5): the problem
/// that stops the start when one of the first or last thousand values of a
/// sealed field by `id` was sealed with a key it wasn't given, as a restored
/// backup's are when its key wasn't given back, naming the field and the
/// variable, never a key. Nothing sealed, or no key, has nothing to check.
pub async fn check_field_keys(
    host: &dyn crate::Host,
    plan: crate::Plan<'_>,
    started: &crate::Started,
) -> Result<(), Value> {
    let Some(ring) = started.field_ring() else {
        return Ok(());
    };
    if plan.reseals.is_empty() {
        return Ok(());
    }
    let variable = plan
        .field_key
        .zip(plan.config)
        .and_then(|(at, config)| config.fields.get(at as usize))
        .map_or_else(
            || "FIELD_ENCRYPTION_KEY".to_string(),
            |field| field.variable.clone(),
        );
    match crate::sealed::missing_key(host, plan.reseals, ring).await {
        Ok(None) => Ok(()),
        Ok(Some(found)) => Err(field_key_missing(&found.field, &variable)),
        Err((store, error)) => Err(problem(
            "field_key_unchecked",
            format!(
                "The sealed fields in `{store}` couldn't be checked against the field key: {}. The app doesn't serve until they have been.",
                store_error(&error)
            ),
        )),
    }
}

/// `field_key_missing`: what a start that wasn't given the key a sealed
/// value was sealed with says.
pub fn field_key_missing(field: &str, variable: &str) -> Value {
    json!({
        "problem": "field_key_missing",
        "field": field,
        "message": format!(
            "`{field}` holds a value sealed with a key this app wasn't given, as a restored backup's are. Give the key it was sealed with as `{variable}_PREVIOUS` beside `{variable}`, or as `{variable}` if it is still the key; the app doesn't serve until it has it."
        ),
    })
}

/// The problem a replay that can't finish is, once trying again won't help.
pub fn replay_problem(stopped: &crate::erasure::ReplayStopped) -> Value {
    problem(
        "erasure_replay_failed",
        format!(
            "The erasure log couldn't be replayed in `{}`: {}. The app doesn't serve until it has been, or a restored backup could bring someone back.",
            stopped.store, stopped.why
        ),
    )
}

/// Logs `runtime.store_ahead` for store `store`, which applied `later`, so
/// whoever went back a version sees which migrations the build runs beside.
pub fn ahead(log: &Log, store: &str, later: &[String]) {
    log.event(
        "runtime.store_ahead",
        [
            ("store", Value::from(store)),
            ("migrations", json!(later)),
            (
                "message",
                Value::from(format!(
                    "`{store}` applied migrations this build doesn't have, which only add to it: this is an older build than the last one, and it can serve."
                )),
            ),
        ],
    );
}

/// Logs `runtime.waiting` for store `store`, which can't be reached yet:
/// the deployable serves once it can check the database's migrations,
/// `then` saying when it tries again.
pub fn waiting(log: &Log, store: &str, then: Then) {
    let message = match then {
        Then::NextRequest => format!(
            "`{store}` can't be reached yet: the Worker serves once it can check the database's migrations, trying again at each request."
        ),
        Then::Restart | Then::NextTick => format!(
            "`{store}` can't be reached yet: the app starts once it can check the database's migrations."
        ),
    };
    log.event(
        "runtime.waiting",
        [
            ("store", Value::from(store)),
            ("message", Value::from(message)),
        ],
    );
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use jadpo_std::ClientAddressSource;
    use jadpo_std::schedule::{SchedulePlan, ScheduleRun};
    use jadpo_value::Value as Held;

    use super::*;
    use crate::serve::Serving;
    use crate::{Ctx, Host, Isolation, LocalFuture, Outcome, Places, Plan, Transaction, block_on};

    const STAMP: Stamp = Stamp {
        build: "b_3c41d07a9e12",
        commit: Some("8d113e6"),
        modified: false,
        compiler: "0.1.0",
        deployable: "app",
        target: "native",
    };

    thread_local! {
        static LINES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn kept(line: &str) {
        LINES.with(|lines| lines.borrow_mut().push(line.to_string()));
    }

    #[test]
    fn every_event_carries_the_stamp() {
        let line = Log::new(STAMP, kept).line("runtime.stopped", []);
        let read: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(
            read,
            json!({
                "event": "runtime.stopped",
                "build": "b_3c41d07a9e12",
                "commit": "8d113e6",
                "modified": false,
                "compiler": "0.1.0",
                "deployable": "app",
                "target": "native",
            })
        );
        let unstamped = Log::new(
            Stamp {
                commit: None,
                modified: true,
                ..STAMP
            },
            kept,
        )
        .line("runtime.waiting", [("store", Value::from("main"))]);
        let read: Value = serde_json::from_str(&unstamped).unwrap();
        assert_eq!(read["commit"], Value::Null);
        assert_eq!(read["modified"], Value::Bool(true));
        assert_eq!(read["store"], "main");
    }

    #[test]
    fn an_event_goes_to_the_sink_as_one_line_its_keys_sorted() {
        Log::new(STAMP, kept).event("runtime.started", [("unbuilt", json!([]))]);
        let lines = LINES.with(|lines| lines.borrow().clone());
        assert_eq!(
            lines,
            vec![
                "{\"build\":\"b_3c41d07a9e12\",\"commit\":\"8d113e6\",\"compiler\":\"0.1.0\",\"deployable\":\"app\",\"event\":\"runtime.started\",\"modified\":false,\"target\":\"native\",\"unbuilt\":[]}"
                    .to_string()
            ]
        );
    }

    #[test]
    fn a_setting_is_named_by_its_variable_never_its_value() {
        let missing = setting_problem(&StartProblem {
            field: "database_url".into(),
            variable: "DATABASE_URL".into(),
            secret: true,
            kind: ProblemKind::Missing,
        });
        assert_eq!(missing["problem"], "setting_missing");
        assert_eq!(missing["variable"], "DATABASE_URL");
        let invalid = setting_problem(&StartProblem {
            field: "database_url".into(),
            variable: "DATABASE_URL".into(),
            secret: true,
            kind: ProblemKind::Invalid {
                rule: "format".into(),
            },
        });
        assert_eq!(invalid["rule"], "format");
        assert_eq!(
            invalid["message"],
            "`DATABASE_URL` isn't a valid `database_url`: it breaks `format`."
        );
    }

    #[test]
    fn a_store_behind_names_its_pending_migrations() {
        let one = pending(
            "main",
            &["20261020T0626_hold_deliveries".to_string()],
            Then::Restart,
        );
        assert_eq!(one["pending"], json!(["20261020T0626_hold_deliveries"]));
        assert_eq!(
            one["message"],
            "`main` hasn't applied 1 migration the app was built with: run `jadpo migrate apply` against it, then start the app again."
        );
        let two = pending(
            "main",
            &["one".to_string(), "two".to_string()],
            Then::NextRequest,
        );
        assert_eq!(
            two["message"],
            "`main` hasn't applied 2 migrations the app was built with: run `jadpo migrate apply` against it, and the Worker serves from its next request."
        );
        let unnamed = unaddressed("main", None);
        assert!(
            unnamed["message"]
                .as_str()
                .unwrap()
                .contains("give its connection in `app.jadpo` a `url:`")
        );
        let unbuilt = unaddressed("main", Some(&"`main`'s address isn't one PostgreSQL reads"));
        assert_eq!(
            unbuilt["message"],
            "`main`'s address isn't one PostgreSQL reads."
        );
    }

    #[test]
    fn a_source_workers_refuses_names_the_one_it_takes() {
        let refused = client_address_refused(&NotAccepted {
            source: ClientAddressSource::ForwardedFor,
            target: jadpo_std::connections::Target::Workers,
        });
        assert_eq!(refused["problem"], "client_address_refused");
        assert_eq!(refused["source"], "forwarded_for");
        let message = refused["message"].as_str().unwrap();
        assert!(
            message.contains("`CF-Connecting-IP`")
                && message.contains("ClientAddressSource.cloudflare"),
            "{message}"
        );
    }

    /// A connection a host's factory didn't build.
    struct Unbuilt {
        connection: &'static str,
        unaddressed: bool,
    }

    impl fmt::Display for Unbuilt {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(
                f,
                "`{}`'s postgres reads a setting that has no value",
                self.connection
            )
        }
    }

    impl NotBuilt for Unbuilt {
        fn connection(&self) -> &str {
            self.connection
        }

        fn driver(&self) -> &str {
            "postgres"
        }

        fn unaddressed(&self) -> bool {
            self.unaddressed
        }
    }

    /// A database that can't be reached.
    struct Down;

    impl Database for Down {
        fn begin_at(
            &self,
            _isolation: Isolation,
        ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
            Box::pin(async { Err(StoreError::Unavailable) })
        }
    }

    /// A host with a clock whose one database, `main`, can't be reached.
    struct Unreachable;

    impl Host for Unreachable {
        fn database(&self, _store: &str) -> Option<&dyn Database> {
            Some(&Down)
        }

        fn random(&self, bytes: &mut [u8]) -> bool {
            bytes.fill(1);
            true
        }

        fn now_ms(&self) -> Option<i64> {
            Some(1_792_486_800_000)
        }
    }

    /// A program whose tick sweeps `main` and runs no schedule.
    struct Sweeping {
        places: Places,
        schedules: SchedulesPlan,
    }

    impl Executor for Sweeping {
        fn places(&self) -> &Places {
            &self.places
        }

        fn plan(&self) -> Plan<'_> {
            Plan {
                schedules: Some(&self.schedules),
                runs: jadpo_std::Runs {
                    schedules: false,
                    subscribers: false,
                },
                ..Plan::NONE
            }
        }

        fn run<'a, 'p: 'a>(
            &'a self,
            _ctx: &'a mut Ctx<'p>,
            _callable: u32,
            _args: Vec<Held>,
        ) -> LocalFuture<'a, Outcome> {
            Box::pin(async { Outcome::Value(Held::Unit) })
        }
    }

    /// What `sink` has been given, read as JSON, and cleared.
    fn logged() -> Vec<Value> {
        LINES.with(|lines| {
            lines
                .borrow_mut()
                .drain(..)
                .map(|line| serde_json::from_str(&line).expect("JSON"))
                .collect()
        })
    }

    /// A defect is a bug in Jadpo: the operator's line says so, with the
    /// version, the request's id and the issue form, while the client's
    /// answer is the same `500 internal_fault` and holds none of it.
    #[test]
    fn a_defect_is_logged_as_a_bug_in_jadpo_and_never_sent() {
        logged();
        let mut response =
            crate::http::runtime_failure(crate::http::INTERNAL_FAULT, "req_0b1e", None);
        response
            .headers
            .push(("x-request-id".into(), "req_0b1e".into()));
        response.fault = Some(Box::new(crate::Fault {
            kind: crate::FaultKind::Defect(
                "a value of a kind the checker would have refused".into(),
            ),
            frames: Vec::new(),
        }));
        let request = crate::http::Request {
            method: "POST".into(),
            path: "/todos".into(),
            headers: vec![("authorization".into(), "Bearer sk_live_secret".into())],
            body: b"{\"title\":\"secret body\"}".to_vec(),
            ..crate::http::Request::default()
        };
        let program = Sweeping {
            places: Places::new(),
            schedules: SchedulesPlan::default(),
        };
        let spans = crate::spans::Spans::default();
        Logged::new(Log::new(STAMP, kept), &[] as &[Unbuilt]).answered(&crate::serve::Answered {
            request: &request,
            response: &response,
            program: &program,
            ms: 3,
            spans: &spans,
        });
        let lines = logged();
        let [line] = lines.as_slice() else {
            panic!("{lines:?}")
        };
        assert_eq!(line["event"], "operation.failed", "{line}");
        assert_eq!(line["compiler"], "0.1.0", "{line}");
        assert_eq!(line["request_id"], "req_0b1e", "{line}");
        assert_eq!(line["bug_in_jadpo"], true, "{line}");
        assert_eq!(line["report"], crate::BUG_REPORT_URL, "{line}");
        let text = line.to_string();
        for leaked in ["secret", "Bearer", "authorization", "/todos"] {
            assert!(!text.contains(leaked), "{leaked} in {text}");
        }
        let body = String::from_utf8(response.body.clone()).unwrap();
        assert_eq!(response.status, 500);
        assert!(body.contains("internal_fault"), "{body}");
        for hidden in ["bug", "Jadpo", "github", "checker", "Defect"] {
            assert!(!body.contains(hidden), "{hidden} in {body}");
        }
    }

    /// What a store said reaches the operator's line, since the client's
    /// answer says nothing and a fault with no reason can't be diagnosed: the
    /// real deploy's `vector` reads failed 8 times in 12 with only
    /// `internal_fault` to go on (chunk 8.2n).
    #[test]
    fn a_stores_reason_reaches_the_log() {
        logged();
        let mut response =
            crate::http::runtime_failure(crate::http::INTERNAL_FAULT, "req_0b1e", None);
        response.fault = Some(Box::new(crate::Fault {
            kind: crate::FaultKind::Store(
                "PostgreSQL refused (26000): prepared statement \"s0\" does not exist".into(),
            ),
            frames: Vec::new(),
        }));
        let request = crate::http::Request::default();
        let program = Sweeping {
            places: Places::new(),
            schedules: SchedulesPlan::default(),
        };
        let spans = crate::spans::Spans::default();
        Logged::new(Log::new(STAMP, kept), &[] as &[Unbuilt]).answered(&crate::serve::Answered {
            request: &request,
            response: &response,
            program: &program,
            ms: 3,
            spans: &spans,
        });
        let lines = logged();
        let [line] = lines.as_slice() else {
            panic!("{lines:?}")
        };
        assert_eq!(line["classification"], "internal_fault", "{line}");
        assert_eq!(
            line["cause"], "PostgreSQL refused (26000): prepared statement \"s0\" does not exist",
            "{line}"
        );
        // The store is the runtime's own code (area 17): its frame says so.
        assert_eq!(line["stack"], json!(["runtime: store"]), "{line}");
        let body = String::from_utf8(response.body.clone()).unwrap();
        assert!(!body.contains("26000"), "{body}");
    }

    /// A 500 with no fault behind it is logged too: on the real deploy a
    /// model the Worker couldn't reach answered `misconfigured`, and nothing
    /// reached the log (chunk 8.2n).
    #[test]
    fn a_misconfigured_answer_is_logged_though_no_fault_is_behind_it() {
        logged();
        let mut response = crate::http::runtime_failure(
            (
                500,
                "misconfigured",
                "The server isn't set up to answer that.",
            ),
            "req_0b1e",
            None,
        );
        response
            .headers
            .push(("x-request-id".into(), "req_0b1e".into()));
        let request = crate::http::Request::default();
        let program = Sweeping {
            places: Places::new(),
            schedules: SchedulesPlan::default(),
        };
        let spans = crate::spans::Spans::default();
        Logged::new(Log::new(STAMP, kept), &[] as &[Unbuilt]).answered(&crate::serve::Answered {
            request: &request,
            response: &response,
            program: &program,
            ms: 3,
            spans: &spans,
        });
        let lines = logged();
        let [line] = lines.as_slice() else {
            panic!("{lines:?}")
        };
        assert_eq!(line["event"], "operation.failed", "{line}");
        assert_eq!(line["classification"], "misconfigured", "{line}");
        assert_eq!(line["request_id"], "req_0b1e", "{line}");
    }

    /// A panic's frame names the part of Jadpo it happened in, never the
    /// Rust file, and nothing of its message is logged (area 17).
    #[test]
    fn a_panic_names_the_part_of_jadpo_it_happened_in() {
        let named = |file: &str| panicked_component(Some(file));
        assert_eq!(
            named("/jadpo/runtime/jadpo-runtime/src/http/mod.rs"),
            "http"
        );
        assert_eq!(
            named("/jadpo/runtime/jadpo-runtime/src/outbox.rs"),
            "outbox"
        );
        assert_eq!(named("/jadpo/runtime/jadpo-runtime/src/lib.rs"), "runtime");
        assert_eq!(
            named("/jadpo/runtime/jadpo-drivers/src/postgres/wire.rs"),
            "drivers/postgres/wire"
        );
        assert_eq!(
            named("/jadpo/runtime/jadpo-host-workers/src/fetch.rs"),
            "host-workers/fetch"
        );
        assert_eq!(named("program/src/lib.rs"), "compiled program");
        assert_eq!(named("deployable/src/main.rs"), "compiled program");
        assert_eq!(
            named(
                "/cargo/registry/src/index.crates.io-6f17d22bba15001f/tokio-1.40.0/src/runtime/task.rs"
            ),
            "tokio"
        );
        assert_eq!(
            named("/rustc/90b35a6239c3d8bdabc530a6a0816f7ff89a0aaf/library/core/src/option.rs"),
            "rust std"
        );
        assert_eq!(named("C:\\jadpo\\jadpo-runtime\\src\\read.rs"), "read");
        assert_eq!(panicked_component(None), "unknown");
        assert_eq!(named("/home/someone/\u{1b}[31m/x"), "unknown");
        let line = Log::new(STAMP, kept).line(
            "runtime.panicked",
            panicked_fields(Some("/Users/someone/secret/jadpo-runtime/src/read.rs")),
        );
        let read: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(read["stack"], json!(["runtime: read"]));
        assert_eq!(read["bug_in_jadpo"], true);
        assert!(
            !line.contains("someone") && !line.contains("secret"),
            "{line}"
        );
    }

    /// A request's fault ends with its route's frame, where every request
    /// starts, as area 17's event shows it; a fault with no frame of the
    /// app's is in the runtime's own handling of the request.
    #[test]
    fn a_requests_fault_ends_with_its_routes_frame() {
        let mut places = Places::new();
        places.push(crate::CallablePlace {
            label: "action price_line".into(),
            file: "domains/ordering/actions/price_line.jadpo".into(),
            line: 3,
            sites: vec![crate::SitePlace::line(4)],
        });
        let program = Sweeping {
            places,
            schedules: SchedulesPlan::default(),
        };
        let mut response =
            crate::http::runtime_failure(crate::http::INTERNAL_FAULT, "req_0b1e", None);
        response.route = Some("POST /orders".into());
        let request = crate::http::Request::default();
        let spans = crate::spans::Spans::default();
        let answered = crate::serve::Answered {
            request: &request,
            response: &response,
            program: &program,
            ms: 3,
            spans: &spans,
        };
        let overflow = crate::Fault {
            kind: crate::FaultKind::IntOverflow,
            frames: vec![crate::Frame {
                callable: 0,
                site: 0,
            }],
        };
        // The test's program has no route table, so the route isn't found.
        assert_eq!(
            request_stack(&answered, &overflow),
            ["domains/ordering/actions/price_line.jadpo:4  action price_line"]
        );
        let bare = crate::Fault {
            kind: crate::FaultKind::Defect(
                "a value of a kind the checker would have refused".into(),
            ),
            frames: Vec::new(),
        };
        assert_eq!(request_stack(&answered, &bare), ["runtime: requests"]);
    }

    /// A fault that is the app's own, an overflow, is not called a bug.
    #[test]
    fn an_app_fault_is_not_called_a_bug_in_jadpo() {
        assert!(!crate::FaultKind::IntOverflow.is_jadpo_bug());
        assert!(!crate::FaultKind::RecursionLimit.is_jadpo_bug());
        assert!(crate::FaultKind::Defect(String::new()).is_jadpo_bug());
    }

    /// Each tick is logged as `runtime.ticked` by what serves on either
    /// host (chunk 8.4c), so a store a tick can't work in is logged
    /// wherever it ticks, with the connections that host didn't build.
    #[test]
    fn a_tick_that_cant_work_in_a_store_is_logged_where_it_ticks() {
        logged();
        let program: Rc<dyn Executor> = Rc::new(Sweeping {
            places: Places::new(),
            schedules: SchedulesPlan {
                stores: vec!["main".into()],
                ..SchedulesPlan::default()
            },
        });
        let unbuilt = [Unbuilt {
            connection: "archive",
            unaddressed: false,
        }];
        let serving = Serving::new(Rc::new(Unreachable), move || Rc::clone(&program))
            .observed_by(Rc::new(Logged::new(Log::new(STAMP, kept), &unbuilt)));
        let ticked = block_on(serving.tick())
            .expect("nothing waits")
            .expect("a clock");
        assert!(!ticked.problems.is_empty(), "{ticked:?}");
        let lines = logged();
        let [line] = lines.as_slice() else {
            panic!("{lines:?}")
        };
        assert_eq!(line["event"], "runtime.ticked", "{line}");
        assert_eq!(line["build"], STAMP.build, "{line}");
        let problems = line["problems"].as_array().expect("its problems");
        assert_eq!(problems.len(), ticked.problems.len(), "{line}");
        assert_eq!(
            problems[0],
            json!({
                "problem": "store_failed",
                "store": "main",
                "message": "`main` couldn't be ticked: it can't be reached. The next tick tries again.",
            })
        );
        assert_eq!(
            line["unbuilt"],
            json!([{
                "connection": "archive",
                "driver": "postgres",
                "message": "`archive`'s postgres reads a setting that has no value",
            }])
        );
        assert_eq!(line["ran"], json!([]), "{line}");
    }

    #[test]
    fn a_tick_is_logged_by_its_schedules_names_never_a_value() {
        use crate::schedules::watch::{Alert, AlertKind};
        use crate::schedules::{Deleted, Due, Skipped, Tally};
        let plan = SchedulesPlan {
            schedules: vec![SchedulePlan {
                key: "schedule cafe.sweep".into(),
                name: "sweep".into(),
                every_ms: 60_000,
                run: ScheduleRun::Action(0),
                file: "domains/cafe/schedules/sweep.jadpo".into(),
                line: 4,
                calendar: None,
                each: None,
                tick_ms: None,
            }],
            store: Some("main".into()),
            ..SchedulesPlan::default()
        };
        let due = |ran: Ran| Due {
            schedule: "schedule cafe.sweep".into(),
            due_slot: 60_000,
            ran,
            started: 61_000,
            ended: 61_250,
            trace: None,
            items: None,
            batches: Vec::new(),
            partitions: None,
            by_hand: false,
        };
        let ticked = Ticked {
            due: vec![
                due(Ran::Succeeded { events: 2 }),
                due(Ran::Failed {
                    code: "out_of_brooms".into(),
                    kind: Some("unavailable".into()),
                }),
                due(Ran::Skipped(Skipped::Paused)),
            ],
            deleted: Deleted {
                keys: 3,
                events: 4,
                ..Deleted::default()
            },
            problems: vec![("archive".into(), StoreError::Unavailable)],
            raised: vec![Alert {
                schedule: Some("sweep".into()),
                kind: AlertKind::FailedInARow { count: 3 },
            }],
            received: Some(Tally {
                kept: 1,
                ..Tally::default()
            }),
            ..Ticked::default()
        };
        let fields: Map<String, Value> =
            ticked_fields(Some(&plan), &ticked, 412, unbuilt::<Unbuilt>(&[]))
                .into_iter()
                .map(|(key, value)| (key.to_string(), value))
                .collect();
        let fields = Value::Object(fields);
        assert_eq!(fields["ms"], 412);
        assert_eq!(
            fields["ran"],
            json!([
                { "schedule": "sweep", "outcome": "succeeded", "events": 2, "by_hand": false, "ms": 250 },
                { "schedule": "sweep", "outcome": "failed", "code": "out_of_brooms", "kind": "unavailable", "by_hand": false, "ms": 250 },
                { "schedule": "sweep", "outcome": "skipped", "reason": "paused", "by_hand": false, "ms": 250 },
            ])
        );
        assert_eq!(fields["deliveries"], 0);
        assert_eq!(fields["deleted"], 7);
        assert_eq!(
            fields["received"],
            json!({ "kept": 1, "repeats": 0, "parked": 0, "left": 0 })
        );
        assert_eq!(fields["polled"], Value::Null);
        assert_eq!(fields["alerts"][0]["alert"], "failed_in_a_row");
        assert_eq!(
            fields["problems"],
            json!([{
                "problem": "store_failed",
                "store": "archive",
                "message": "`archive` couldn't be ticked: it can't be reached. The next tick tries again.",
            }])
        );
        assert_eq!(fields["unbuilt"], json!([]));
    }

    /// Both hosts compare their stores the same way: one with no driver a
    /// problem naming why, one out of reach waited for, except by a tick,
    /// which waits for nothing.
    #[test]
    fn each_store_is_compared_alike_on_either_host() {
        const MAIN: Store = Store {
            name: "main",
            migrations: &[],
        };
        let deployable = Deployable {
            program: || Err(Unreadable::NotThisFormat),
            stamp: STAMP,
            stores: &[MAIN],
            qualified: "kiosk",
        };
        fn none(_: &str) -> Option<&'static dyn Database> {
            None
        }
        fn down(_: &str) -> Option<&'static dyn Database> {
            Some(&Down)
        }
        let unset = [Unbuilt {
            connection: "main",
            unaddressed: true,
        }];
        let unbuildable = [Unbuilt {
            connection: "main",
            unaddressed: false,
        }];
        let stores = block_on(compare_stores(
            &deployable,
            none,
            &unset,
            Then::Restart,
            None,
        ))
        .expect("nothing waits");
        assert!(!stores.current());
        assert_eq!(stores.problems[0]["problem"], "store_unbuilt");
        assert!(
            stores.problems[0]["message"]
                .as_str()
                .unwrap()
                .contains("give its connection in `app.jadpo` a `url:`"),
            "{stores:?}"
        );
        let stores = block_on(compare_stores(
            &deployable,
            none,
            &unbuildable,
            Then::Restart,
            None,
        ))
        .expect("nothing waits");
        assert_eq!(
            stores.problems[0]["message"],
            "`main`'s postgres reads a setting that has no value."
        );
        let stores = block_on(compare_stores(
            &deployable,
            down,
            &[] as &[Unbuilt],
            Then::NextRequest,
            None,
        ))
        .expect("nothing waits");
        assert_eq!(
            stores,
            Stores {
                problems: Vec::new(),
                unreachable: vec!["main"],
                ahead: Vec::new(),
                nobody_erased: false,
            }
        );
        let stores = block_on(compare_stores(
            &deployable,
            down,
            &[] as &[Unbuilt],
            Then::NextTick,
            None,
        ))
        .expect("nothing waits");
        assert!(stores.unreachable.is_empty());
        assert_eq!(
            stores.problems,
            vec![json!({
                "problem": "store_unreachable",
                "store": "main",
                "message": "`main` can't be reached: nothing was ticked, and the next tick tries again.",
            })]
        );
    }

    /// How many stores are being asked at once, the most there have been,
    /// and how many transactions and statements they were asked for in all.
    #[derive(Default)]
    struct Asking {
        now: std::cell::Cell<usize>,
        most: std::cell::Cell<usize>,
        begun: std::cell::Cell<usize>,
        statements: std::cell::Cell<usize>,
    }

    /// Pending `turns` times, waking itself.
    async fn turns(turns: usize) {
        let mut left = turns;
        std::future::poll_fn(|cx| {
            if left == 0 {
                return std::task::Poll::Ready(());
            }
            left -= 1;
            cx.waker().wake_by_ref();
            std::task::Poll::Pending
        })
        .await;
    }

    /// A store that answers after `turns`, recording the migrations it
    /// `applied`, or unreachable with none.
    struct Slow {
        turns: usize,
        applied: Option<Vec<(&'static str, &'static str)>>,
        /// Whether anyone is in its erasure log: `None` when it has none.
        erased: Option<bool>,
        asking: Rc<Asking>,
    }

    /// Its open transaction, which counts among those being asked until it
    /// ends.
    struct Asked {
        turns: usize,
        applied: Vec<(&'static str, &'static str)>,
        erased: Option<bool>,
        asking: Rc<Asking>,
    }

    impl Drop for Asked {
        fn drop(&mut self) {
            self.asking.now.set(self.asking.now.get() - 1);
        }
    }

    impl Database for Slow {
        fn begin_at(
            &self,
            _isolation: Isolation,
        ) -> LocalFuture<'_, Result<Box<dyn Transaction>, StoreError>> {
            Box::pin(async {
                let now = self.asking.now.get() + 1;
                self.asking.now.set(now);
                self.asking.most.set(self.asking.most.get().max(now));
                self.asking.begun.set(self.asking.begun.get() + 1);
                let asked = Asked {
                    turns: self.turns,
                    applied: self.applied.clone().unwrap_or_default(),
                    erased: self.erased,
                    asking: Rc::clone(&self.asking),
                };
                turns(self.turns).await;
                match self.applied {
                    Some(_) => Ok(Box::new(asked) as Box<dyn Transaction>),
                    None => Err(StoreError::Unavailable),
                }
            })
        }
    }

    impl Transaction for Asked {
        fn query<'a>(
            &'a mut self,
            sql: &'a str,
            _params: &'a [crate::SqlValue],
        ) -> LocalFuture<'a, Result<Vec<crate::Row>, StoreError>> {
            Box::pin(async move {
                let statements = &self.asking.statements;
                statements.set(statements.get() + 1);
                turns(self.turns).await;
                if sql.contains("to_regclass") {
                    return Ok(vec![vec![crate::SqlValue::Bool(true)]]);
                }
                if sql.contains("older_builds") {
                    return Ok(vec![vec![crate::SqlValue::Text("later".into())]]);
                }
                let asked = sql.contains("jadpo_erasure_log");
                if asked && self.erased.is_none() {
                    return Err(StoreError::Statement("no such table".into()));
                }
                let empty = self.erased.filter(|_| asked).map(|erased| !erased);
                Ok(self
                    .applied
                    .iter()
                    .map(|(name, digest)| {
                        let text = |text: &str| crate::SqlValue::Text(text.into());
                        [text(name), text(digest)]
                            .into_iter()
                            .chain(empty.map(crate::SqlValue::Bool))
                            .collect()
                    })
                    .collect())
            })
        }

        fn execute<'a>(
            &'a mut self,
            _sql: &'a str,
            _params: &'a [crate::SqlValue],
        ) -> LocalFuture<'a, Result<u64, StoreError>> {
            Box::pin(async { panic!("comparing a store writes nothing") })
        }

        fn batch<'a>(&'a mut self, _sql: &'a str) -> LocalFuture<'a, Result<(), StoreError>> {
            Box::pin(async { panic!("comparing a store writes nothing") })
        }

        fn savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
            Box::pin(async { Ok(()) })
        }

        fn release_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
            Box::pin(async { Ok(()) })
        }

        fn rollback_to_savepoint(&mut self) -> LocalFuture<'_, Result<(), StoreError>> {
            Box::pin(async { Ok(()) })
        }

        fn commit(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
            Box::pin(async { Ok(()) })
        }

        fn rollback(self: Box<Self>) -> LocalFuture<'static, Result<(), StoreError>> {
            Box::pin(async { Ok(()) })
        }
    }

    /// Stores are compared together, at most as many at once as a Worker's
    /// invocation may be opening connections for, and what was found is
    /// listed in the build's order, whichever store answered first.
    #[test]
    fn stores_are_compared_together_and_listed_in_the_builds_order() {
        const FIRST: &[Migration] = &[Migration {
            name: "a_first",
            digest: "1",
        }];
        const fn store(name: &'static str) -> Store {
            Store {
                name,
                migrations: FIRST,
            }
        }
        const STORES: &[Store] = &[
            store("behind"),
            store("gone"),
            store("current"),
            store("ahead"),
            store("unbuilt"),
            store("changed"),
            store("away"),
            store("late"),
            store("last"),
        ];
        let deployable = Deployable {
            program: || Err(Unreadable::NotThisFormat),
            stamp: STAMP,
            stores: STORES,
            qualified: "kiosk",
        };
        let asking = Rc::new(Asking::default());
        // The earlier a store is listed, the later it answers.
        let slow = |turns, applied: Option<&[(&'static str, &'static str)]>| Slow {
            turns,
            applied: applied.map(<[_]>::to_vec),
            erased: None,
            asking: Rc::clone(&asking),
        };
        let first = ("a_first", "1");
        let stores = [
            ("behind", slow(40, Some(&[]))),
            ("gone", slow(35, None)),
            ("current", slow(30, Some(&[first]))),
            ("ahead", slow(25, Some(&[first, ("later", "2")]))),
            ("changed", slow(15, Some(&[("a_first", "9")]))),
            ("away", slow(10, None)),
            ("late", slow(5, Some(&[]))),
            ("last", slow(0, Some(&[first]))),
        ];
        let found = block_on(compare_stores(
            &deployable,
            |name| {
                stores
                    .iter()
                    .find(|(store, _)| *store == name)
                    .map(|(_, store)| store as &dyn Database)
            },
            &[] as &[Unbuilt],
            Then::NextRequest,
            None,
        ))
        .expect("each wakes itself");
        let problems: Vec<_> = found
            .problems
            .iter()
            .map(|problem| {
                (
                    problem["store"].as_str().unwrap(),
                    problem["problem"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            problems,
            [
                ("behind", "migrations_pending"),
                ("unbuilt", "store_unbuilt"),
                ("changed", "migrations_diverged"),
                ("late", "migrations_pending"),
            ]
        );
        assert_eq!(found.unreachable, ["gone", "away"]);
        assert_eq!(found.ahead, [("ahead", vec!["later".to_string()])]);
        assert_eq!(asking.now.get(), 0);
        assert_eq!(asking.most.get(), COMPARED_AT_ONCE);
    }

    /// Asking a store that is the build's takes one statement, and one that
    /// can't be reached is waited for once.
    #[test]
    fn a_current_store_is_asked_once_and_so_is_one_out_of_reach() {
        const STORE: Store = Store {
            name: "main",
            migrations: &[Migration {
                name: "a_first",
                digest: "1",
            }],
        };
        for (applied, statements, expected) in [
            (
                Some(vec![("a_first", "1")]),
                1,
                Compared::Current {
                    nobody_erased: false,
                },
            ),
            (None, 0, Compared::Unreachable),
        ] {
            let asking = Rc::new(Asking::default());
            let store = Slow {
                turns: 1,
                applied,
                erased: None,
                asking: Rc::clone(&asking),
            };
            let found = block_on(compare(&store, &STORE, Then::NextRequest, false)).unwrap();
            assert_eq!(found, expected);
            assert_eq!(asking.begun.get(), 1, "{expected:?}");
            assert_eq!(asking.statements.get(), statements, "{expected:?}");
        }
    }

    /// The statement that compares the store holding the erasure log says
    /// whether anyone is in it, so a start with nobody to erase again asks
    /// once. Someone there, a log that isn't there and a store that isn't
    /// asked about its log all leave the log to be read.
    #[test]
    fn a_start_learns_that_nobody_was_erased_as_it_compares_the_store() {
        const STORES: &[Store] = &[Store {
            name: "main",
            migrations: &[Migration {
                name: "a_first",
                digest: "1",
            }],
        }];
        let deployable = Deployable {
            program: || Err(Unreadable::NotThisFormat),
            stamp: STAMP,
            stores: STORES,
            qualified: "kiosk",
        };
        for (log, erased, nobody_erased, statements) in [
            (Some("main"), Some(false), true, 1),
            (Some("main"), Some(true), false, 1),
            // Refused, then looked at again in a transaction.
            (Some("main"), None, false, 3),
            (Some("other"), Some(false), false, 1),
            (None, Some(false), false, 1),
        ] {
            let asking = Rc::new(Asking::default());
            let store = Slow {
                turns: 1,
                applied: Some(vec![("a_first", "1")]),
                erased,
                asking: Rc::clone(&asking),
            };
            let found = block_on(compare_stores(
                &deployable,
                |_| Some(&store as &dyn Database),
                &[] as &[Unbuilt],
                Then::NextRequest,
                log,
            ))
            .expect("it wakes itself");
            assert!(found.current(), "{found:?}");
            assert_eq!(found.nobody_erased, nobody_erased, "{log:?} {erased:?}");
            assert_eq!(asking.statements.get(), statements, "{log:?} {erased:?}");
        }
    }

    /// A plan that can't be read stops the start on either host.
    #[test]
    fn a_plan_that_cant_be_read_stops_the_start() {
        let deployable = Deployable {
            program: || Err(Unreadable::NotThisFormat),
            stamp: STAMP,
            stores: &[],
            qualified: "kiosk",
        };
        let variables = std::collections::BTreeMap::new();
        let Err(problems) = start(&deployable, &variables, Target::Workers) else {
            panic!("it started")
        };
        assert_eq!(problems[0]["problem"], "plan_unreadable");
    }
}
