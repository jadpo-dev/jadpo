//! `jadpo watch` (area 17, "Watching code run: `jadpo watch`"; chunk E6):
//! waits for a named part of the code to run in `jadpo dev`, and prints
//! each run of it with its values in full.
//!
//! - `jadpo dev` keeps each request, delivery attempt and schedule run
//!   whole in `build/dev/watched.jsonl`, the last [`crate::trace::KEPT`],
//!   readable by its owner alone ([`crate::trace::DevTimelines::watched`]):
//!   its timeline, with each action's, read's, write's and provider call's
//!   input and output as code writes them
//!   ([`jadpo_runtime::timeline::Shown`]), never a secret.
//! - `jadpo watch <kind> <name>` names the code as the compiler knows it:
//!   a route, action, query, subscriber, schedule, provider operation
//!   (`call`), domain or file; a name it doesn't know is
//!   `cli.watch_arguments`, naming the nearest. It follows that file from
//!   the moment it was asked, so an agent can start it in the background
//!   and then trigger the flow without missing the run.
//! - Each match prints the step that ran: its inputs, its output or
//!   failure, what ran inside it with its time, rows and values, each
//!   step's state, the events it emitted and its request id, which
//!   `jadpo trace` opens. `--failed` and `--faulted` keep only runs that
//!   failed or faulted; `--once`, `--count` and `--timeout` end it, and a
//!   timeout before enough matches is `cli.watch_timed_out`. `--json`
//!   writes each match as one document on a line.
//!
//! Only development keeps values: production keeps spans alone (area 16,
//! "Telemetry"), so there is nothing for it to read there.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read as _, Seek as _, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use jadpo_diag::{Diagnostic, rule};
use jadpo_term::{
    Bit, Block, ColorChoice, Environment, Fact, Outcome, Screen, Stream, Style, Symbol, Token,
};
use serde_json::{Value, json};

use crate::run::{Call, Reply, Session};

/// The value column, as the design language's grid puts it.
const VALUE: usize = 12;

// --- what dev keeps -------------------------------------------------------------

/// A request's timeline document as `jadpo watch` reads it: each span with
/// its values, the route's placeholders and input, and what it was.
pub(crate) fn request_run(
    mut document: Value,
    timeline: &jadpo_runtime::timeline::Timeline,
) -> Value {
    jadpo_runtime::timeline::with_values(&mut document, timeline, 0);
    let route = document["route"].as_str().unwrap_or_default().to_string();
    let names = jadpo_runtime::recording::placeholders(&route);
    let captured = &timeline.captured;
    let mut input: Vec<String> = names
        .iter()
        .zip(&captured.params)
        .filter_map(|(name, value)| Some(format!("{name}: {}", value.as_ref()?)))
        .collect();
    if let Some(value) = &captured.input {
        input.push(value.to_string());
    }
    if let Some(object) = document.as_object_mut() {
        object.insert("kind".to_string(), json!("request"));
        object.insert("input".to_string(), json!(input));
    }
    document
}

// --- the command ----------------------------------------------------------------

/// What can be watched, as the command line names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Route,
    Action,
    Query,
    Subscriber,
    Schedule,
    Call,
    Domain,
    File,
}

const KINDS: [(&str, Kind); 8] = [
    ("route", Kind::Route),
    ("action", Kind::Action),
    ("query", Kind::Query),
    ("subscriber", Kind::Subscriber),
    ("schedule", Kind::Schedule),
    ("call", Kind::Call),
    ("domain", Kind::Domain),
    ("file", Kind::File),
];

impl Kind {
    fn word(self) -> &'static str {
        KINDS
            .iter()
            .find(|(_, kind)| *kind == self)
            .map_or("", |(word, _)| word)
    }
}

/// What is watched: its kind and its name as the compiler knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub kind: Kind,
    /// `planning.add_todo`, `POST /todos/{todo_id}/done`,
    /// `couriers.pickups.create`, `planning`,
    /// `domains/planning/actions/add_todo.jadpo`.
    pub name: String,
    /// An action's, query's, subscriber's or schedule's own name,
    /// `add_todo`.
    bare: String,
    /// Where a subscriber or schedule is written, `file:line`, which a run
    /// of it doesn't say.
    place: Option<String>,
}

/// What `jadpo watch` was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WatchCodeArgs {
    pub root: PathBuf,
    pub target: Target,
    pub failed: bool,
    pub faulted: bool,
    /// How many matches it waits for; `None` until stopped.
    pub count: Option<usize>,
    /// `--timeout` as written and in milliseconds.
    pub timeout: Option<(String, u64)>,
    pub full: bool,
    pub json: bool,
    pub choice: ColorChoice,
    /// When it was asked for, in milliseconds since 1970: the runs kept
    /// from then on are watched.
    pub since_ms: u64,
    /// Where each subscriber and schedule is written, by the name a run
    /// of it carries: for a domain or a file.
    places: BTreeMap<String, String>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

fn arguments(headline: String, reason: String, next: String) -> Diagnostic {
    Diagnostic::new(&rule::CLI_WATCH_ARGUMENTS, headline)
        .reason(reason)
        .next(next)
}

pub fn watch(call: &Call) -> Reply {
    let since_ms = now_ms();
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return crate::fmt::project_not_found("watch");
    };
    let words: Vec<String> = KINDS.iter().map(|(word, _)| (*word).to_string()).collect();
    let [kind, name] = call.arguments.as_slice() else {
        return Reply::failed(arguments(
            "`jadpo watch` takes what to watch and its name".to_string(),
            format!(
                "It waits for one part of the code to run in `jadpo dev`: {}, named as the compiler knows it.",
                crate::run::either(&crate::run::quoted(words.iter()))
            ),
            "Run `jadpo watch <kind> <name>`, as `jadpo watch action shipping.book_collection`"
                .to_string(),
        ));
    };
    let Some(kind) = KINDS
        .iter()
        .find(|(word, _)| word == kind)
        .map(|(_, kind)| *kind)
    else {
        let near = jadpo_diag::nearest(kind, words.iter().map(String::as_str));
        return Reply::failed(arguments(
            format!("`jadpo watch` can't watch `{kind}`"),
            format!(
                "It watches {}.",
                crate::run::either(&crate::run::quoted(words.iter()))
            ),
            match near {
                Some(near) => format!("Use `{near}`: `jadpo watch {near} {name}`"),
                None => "Name one of the kinds listed".to_string(),
            },
        ));
    };
    let count = match (call.flag("--once"), call.value("--count")) {
        (true, Some(_)) => {
            return Reply::failed(arguments(
                "`--once` and `--count` both say how many runs to wait for".to_string(),
                "`--once` is `--count 1`.".to_string(),
                "Give one of them".to_string(),
            ));
        }
        (true, None) => Some(1),
        (false, Some(written)) => match written.parse::<usize>() {
            Ok(count) if count > 0 => Some(count),
            _ => {
                return Reply::failed(arguments(
                    format!("`--count {written}` isn't a number of runs"),
                    "`--count` is how many matching runs to wait for, 1 or more.".to_string(),
                    "Give a whole number, as `--count 3`".to_string(),
                ));
            }
        },
        (false, None) => None,
    };
    let timeout = match call.value("--timeout") {
        None => None,
        Some(written) => match jadpo_std::Dur::parse(written) {
            Some(duration) if duration.millis > 0 => {
                Some((written.to_string(), duration.millis as u64))
            }
            _ => {
                return Reply::failed(arguments(
                    format!("`--timeout {written}` isn't a duration"),
                    "`--timeout` is how long to wait, written as a duration is in code."
                        .to_string(),
                    "Give a duration such as `--timeout 30s` or `--timeout 500ms`".to_string(),
                ));
            }
        },
    };
    let loaded = jadpo_db::load(&root);
    let (target, places) = match resolve(&cwd, &root, &loaded, kind, name) {
        Ok(found) => found,
        Err(reply) => return reply,
    };
    Reply::Session(Session::WatchCode(Box::new(WatchCodeArgs {
        root,
        target,
        failed: call.flag("--failed"),
        faulted: call.flag("--faulted"),
        count,
        timeout,
        full: call.flag("--full"),
        json: false,
        choice: ColorChoice::Auto,
        since_ms,
        places,
    })))
}

/// The code `kind` and `name` name in `loaded`, with where each
/// subscriber and schedule is written; or why there's none.
fn resolve(
    cwd: &Path,
    root: &Path,
    loaded: &jadpo_db::Loaded,
    kind: Kind,
    name: &str,
) -> Result<(Target, BTreeMap<String, String>), Reply> {
    let db = &loaded.db;
    let project = loaded.project;
    let symbols = jadpo_db::symbols(db, project);
    let texts = jadpo_db::source_texts(db, project);
    let line = |path: &str, symbol: &jadpo_db::Symbol| -> String {
        let text = texts.get(path).map(String::as_str).unwrap_or_default();
        let at =
            text.lines()
                .position(|line| {
                    let line = line.trim_start();
                    line.split_whitespace().nth(1).map(|word| {
                        word.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '_')
                    }) == Some(symbol.name.as_str())
                })
                .map_or(1, |at| at + 1);
        format!("{path}:{at}")
    };
    // Each of the app's own declarations of one kind, as `domain.name`.
    let declared = |of: jadpo_db::ItemKind| -> Vec<(String, &jadpo_db::Symbol)> {
        symbols
            .declarations
            .values()
            .flatten()
            .filter(|symbol| symbol.kind == of && !symbol.test && symbol.library.is_none())
            .map(|symbol| {
                let qualified = match symbol.ownership.domain() {
                    Some(domain) => format!("{domain}.{}", symbol.name),
                    None => symbol.name.clone(),
                };
                (qualified, symbol)
            })
            .collect()
    };
    let mut places = BTreeMap::new();
    for of in [jadpo_db::ItemKind::Subscriber, jadpo_db::ItemKind::Schedule] {
        for (qualified, symbol) in declared(of) {
            let place = line(&symbol.path, symbol);
            places.insert(symbol.name.clone(), place.clone());
            places.insert(qualified, place);
        }
    }
    let known: Vec<String>;
    let target = |name: String, bare: String, place: Option<String>| Target {
        kind,
        name,
        bare,
        place,
    };
    let found: Option<Target> = match kind {
        Kind::Action | Kind::Query | Kind::Subscriber | Kind::Schedule => {
            let of = match kind {
                Kind::Action => jadpo_db::ItemKind::Action,
                Kind::Query => jadpo_db::ItemKind::Query,
                Kind::Subscriber => jadpo_db::ItemKind::Subscriber,
                _ => jadpo_db::ItemKind::Schedule,
            };
            let all = declared(of);
            known = all.iter().map(|(qualified, _)| qualified.clone()).collect();
            // `domain.name`, or a name only one domain declares.
            let matching: Vec<&(String, &jadpo_db::Symbol)> = all
                .iter()
                .filter(|(qualified, symbol)| *qualified == name || symbol.name == name)
                .collect();
            match matching.as_slice() {
                [(qualified, symbol)] => Some(target(
                    qualified.clone(),
                    symbol.name.clone(),
                    Some(line(&symbol.path, symbol)),
                )),
                _ => None,
            }
        }
        Kind::Route => {
            let routes = crate::trace::Known::of(db, project).routes;
            known = routes.keys().cloned().collect();
            routes
                .get(name)
                .map(|place| target(name.to_string(), name.to_string(), Some(place.clone())))
        }
        Kind::Call => {
            let prepared = match jadpo_interp::Prepared::load(db, project) {
                Ok(prepared) => prepared,
                Err(problems) => {
                    return Err(crate::migrate::blocked(
                        loaded,
                        cwd,
                        problems,
                        "nothing watched",
                    ));
                }
            };
            let plan = prepared.plan();
            known = plan
                .providers()
                .operations
                .iter()
                .filter_map(|op| {
                    Some(format!(
                        "{}.{}",
                        plan.connection_name(op.connection)?,
                        op.name
                    ))
                })
                .collect();
            known
                .iter()
                .find(|operation| *operation == name)
                .map(|operation| target(operation.clone(), operation.clone(), None))
        }
        Kind::Domain => {
            known = symbols.domains.iter().cloned().collect();
            symbols
                .domains
                .contains(name)
                .then(|| target(name.to_string(), name.to_string(), None))
        }
        Kind::File => {
            known = texts
                .keys()
                .filter(|path| path.ends_with(".jadpo") && !path.ends_with(".test.jadpo"))
                .cloned()
                .collect();
            // As written from the folder it runs in, or from the project.
            let from_cwd = cwd
                .join(name)
                .strip_prefix(root)
                .ok()
                .map(|path| path.to_string_lossy().replace('\\', "/"));
            [Some(name.to_string()), from_cwd]
                .into_iter()
                .flatten()
                .find(|path| known.contains(path))
                .map(|path| target(path.clone(), path, None))
        }
    };
    match found {
        Some(target) => Ok((target, places)),
        None => {
            let word = kind.word();
            let what = match kind {
                Kind::Call => "provider operation".to_string(),
                other => other.word().to_string(),
            };
            let near = jadpo_diag::nearest(name, known.iter().map(String::as_str));
            let listed = if known.is_empty() {
                ", and the project has none".to_string()
            } else if known.len() <= 8 {
                format!(
                    ": {}",
                    crate::run::either(&crate::run::quoted(known.iter()))
                )
            } else {
                format!(", and the project has {}", known.len())
            };
            let article = if what.starts_with(['a', 'e', 'i', 'o', 'u']) {
                "An"
            } else {
                "A"
            };
            let named = match kind {
                Kind::Call => "`<connection>.<resource>.<operation>`, as the code calls it",
                Kind::Route => "its method and path as declared, `POST /todos/{id}`",
                Kind::File => "its path in the project",
                Kind::Domain => "its folder's name under `domains/`",
                _ => "`<domain>.<name>`",
            };
            Err(Reply::failed(arguments(
                format!("The project has no {what} `{name}`"),
                format!("{article} {what} is named by {named}{listed}."),
                match near {
                    Some(near) => format!("Use `{near}`: `jadpo watch {word} {near}`"),
                    None => format!(
                        "Name {} {what} the project declares",
                        article.to_lowercase()
                    ),
                },
            )))
        }
    }
}

// --- following ------------------------------------------------------------------

/// Reads the runs `jadpo dev` keeps as they are added.
struct Follower {
    path: PathBuf,
    /// Where it has read to, and the file it read it in.
    offset: u64,
    file: Option<u64>,
    /// Each run read, by its number, so a file trimmed under the limit and
    /// read again from its start gives none twice.
    seen: BTreeSet<u64>,
    /// The request each trace answered, so a delivery names the request
    /// that set it off.
    requests: BTreeMap<String, String>,
}

impl Follower {
    fn new(root: &Path) -> Follower {
        Follower {
            path: root.join(crate::trace::WATCHED),
            offset: 0,
            file: None,
            seen: BTreeSet::new(),
            requests: BTreeMap::new(),
        }
    }

    /// The runs added since it last read.
    fn read(&mut self) -> Vec<Value> {
        let Ok(mut file) = std::fs::File::open(&self.path) else {
            return Vec::new();
        };
        let Ok(meta) = file.metadata() else {
            return Vec::new();
        };
        let identity = file_identity(&meta);
        if identity != self.file || meta.len() < self.offset {
            self.offset = 0;
            self.file = identity;
        }
        if file.seek(std::io::SeekFrom::Start(self.offset)).is_err() {
            return Vec::new();
        }
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_err() {
            return Vec::new();
        }
        // Only whole lines: one still being written is read next time.
        let Some(end) = bytes.iter().rposition(|byte| *byte == b'\n') else {
            return Vec::new();
        };
        self.offset += end as u64 + 1;
        let mut runs = Vec::new();
        for line in String::from_utf8_lossy(&bytes[..end]).lines() {
            let Ok(run) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let Some(number) = run["run"].as_u64() else {
                continue;
            };
            if !self.seen.insert(number) {
                continue;
            }
            if let (Some(trace), Some(request)) =
                (run["traceId"].as_str(), run["requestId"].as_str())
                && run["kind"] == "request"
            {
                self.requests.insert(trace.to_string(), request.to_string());
            }
            runs.push(run);
        }
        // What is remembered stays bounded.
        while self.seen.len() > 4 * crate::trace::KEPT {
            self.seen.pop_first();
        }
        if self.requests.len() > 4 * crate::trace::KEPT {
            self.requests.clear();
        }
        runs
    }
}

#[cfg(unix)]
fn file_identity(meta: &std::fs::Metadata) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    Some(meta.ino())
}

#[cfg(not(unix))]
fn file_identity(_: &std::fs::Metadata) -> Option<u64> {
    None
}

/// Runs `jadpo watch` until it has its matches, its time is up or it is
/// stopped: its exit code.
pub fn serve(args: &WatchCodeArgs, env: &Environment) -> u8 {
    let stop =
        jadpo_host_native::stop_signals().unwrap_or_else(|_| Arc::new(AtomicBool::new(false)));
    let mut out = std::io::stdout();
    let mut err = std::io::stderr();
    serve_to(args, env, &mut out, &mut err, &|| {
        stop.load(Ordering::SeqCst)
    })
}

/// [`serve`], writing to `out` and `err`, until `stopped` says so.
pub fn serve_to(
    args: &WatchCodeArgs,
    env: &Environment,
    out: &mut dyn Write,
    err: &mut dyn Write,
    stopped: &dyn Fn() -> bool,
) -> u8 {
    let style = Style::detect(env, args.json, args.choice, Stream::Stdout);
    let err_style = Style::detect(env, args.json, args.choice, Stream::Stderr);
    if !args.json {
        let _ = err.write_all(header(args).render(&err_style).as_bytes());
        let _ = err.flush();
    }
    let mut follower = Follower::new(&args.root);
    let mut matches = 0usize;
    let mut last_request: Option<String> = None;
    loop {
        for run in follower.read() {
            if run["keptAtMs"].as_u64().unwrap_or_default() < args.since_ms {
                continue;
            }
            for mut found in matched(args, &run) {
                if let (None, Some(trace)) =
                    (found["requestId"].as_str(), found["traceId"].as_str())
                    && let Some(request) = follower.requests.get(trace)
                {
                    found["requestId"] = json!(request);
                }
                if let Some(request) = found["requestId"].as_str() {
                    last_request = Some(request.to_string());
                }
                matches += 1;
                let text = if args.json {
                    jadpo_term::short_envelope(
                        Some("watch"),
                        Some(crate::telemetry::to_json(&found)),
                        &[],
                        &(),
                    )
                    .to_line()
                } else {
                    let block = Screen::new().with(Block::Lines(lines(&found, args.full)));
                    let mut text = block.render(&style);
                    if matches > 1 {
                        text.insert(0, '\n');
                    }
                    text
                };
                let _ = out.write_all(text.as_bytes());
                let _ = out.flush();
                if args.count.is_some_and(|count| matches >= count) {
                    footer(args, out, &style, matches, last_request.as_deref(), "");
                    return 0;
                }
            }
        }
        if let Some((written, ms)) = &args.timeout
            && now_ms() >= args.since_ms.saturating_add(*ms)
        {
            let problem = timed_out(args, written, matches);
            if args.json {
                let line = jadpo_term::short_envelope(
                    Some("watch"),
                    Some(jadpo_term::Json::object([(
                        "matches",
                        jadpo_term::Json::from(matches),
                    )])),
                    std::slice::from_ref(&problem),
                    &(),
                )
                .to_line();
                let _ = out.write_all(line.as_bytes());
            } else {
                let screen = Screen::new().with(Block::diagnostic(
                    &problem,
                    &BTreeMap::<String, String>::new(),
                ));
                let _ = err.write_all(screen.render(&err_style).as_bytes());
            }
            let _ = out.flush();
            let _ = err.flush();
            return 1;
        }
        if stopped() {
            if !args.json {
                footer(
                    args,
                    out,
                    &style,
                    matches,
                    last_request.as_deref(),
                    "stopped",
                );
            }
            return 0;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// `jadpo watch  action planning.add_todo · until 1 match · for 30 s`.
fn header(args: &WatchCodeArgs) -> Screen {
    let mut facts = vec![format!("{} {}", args.target.kind.word(), args.target.name)];
    match (args.failed, args.faulted) {
        (true, true) => facts.push("failed or faulted runs".to_string()),
        (true, false) => facts.push("failed runs".to_string()),
        (false, true) => facts.push("faulted runs".to_string()),
        (false, false) => {}
    }
    match args.count {
        Some(1) => facts.push("until 1 match".to_string()),
        Some(count) => facts.push(format!("until {count} matches")),
        None => facts.push("until stopped".to_string()),
    }
    if let Some((written, _)) = &args.timeout {
        facts.push(format!("for {written}"));
    }
    Screen::new().with(Block::header("jadpo watch", facts).with_text(
        "Waiting for `jadpo dev` to run it; values are shown in full, on this machine only.",
    ))
}

/// The footer, and the one command to run next.
fn footer(
    args: &WatchCodeArgs,
    out: &mut dyn Write,
    style: &Style,
    matches: usize,
    request: Option<&str>,
    how: &str,
) {
    if args.json {
        return;
    }
    let counted = if matches == 1 {
        "1 match".to_string()
    } else {
        format!("{matches} matches")
    };
    let headline = if how.is_empty() {
        counted
    } else {
        format!("{how}  {counted}")
    };
    let mut screen = Screen::new().with(Block::summary(
        Outcome::Success,
        headline,
        Vec::<Fact>::new(),
    ));
    if let Some(request) = request {
        screen.push(Block::hint(
            format!("jadpo trace {}", short_request(request)),
            "shows the whole request",
        ));
    }
    let _ = out.write_all(format!("\n{}", screen.render(style)).as_bytes());
    let _ = out.flush();
}

fn timed_out(args: &WatchCodeArgs, written: &str, matches: usize) -> Diagnostic {
    let what = format!("{} `{}`", args.target.kind.word(), args.target.name);
    let wanted = args.count.unwrap_or(1);
    let headline = if matches == 0 {
        format!("No run of {what} in {written}")
    } else {
        format!("Only {matches} of {wanted} runs of {what} in {written}")
    };
    Diagnostic::new(&rule::CLI_WATCH_TIMED_OUT, headline)
        .reason(
            "`jadpo watch` sees what `jadpo dev` runs on this machine, and it ran nothing that matched before the timeout.",
        )
        .next("Check `jadpo dev` is running, trigger the flow after starting the watch, or give a longer `--timeout`")
}

/// A request's id as `jadpo dev`'s lines shorten it.
fn short_request(id: &str) -> String {
    id.chars().take(8).collect()
}

// --- matching -------------------------------------------------------------------

/// How a run or a step ended: `succeeded`, `failed` or `faulted`.
fn outcome_of_span(span: &Value) -> &'static str {
    match span["ended"].as_str() {
        Some("value") => "succeeded",
        Some("fault") => "faulted",
        _ => "failed",
    }
}

/// What the kind of a span is called: `action`, `query`, `write`, `call`.
fn span_word(span: &Value) -> &'static str {
    match span["kind"].as_str() {
        Some("action") => "action",
        Some("read") => "query",
        Some("write") => "write",
        _ => "call",
    }
}

/// A span's name as `jadpo watch` names it: an action by its domain and
/// its own name, from where it is declared; anything else as the code
/// calls it.
fn span_name(span: &Value) -> String {
    let name = span["name"].as_str().unwrap_or_default();
    if span["kind"] != "action" {
        return name.to_string();
    }
    match span["place"]
        .as_str()
        .and_then(|place| place.strip_prefix("domains/"))
        .and_then(|rest| rest.split('/').next())
    {
        Some(domain) => format!("{domain}.{name}"),
        None => name.to_string(),
    }
}

/// The file part of a `file:line` place.
fn file_of(place: &str) -> &str {
    place.rsplit_once(':').map_or(place, |(file, _)| file)
}

/// Whether `place` is in the domain or file `target` names.
fn in_scope(target: &Target, place: Option<&str>) -> bool {
    let Some(file) = place.map(file_of) else {
        return false;
    };
    match target.kind {
        Kind::Domain => file.starts_with(&format!("domains/{}/", target.name)),
        Kind::File => file == target.name,
        _ => false,
    }
}

/// Whether span `span` is the code `target` names.
fn is_target(target: &Target, span: &Value) -> bool {
    let name = span["name"].as_str().unwrap_or_default();
    match (target.kind, span["kind"].as_str()) {
        (Kind::Action, Some("action")) => span_name(span) == target.name,
        (Kind::Query, Some("read")) => name == target.bare || name == target.name,
        (Kind::Call, Some("call")) => name == target.name,
        (Kind::Domain | Kind::File, _) => in_scope(target, span["place"].as_str()),
        _ => false,
    }
}

/// Each match `run` holds for `args`, as `jadpo watch` gives it.
fn matched(args: &WatchCodeArgs, run: &Value) -> Vec<Value> {
    let target = &args.target;
    let spans = run["spans"].as_array().cloned().unwrap_or_default();
    let kind = run["kind"].as_str().unwrap_or_default();
    let found: Vec<Value> = match (target.kind, kind) {
        (Kind::Route, "request") if run["route"] == target.name.as_str() => {
            vec![whole(run, &spans, target.place.as_deref())]
        }
        (Kind::Subscriber, "delivery")
            if run["subscriber"] == target.bare.as_str()
                || run["subscriber"] == target.name.as_str() =>
        {
            vec![named(
                whole(run, &spans, target.place.as_deref()),
                &target.name,
            )]
        }
        (Kind::Schedule, "schedule")
            if (run["schedule"] == target.bare.as_str()
                || run["schedule"] == target.name.as_str())
                && run["state"] != "skipped" =>
        {
            vec![named(
                whole(run, &spans, target.place.as_deref()),
                &target.name,
            )]
        }
        (Kind::Domain | Kind::File, _) => {
            // The run itself when its route, subscriber or schedule is in
            // scope; otherwise each outermost step that is.
            let place = match kind {
                "request" => run["routePlace"].as_str().map(str::to_string),
                "delivery" => run["subscriber"]
                    .as_str()
                    .and_then(|name| args.places.get(name).cloned()),
                "schedule" => run["schedule"]
                    .as_str()
                    .and_then(|name| args.places.get(name).cloned()),
                _ => None,
            };
            let skipped = kind == "schedule" && run["state"] == "skipped";
            if in_scope(target, place.as_deref()) && !skipped {
                vec![whole(run, &spans, place.as_deref())]
            } else {
                outermost(target, &spans)
                    .into_iter()
                    .map(|at| step(run, &spans, at))
                    .collect()
            }
        }
        (Kind::Action | Kind::Query | Kind::Call, _) => spans
            .iter()
            .enumerate()
            .filter(|(_, span)| is_target(target, span))
            .map(|(at, _)| step(run, &spans, at))
            .collect(),
        _ => Vec::new(),
    };
    found
        .into_iter()
        .filter(|found| {
            let outcome = found["outcome"].as_str().unwrap_or_default();
            match (args.failed, args.faulted) {
                (false, false) => true,
                (true, false) => outcome == "failed",
                (false, true) => outcome == "faulted",
                (true, true) => outcome != "succeeded",
            }
        })
        .map(|mut found| {
            if let Some(object) = found.as_object_mut() {
                object.insert(
                    "watched".to_string(),
                    json!({ "kind": target.kind.word(), "name": target.name }),
                );
                object.insert("traceId".to_string(), run["traceId"].clone());
                object.insert(
                    "at".to_string(),
                    json!(jadpo_std::format_instant(
                        i64::try_from(run["keptAtMs"].as_u64().unwrap_or_default())
                            .unwrap_or(i64::MAX)
                    )),
                );
                if !object.contains_key("requestId") {
                    object.insert("requestId".to_string(), run["requestId"].clone());
                }
            }
            found
        })
        .collect()
}

/// `found` named as the compiler knows it, `planning.read_added`, where
/// its run carries only its own name.
fn named(mut found: Value, name: &str) -> Value {
    found["name"] = json!(name);
    found
}

/// The spans in scope of a domain or file whose parents aren't.
fn outermost(target: &Target, spans: &[Value]) -> Vec<usize> {
    spans
        .iter()
        .enumerate()
        .filter(|(_, span)| {
            if !in_scope(target, span["place"].as_str()) {
                return false;
            }
            let mut parent = span["parent"].as_u64();
            let mut hops = 0;
            while let Some(up) = parent.and_then(|up| spans.get(up as usize)) {
                if in_scope(target, up["place"].as_str()) {
                    return false;
                }
                parent = up["parent"].as_u64();
                hops += 1;
                if hops > spans.len() {
                    break;
                }
            }
            true
        })
        .map(|(at, _)| at)
        .collect()
}

/// Whether span `at` lies under span `root`.
fn under(spans: &[Value], at: usize, root: usize) -> Option<usize> {
    let mut depth = 0;
    let mut parent = spans[at]["parent"].as_u64();
    while let Some(up) = parent {
        depth += 1;
        if up as usize == root {
            return Some(depth);
        }
        parent = spans
            .get(up as usize)
            .and_then(|span| span["parent"].as_u64());
        if depth > spans.len() {
            break;
        }
    }
    None
}

/// The depth of span `at` from the top of its run.
fn depth_of(spans: &[Value], at: usize) -> usize {
    let mut depth = 0;
    let mut parent = spans[at]["parent"].as_u64();
    while let Some(up) = parent {
        depth += 1;
        parent = spans
            .get(up as usize)
            .and_then(|span| span["parent"].as_u64());
        if depth > spans.len() {
            break;
        }
    }
    depth
}

/// One span inside a match, with its values: `depth` 1 for one directly
/// inside it.
fn inner(spans: &[Value], at: usize, depth: usize, calls: &BTreeMap<usize, Value>) -> Value {
    let span = &spans[at];
    let mut one = json!({
        "kind": span_word(span),
        "name": span_name(span),
        "depth": depth,
        "place": span["place"],
        "ms": span["ms"],
        "rows": span["rows"],
        "outcome": outcome_of_span(span),
        "code": span["code"],
        "input": span.get("input").cloned().unwrap_or(Value::Null),
        "output": span.get("output").cloned().unwrap_or(Value::Null),
        "statements": span["statements"],
    });
    if let (Some(call), Some(object)) = (calls.get(&at), one.as_object_mut()) {
        object.insert("source".to_string(), call["source"].clone());
        object.insert("step".to_string(), call["step"].clone());
        object.insert("ended".to_string(), call["ended"].clone());
    }
    one
}

/// The provider calls `run` lists, by the span each is: the run's calls
/// are in the order their spans are.
fn calls_by_span(run: &Value, spans: &[Value]) -> BTreeMap<usize, Value> {
    let listed = run["calls"].as_array().cloned().unwrap_or_default();
    let at: Vec<usize> = spans
        .iter()
        .enumerate()
        .filter(|(_, span)| span["kind"] == "call")
        .map(|(at, _)| at)
        .collect();
    if at.len() != listed.len() {
        return BTreeMap::new();
    }
    at.into_iter().zip(listed).collect()
}

/// The names of the events `run` emitted: `TodoAdded`.
fn events(run: &Value) -> Vec<Value> {
    run["emitted"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|name| json!(name.rsplit('.').next().unwrap_or(name)))
        .collect()
}

/// The steps the actions named in `actions` reached.
fn steps_of(run: &Value, actions: &BTreeSet<String>) -> Vec<Value> {
    run["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|step| {
            step["action"]
                .as_str()
                .is_some_and(|action| actions.contains(action))
        })
        .cloned()
        .collect()
}

/// A match on one span of `run`, the step at `at`.
fn step(run: &Value, spans: &[Value], at: usize) -> Value {
    let span = &spans[at];
    let calls = calls_by_span(run, spans);
    let inside: Vec<Value> = (0..spans.len())
        .filter_map(|other| Some((other, under(spans, other, at)?)))
        .map(|(other, depth)| inner(spans, other, depth, &calls))
        .collect();
    let mut actions = BTreeSet::new();
    for other in std::iter::once(at)
        .chain((0..spans.len()).filter(|other| under(spans, *other, at).is_some()))
    {
        if spans[other]["kind"] == "action" {
            actions.insert(
                spans[other]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            );
        }
    }
    let outcome = outcome_of_span(span);
    let failure = match &run["failure"] {
        failure @ Value::Object(_) if outcome == "failed" && failure["code"] == span["code"] => {
            failure.clone()
        }
        _ => Value::Null,
    };
    // A run's events are its outermost action's.
    let top = span["parent"].is_null() && span["kind"] == "action";
    let mut found = json!({
        "kind": span_word(span),
        "name": span_name(span),
        "place": span["place"],
        "outcome": outcome,
        "code": span["code"],
        "failure": failure,
        "ms": span["ms"],
        "rows": span["rows"],
        "input": span.get("input").cloned().unwrap_or(json!([])),
        "output": span.get("output").cloned().unwrap_or(Value::Null),
        "statements": span["statements"],
        "inside": inside,
        "steps": steps_of(run, &actions),
        "events": if top { events(run) } else { Vec::new() },
        "run": run_of(run),
    });
    if span["kind"] == "call"
        && let (Some(call), Some(object)) = (calls.get(&at), found.as_object_mut())
    {
        object.insert("source".to_string(), call["source"].clone());
        object.insert("step".to_string(), call["step"].clone());
    }
    found
}

/// What `run` was: a request's route, a delivery's subscriber or a
/// schedule's run.
fn run_of(run: &Value) -> Value {
    match run["kind"].as_str() {
        Some("request") => json!({
            "kind": "request",
            "route": run["route"],
            "method": run["method"],
            "path": run["path"],
            "status": run["status"],
        }),
        Some("delivery") => json!({
            "kind": "delivery",
            "subscriber": run["subscriber"],
            "event": run["event"],
            "delivery": run["delivery"],
            "state": run["state"],
        }),
        _ => json!({
            "kind": "schedule",
            "schedule": run["schedule"],
            "state": run["state"],
        }),
    }
}

/// A match on a whole run: a route's request, a subscriber's delivery or a
/// schedule's run, declared at `place`.
fn whole(run: &Value, spans: &[Value], place: Option<&str>) -> Value {
    let calls = calls_by_span(run, spans);
    let inside: Vec<Value> = (0..spans.len())
        .map(|at| inner(spans, at, depth_of(spans, at) + 1, &calls))
        .collect();
    let all: BTreeSet<String> = spans
        .iter()
        .filter(|span| span["kind"] == "action")
        .filter_map(|span| span["name"].as_str().map(str::to_string))
        .collect();
    let first = spans.iter().find(|span| span["parent"].is_null());
    let kind = run["kind"].as_str().unwrap_or_default();
    let faulted = !run["fault"].is_null() || first.is_some_and(|span| span["ended"] == "fault");
    let (outcome, code) = match kind {
        "request" => {
            let status = run["status"].as_u64().unwrap_or_default();
            if !run["fault"].is_null() {
                ("faulted", run["fault"]["classification"].clone())
            } else if status >= 400 {
                ("failed", run["code"].clone())
            } else {
                ("succeeded", Value::Null)
            }
        }
        _ => match run["state"].as_str() {
            Some("succeeded") => ("succeeded", Value::Null),
            Some(state) => (
                if faulted { "faulted" } else { "failed" },
                if run["code"].is_null() {
                    json!(state)
                } else {
                    run["code"].clone()
                },
            ),
            None => ("failed", run["code"].clone()),
        },
    };
    let (word, name) = match kind {
        "request" => ("route", run["route"].clone()),
        "delivery" => ("subscriber", run["subscriber"].clone()),
        _ => ("schedule", run["schedule"].clone()),
    };
    let input = match kind {
        "request" => run["input"].clone(),
        _ => first
            .and_then(|span| span.get("input").cloned())
            .unwrap_or(json!([])),
    };
    let failure = if outcome == "failed" {
        run["failure"].clone()
    } else {
        Value::Null
    };
    let mut found = json!({
        "kind": word,
        "name": name,
        "place": place,
        "outcome": outcome,
        "code": code,
        "failure": failure,
        "ms": run["ms"],
        "input": input,
        "output": first.and_then(|span| span.get("output").cloned()).unwrap_or(Value::Null),
        "inside": inside,
        "steps": steps_of(run, &all),
        "events": events(run),
        "run": run_of(run),
    });
    if let Some(object) = found.as_object_mut() {
        match kind {
            "request" => {
                object.insert("status".to_string(), run["status"].clone());
                object.insert("requestId".to_string(), run["requestId"].clone());
            }
            "delivery" => {
                object.insert(
                    "event".to_string(),
                    json!(
                        run["event"]
                            .as_str()
                            .map(|event| event.rsplit('.').next().unwrap_or(event))
                    ),
                );
                object.insert("delivery".to_string(), run["delivery"].clone());
            }
            _ => {}
        }
    }
    found
}

// --- showing --------------------------------------------------------------------

type Line = Vec<Bit>;

fn text(value: impl Into<String>) -> Bit {
    Bit::Text(value.into())
}

fn muted(value: impl Into<String>) -> Bit {
    Bit::Painted(Token::Muted, value.into())
}

/// A label at `indent`, padded to the value column.
fn label(indent: usize, word: &str, token: Option<Token>) -> Line {
    let pad = VALUE.saturating_sub(indent + word.chars().count()).max(2);
    let word = match token {
        Some(token) => Bit::Painted(token, word.to_string()),
        None => muted(word),
    };
    vec![text(" ".repeat(indent)), word, text(" ".repeat(pad))]
}

/// A value at the end of a line: whole with `--full`, else cut to fit.
fn value(full: bool, value: &str) -> Bit {
    if full {
        text(value)
    } else {
        Bit::Fit(None, value.to_string())
    }
}

/// How a match or a step ended, in its colour: `succeeded`, `failed
/// todo_already_done`, `fault internal_fault`.
fn ended(outcome: &str, code: Option<&str>) -> (Symbol, Token, String) {
    match outcome {
        "succeeded" => (Symbol::Success, Token::Success, "succeeded".to_string()),
        "faulted" => (
            Symbol::Failure,
            Token::Failure,
            format!("fault {}", code.unwrap_or("internal_fault")),
        ),
        _ => (
            Symbol::Failure,
            Token::Failure,
            match code {
                Some(code) => format!("failed {code}"),
                None => "failed".to_string(),
            },
        ),
    }
}

/// The lines of one match.
fn lines(found: &Value, full: bool) -> Vec<Line> {
    let mut out = Vec::new();
    let (symbol, token, word) = ended(
        found["outcome"].as_str().unwrap_or_default(),
        found["code"].as_str(),
    );
    let mut headline = vec![
        Bit::Symbol(symbol, token),
        Bit::Bold(format!(
            "{} {}",
            found["kind"].as_str().unwrap_or_default(),
            found["name"].as_str().unwrap_or_default()
        )),
        text("  "),
        Bit::Painted(token, word),
    ];
    if let Some(status) = found["status"].as_u64() {
        headline.push(muted(format!("  {status}")));
    }
    if let Some(ms) = found["ms"].as_u64() {
        headline.push(muted(format!("  {ms} ms")));
    }
    match (found["requestId"].as_str(), found["traceId"].as_str()) {
        (Some(request), _) => headline.push(muted(format!("  {}", short_request(request)))),
        (None, Some(trace)) => {
            headline.push(muted(format!("  trace {}", &trace[..trace.len().min(8)])))
        }
        (None, None) => {}
    }
    out.push(headline);
    if let Some(place) = found["place"].as_str() {
        let mut line = label(2, "at", None);
        line.push(text(place));
        out.push(line);
    }
    if let Some(event) = found["event"].as_str() {
        let mut line = label(2, "event", None);
        line.push(text(event));
        out.push(line);
    }
    for (n, input) in found["input"].as_array().into_iter().flatten().enumerate() {
        let mut line = if n == 0 {
            label(2, "input", None)
        } else {
            vec![text(" ".repeat(VALUE))]
        };
        line.push(value(full, input.as_str().unwrap_or_default()));
        out.push(line);
    }
    if let Some(output) = found["output"].as_str() {
        let mut line = label(2, "output", None);
        line.push(value(full, output));
        out.push(line);
    }
    if let Some(failure) = found["failure"].as_object() {
        let mut line = label(2, "failure", Some(Token::Failure));
        line.push(Bit::Painted(
            Token::Failure,
            failure
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        ));
        if let Some(place) = failure.get("place").and_then(Value::as_str) {
            line.push(muted(format!("  {place}")));
        }
        out.push(line);
    }
    if full {
        statements(&mut out, found, VALUE);
    }
    for one in found["inside"].as_array().into_iter().flatten() {
        let depth = one["depth"].as_u64().unwrap_or(1) as usize;
        let mut line = label(2, one["kind"].as_str().unwrap_or_default(), None);
        let name = format!(
            "{}{}",
            "  ".repeat(depth.saturating_sub(1)),
            one["name"].as_str().unwrap_or_default()
        );
        line.push(text(format!("{name:<24}")));
        if let Some(ms) = one["ms"].as_u64() {
            line.push(muted(format!("{ms:>5} ms")));
        }
        if let Some(source) = one["source"].as_str() {
            line.push(muted(format!("  {source}")));
        }
        if one["kind"] != "call"
            && let Some(rows) = one["rows"].as_u64()
        {
            line.push(muted(format!(
                "  {rows} {}",
                if rows == 1 { "row" } else { "rows" }
            )));
        }
        let outcome = one["outcome"].as_str().unwrap_or_default();
        if one["kind"] == "call" {
            let (symbol, token, word) = if outcome == "succeeded" {
                (Symbol::Success, Token::Success, "answered".to_string())
            } else {
                let (symbol, token, word) = ended(outcome, one["code"].as_str());
                (symbol, token, word)
            };
            line.push(text("  "));
            line.push(Bit::Symbol(symbol, token));
            line.push(Bit::Painted(token, word));
        } else if outcome != "succeeded" {
            let (_, token, word) = ended(outcome, one["code"].as_str());
            line.push(Bit::Painted(token, format!("  {word}")));
        }
        out.push(line);
        if full {
            let at = VALUE + 2 * depth.saturating_sub(1) + 2;
            for (n, input) in one["input"].as_array().into_iter().flatten().enumerate() {
                let mut line = if n == 0 {
                    label(at, "input", None)
                } else {
                    vec![text(" ".repeat(at + 8))]
                };
                line.push(text(input.as_str().unwrap_or_default()));
                out.push(line);
            }
            if let Some(output) = one["output"].as_str() {
                let mut line = label(at, "output", None);
                line.push(text(output));
                out.push(line);
            }
            statements(&mut out, one, at);
        }
    }
    for one in found["steps"].as_array().into_iter().flatten() {
        out.push(step_line(one));
    }
    let events: Vec<&str> = found["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !events.is_empty() {
        let mut line = label(2, "emitted", None);
        line.push(text(events.join(", ")));
        out.push(line);
    }
    out
}

/// Each statement a step sent, with placeholders, under it.
fn statements(out: &mut Vec<Line>, step: &Value, at: usize) {
    for one in step["statements"].as_array().into_iter().flatten() {
        let sql = one["sql"]
            .as_str()
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        out.push(vec![text(" ".repeat(at)), muted(sql)]);
        let params: Vec<String> = one["params"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(n, param)| format!("${} {}", n + 1, param.as_str().unwrap_or_default()))
            .collect();
        if !params.is_empty() {
            out.push(vec![text(" ".repeat(at)), muted(params.join("  "))]);
        }
    }
}

/// A step under its action: `step      2 sheets.put  live  answered`.
fn step_line(step: &Value) -> Line {
    let mut line = label(2, "step", None);
    line.push(text(format!(
        "{} {}",
        step["step"].as_u64().unwrap_or_default(),
        step["operation"].as_str().unwrap_or_default()
    )));
    if let Some(source) = step["source"].as_str()
        && step["state"] != "replayed"
    {
        line.push(muted(format!("  {source}")));
    }
    let (token, word) = match step["state"].as_str().unwrap_or_default() {
        "failed" => (
            Token::Failure,
            step["code"].as_str().unwrap_or("failed").to_string(),
        ),
        "in_doubt" => (Token::Warning, "in doubt".to_string()),
        "diverged" => (Token::Decision, "diverged".to_string()),
        "outcome_unknown" => (Token::Decision, "outcome unknown".to_string()),
        other => (Token::Muted, other.replace('_', " ")),
    };
    line.push(Bit::Painted(token, format!("  {word}")));
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(kind: Kind, name: &str, bare: &str) -> WatchCodeArgs {
        WatchCodeArgs {
            root: PathBuf::from("."),
            target: Target {
                kind,
                name: name.to_string(),
                bare: bare.to_string(),
                place: None,
            },
            failed: false,
            faulted: false,
            count: Some(1),
            timeout: None,
            full: false,
            json: true,
            choice: ColorChoice::Never,
            since_ms: 0,
            places: BTreeMap::new(),
        }
    }

    fn request() -> Value {
        json!({
            "kind": "request", "run": 1, "keptAtMs": 1, "requestId": "req_0b1e5f0a", "traceId": "0af76519",
            "route": "POST /bookings", "routePlace": "domains/shipping/routes/bookings.jadpo:4",
            "status": 200, "code": null, "ms": 9, "fault": null, "failure": null,
            "input": ["BookingRequest { postcode: \"N1 9GU\" }"],
            "emitted": ["shipping.CollectionBooked"],
            "calls": [{ "connection": "couriers", "operation": "pickups.create", "source": "generated", "ended": "answered", "step": 1 }],
            "steps": [{ "action": "book_collection", "step": 1, "operation": "couriers.pickups.create", "state": "answered", "code": null, "source": "generated" }],
            "spans": [
                { "kind": "action", "name": "book_collection", "place": "domains/shipping/actions/book_collection.jadpo:7",
                  "parent": null, "ms": 8, "rows": null, "ended": "value", "code": null, "statements": [],
                  "input": ["BookingRequest { postcode: \"N1 9GU\" }"], "output": "Booking { reference: \"B-1\" }" },
                { "kind": "call", "name": "couriers.pickups.create", "place": "domains/shipping/actions/book_collection.jadpo:9",
                  "parent": 0, "ms": 3, "rows": null, "ended": "value", "code": null, "statements": [],
                  "input": ["PickupRequest { postcode: \"N1 9GU\" }"], "output": "{\"reference\":\"B-1\"}" },
                { "kind": "write", "name": "Booking.create", "place": "domains/shipping/actions/book_collection.jadpo:12",
                  "parent": 0, "ms": 2, "rows": 1, "ended": "value", "code": null,
                  "statements": [{ "sql": "INSERT INTO \"booking\" (\"reference\") VALUES ($1)", "params": ["hmac-sha256:ab"], "rows": 1 }],
                  "input": ["\"B-1\""], "output": "Booking { reference: \"B-1\" }" }
            ]
        })
    }

    #[test]
    fn an_action_match_carries_its_values_steps_and_events() {
        let found = matched(
            &args(Kind::Action, "shipping.book_collection", "book_collection"),
            &request(),
        );
        assert_eq!(found.len(), 1);
        let found = &found[0];
        assert_eq!(found["outcome"], "succeeded");
        assert_eq!(found["input"][0], "BookingRequest { postcode: \"N1 9GU\" }");
        assert_eq!(found["inside"][0]["kind"], "call");
        assert_eq!(found["inside"][0]["source"], "generated");
        assert_eq!(found["inside"][1]["name"], "Booking.create");
        assert_eq!(found["steps"][0]["state"], "answered");
        assert_eq!(found["events"][0], "CollectionBooked");
        assert_eq!(found["requestId"], "req_0b1e5f0a");
    }

    #[test]
    fn a_call_is_watched_by_its_operation_and_failed_filters() {
        let mut watch = args(
            Kind::Call,
            "couriers.pickups.create",
            "couriers.pickups.create",
        );
        let found = matched(&watch, &request());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0]["kind"], "call");
        assert_eq!(found[0]["output"], "{\"reference\":\"B-1\"}");
        assert_eq!(found[0]["step"], 1);
        watch.failed = true;
        assert!(matched(&watch, &request()).is_empty());
    }

    #[test]
    fn a_domain_matches_its_route_whole_and_a_file_its_outermost_step() {
        let found = matched(&args(Kind::Domain, "shipping", "shipping"), &request());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0]["kind"], "route");
        assert_eq!(found[0]["inside"].as_array().map(Vec::len), Some(3));
        let found = matched(
            &args(
                Kind::File,
                "domains/shipping/actions/book_collection.jadpo",
                "",
            ),
            &request(),
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0]["kind"], "action");
    }

    #[test]
    fn a_match_on_screen_says_what_ran_and_how() {
        let found = matched(
            &args(Kind::Action, "shipping.book_collection", "book_collection"),
            &request(),
        );
        let screen = Screen::new().with(Block::Lines(lines(&found[0], false)));
        let shown = screen.render(&Style::new(jadpo_term::Mode::Plain));
        let expected = "action shipping.book_collection  succeeded  8 ms  req_0b1e
  at        domains/shipping/actions/book_collection.jadpo:7
  input     BookingRequest { postcode: \"N1 9GU\" }
  output    Booking { reference: \"B-1\" }
  call      couriers.pickups.create     3 ms  generated  answered
  write     Booking.create              2 ms  1 row
  step      1 couriers.pickups.create  generated  answered
  emitted   CollectionBooked
";
        assert_eq!(shown, expected, "{shown}");
    }
}
