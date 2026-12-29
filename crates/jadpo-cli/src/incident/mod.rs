//! `jadpo incident [file | -]` (area 17, "Production incidents after the
//! code has changed"; area 14, "`jadpo incident`"; area 18, "Production
//! builds"; chunk E0e): explains a production event from the log text it
//! sits in.
//!
//! It reads a file, standard input (`-`), or, with no argument in a
//! terminal, text pasted at a prompt; finds the deployable's
//! `operation.failed` and `failure.rejected` events inside whatever wraps
//! them ([`events`]); keeps one event a request; and puts requests that
//! ended at the same place in one block. Each block names where it
//! happened in the build that ran, rebuilt from the commit its stamp names
//! with the lines around it, and where that code is now, by its stable
//! identity ([`follow`]):
//!
//! ```text
//! ✗ fault  int_overflow in action price_line
//!   build     b_9a1f03c6d2e4 from 8d113e6, rebuilt and it matches
//!   then      domains/ordering/actions/price_line.jadpo:4
//!           3 │     let total = quantity * unit_pence
//!           4 │     return total * 100
//!             │     ^^^^^^^^^^^^^^^^^^ int_overflow
//!           5 │ }
//!   now       domains/ordering/actions/price_line.jadpo:6
//!             changed in 2 commits since 8d113e6
//!   path      POST /orders → place_order → price_line
//!   request   req_0b1e5c
//!
//! → jadpo test new --from-event event.json  captures it as a test
//! ```
//!
//! The text is production's, so it is untrusted: nothing in it is run or
//! followed, and only values of the form the runtime writes are kept.

pub mod events;
pub mod follow;
pub mod release;

use std::collections::BTreeMap;
use std::io::{IsTerminal as _, Read as _, Write as _};
use std::path::PathBuf;

use jadpo_diag::{Diagnostic, rule};
use jadpo_term::{Bit, Block, Screen, Symbol, Token};
use serde_json::{Value, json};

use crate::run::{Call, Reply, say};
use events::{Event, Frame, Kind, Place};
use follow::{At, Built, Now, Rebuilt, path_of, short};

/// The places a screen shows before `--full`.
const MOST_SHOWN: usize = 10;

/// The requests a block names before counting the rest.
const MOST_REQUESTS: usize = 3;

/// Where a field's value starts.
const VALUE: usize = 12;

fn arguments(message: String, reason: &str, next: &str) -> Diagnostic {
    Diagnostic::new(&rule::CLI_INCIDENT_ARGUMENTS, message)
        .reason(reason)
        .next(next)
}

/// Where the text came from.
enum Source {
    File(String),
    Stdin,
    Prompt,
}

/// `jadpo incident [file | -]`.
pub fn incident(call: &Call) -> Reply {
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return crate::fmt::project_needed("incident");
    };
    let source = match call.arguments.as_slice() {
        [] if call.environment.stdin_terminal => Source::Prompt,
        [] => {
            return Reply::failed(arguments(
                "`jadpo incident` takes a file, or `-` for standard input".to_string(),
                "With no argument it asks for the log text at a prompt, which needs a terminal.",
                "Save the log text to a file and run `jadpo incident <file>`, or pipe it to `jadpo incident -`",
            ));
        }
        [dash] if dash == "-" => Source::Stdin,
        [file] => Source::File(file.clone()),
        _ => {
            return Reply::failed(arguments(
                "`jadpo incident` takes one file".to_string(),
                "It explains the events in one log text: a file, standard input (`-`), or text given at its prompt.",
                "Run `jadpo incident <file>`, `jadpo incident -`, or `jadpo incident` and paste the log text",
            ));
        }
    };
    let text = match read(&cwd, &source) {
        Ok(text) => text,
        Err(diagnostic) => return Reply::failed(*diagnostic),
    };
    let found = events::find(&text);
    if found.is_empty() {
        let from = match &source {
            Source::File(file) => format!("`{}`", clean(file)),
            Source::Stdin => "Standard input".to_string(),
            Source::Prompt => "The text given at the prompt".to_string(),
        };
        return Reply::failed(
            Diagnostic::new(
                &rule::CLI_INCIDENT_INVALID,
                format!("{from} holds no event `jadpo incident` explains"),
            )
            .reason(
                "It explains a deployable's `operation.failed` and `failure.rejected` events: JSON objects, one a line or inside a platform's record, carrying the build stamp and `.jadpo` frames.",
            )
            .next("Copy the event's line from the production log, with its `\"event\"` field, and run this again"),
        );
    }
    let groups = grouped(found);
    let full = call.flag("--full");
    // Only the places shown are explained, so text made to hold
    // thousands of them costs no more than ten.
    let shown = if full {
        groups.len()
    } else {
        groups.len().min(MOST_SHOWN)
    };
    // Each build is rebuilt once, holding every path its shown events
    // carry, so each is decoded against the build that recorded it.
    let build_key = |event: &Event| {
        format!(
            "{}|{}|{}|{}",
            event.build.as_deref().unwrap_or_default(),
            event.commit.as_deref().unwrap_or_default(),
            event.modified.unwrap_or(false),
            event.compiler.as_deref().unwrap_or_default()
        )
    };
    let mut wanted: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for group in &groups[..shown] {
        let event = &group.event;
        if let (Some(build), Some(number)) = (&event.build, &event.path) {
            let paths = wanted.entry(build_key(event)).or_default();
            let path = (build.clone(), number.clone());
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    let attest = crate::attestation::Sigstore::JADPO;
    let mut releases = release::Releases::new(
        &call.environment,
        &crate::releases::Https,
        &attest,
        crate::toolchain::HOST,
    );
    let mut fetch = |version: &str| releases.get(version);
    let mut builds: BTreeMap<String, (Rebuilt, Option<Built>)> = BTreeMap::new();
    let mut now: Option<Vec<follow::Node>> = None;
    let mut explained = Vec::new();
    for group in &groups[..shown] {
        let event = &group.event;
        let key = build_key(event);
        let (rebuilt, built) = builds
            .entry(key.clone())
            .or_insert_with(|| {
                say("Rebuilding");
                let paths = wanted.get(&key).map_or(&[][..], Vec::as_slice);
                follow::rebuild(&root, event, paths, &mut fetch, &call.environment)
            })
            .clone();
        let followed = match (event.place(), &built) {
            (Some(place), Some(built)) => {
                let now = now.get_or_insert_with(|| today(call, &root));
                follow::follow(&root, built, now, place)
            }
            (Some(_), None) => Now::Unknown(unfollowed(&rebuilt, event)),
            (None, _) => Now::Unknown("the event names no `.jadpo` frame".to_string()),
        };
        let then = match (event.place(), &built) {
            (Some(place), Some(built)) => around(
                &crate::before::file_at(&root, &built.commit, &place.file),
                place,
            ),
            _ => Vec::new(),
        };
        let path = drawn(&root, event, &rebuilt, built.as_ref());
        explained.push(Explained {
            group,
            rebuilt,
            compiler: built.map(|built| built.compiler),
            then,
            now: followed,
            path,
        });
    }
    let mut screen = Screen::new();
    let left = groups.len() - shown;
    for (at, one) in explained.iter().enumerate() {
        let mut lines = one.lines(full);
        if at + 1 == shown && left > 0 {
            lines.push(Vec::new());
            lines.push(vec![Bit::Painted(
                Token::Muted,
                format!(
                    "{left} more {} not shown: --full lists them",
                    if left == 1 { "place" } else { "places" }
                ),
            )]);
        }
        screen.push(Block::Lines(lines));
    }
    let (command, reason) = match &source {
        Source::File(file) => (
            format!("jadpo test new --from-event {}", clean(file)),
            "captures it as a test",
        ),
        _ => (
            "jadpo test new --from-event <file>".to_string(),
            "captures it, saved to a file, as a test",
        ),
    };
    if explained.iter().any(|one| one.group.event.route.is_some()) {
        screen.push(Block::hint(command, reason));
    }
    let data = json!({
        "incidents": explained.iter().map(Explained::json).collect::<Vec<_>>(),
        "notShown": left,
    });
    Reply::screen(screen, crate::telemetry::to_json(&data))
}

/// The text from `source`, at most [`events::MAX_INPUT`] bytes of it.
fn read(cwd: &std::path::Path, source: &Source) -> Result<String, Box<Diagnostic>> {
    let mut bytes = Vec::new();
    let limit = events::MAX_INPUT as u64;
    match source {
        Source::File(file) => {
            let opened = std::fs::File::open(cwd.join(file)).and_then(|opened| {
                opened.take(limit).read_to_end(&mut bytes)?;
                Ok(())
            });
            if let Err(error) = opened {
                return Err(Box::new(arguments(
                    format!("`{}` can't be read", clean(file)),
                    &format!("Reading it failed: {error}."),
                    "Give the file the log text was saved to, such as `jadpo incident event.json`",
                )));
            }
        }
        Source::Stdin | Source::Prompt => {
            if matches!(source, Source::Prompt) {
                let mut err = std::io::stderr();
                let symbol = if std::io::stderr().is_terminal() {
                    "?"
                } else {
                    ""
                };
                let _ = writeln!(
                    err,
                    "{symbol} Paste the log text  then ctrl-d on a line of its own"
                );
                let _ = err.flush();
            }
            if let Err(error) = std::io::stdin().take(limit).read_to_end(&mut bytes) {
                return Err(Box::new(arguments(
                    "Standard input can't be read".to_string(),
                    &format!("Reading it failed: {error}."),
                    "Save the log text to a file and run `jadpo incident <file>`",
                )));
            }
        }
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Why the event's line can't be followed when its build couldn't be
/// made.
fn unfollowed(rebuilt: &Rebuilt, event: &Event) -> String {
    let commit = event.commit.as_deref().map(short).unwrap_or_default();
    match rebuilt {
        Rebuilt::ModifiedTree => {
            "it was built from a modified tree, which only that tree explains".to_string()
        }
        Rebuilt::NoCommit => "it was built where git didn't track the project".to_string(),
        Rebuilt::CommitMissing => format!("this repository doesn't hold {commit}"),
        Rebuilt::NoBuild => "the event names no build".to_string(),
        _ => "its build couldn't be made".to_string(),
    }
}

/// The event's path, drawn against its build as `jadpo path` draws it,
/// each line's source as the build's commit held it; or why it isn't.
fn drawn(root: &std::path::Path, event: &Event, rebuilt: &Rebuilt, built: Option<&Built>) -> Path {
    let Some(number) = &event.path else {
        return Path::None;
    };
    let (Some(build), Some(built), Rebuilt::Matches) = (&event.build, built, rebuilt) else {
        let why = match rebuilt {
            Rebuilt::Differs => "its commit rebuilds to another id",
            _ => "its build couldn't be rebuilt",
        };
        return Path::NotDrawn(number.clone(), why.to_string());
    };
    let Some(data) = built.paths.get(&path_of(build, number)) else {
        return Path::NotDrawn(
            number.clone(),
            "it couldn't be decoded against its build".to_string(),
        );
    };
    if let Some(why) = data.get("unread").and_then(Value::as_str) {
        return Path::NotDrawn(number.clone(), clause(why));
    }
    let commit = built.commit.clone();
    let mut sources = crate::path::Sources::new(move |file: &str| {
        if !events::is_file(file) {
            return None;
        }
        crate::before::file_at(root, &commit, file)
    });
    match crate::path::drawing(data, &mut sources, 4) {
        Some(drawing) => Path::Drawn {
            number: number.clone(),
            route: clean(&drawing.route),
            key: clean(&drawing.key),
            lines: drawing
                .lines
                .into_iter()
                .map(|line| line.into_iter().map(cleaned).collect())
                .collect(),
            data: data.clone(),
        },
        None => Path::NotDrawn(
            number.clone(),
            "its build's release gave a drawing this one can't read".to_string(),
        ),
    }
}

/// A sentence as a clause: `It is past every path.` as `it is past every
/// path`, cleaned.
fn clause(sentence: &str) -> String {
    let text = clean(sentence.trim().trim_end_matches('.'));
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => text,
    }
}

/// A bit of a drawing with its text cleaned, since a release other than
/// this one may have given it.
fn cleaned(bit: Bit) -> Bit {
    match bit {
        Bit::Text(text) => Bit::Text(clean(&text)),
        Bit::Painted(token, text) => Bit::Painted(token, clean(&text)),
        Bit::Fit(token, text) => Bit::Fit(token, clean(&text)),
        Bit::Bold(text) => Bit::Bold(clean(&text)),
        other => other,
    }
}

/// Today's declarations, from the project as it is.
fn today(call: &Call, root: &std::path::Path) -> Vec<follow::Node> {
    match crate::check::checked_before(call, root, crate::check::JudgedOn::Commit) {
        Ok(checked) => {
            let graph = jadpo_check::graph::graph(&checked.loaded.db, checked.loaded.project);
            follow::nodes(graph.as_ref())
        }
        Err(_) => Vec::new(),
    }
}

/// The line `place` names and one either side, from the file `text` as
/// its build held it.
fn around(text: &Option<String>, place: &Place) -> Vec<(u32, String)> {
    let Some(text) = text else {
        return Vec::new();
    };
    let first = place.line.saturating_sub(1).max(1);
    let last = place.line + 1;
    follow::lines_of(text, (first, last))
        .into_iter()
        .enumerate()
        .map(|(at, line)| (first + at as u32, line))
        .collect()
}

// --- grouping -----------------------------------------------------------------

/// Requests that ended the same way at the same place, in one build.
struct Group {
    /// The first of them.
    event: Event,
    requests: Vec<String>,
    /// How many requests, with or without an id.
    count: usize,
}

/// One event a request, its fault before its failure, then the requests
/// that ended alike grouped, in the order they first came.
fn grouped(found: Vec<Event>) -> Vec<Group> {
    let mut by_request: Vec<Event> = Vec::new();
    for event in found {
        match event.request.as_ref().and_then(|id| {
            by_request
                .iter()
                .position(|kept| kept.request.as_ref() == Some(id))
        }) {
            Some(at) if event.kind == Kind::Fault && by_request[at].kind == Kind::Failure => {
                by_request[at] = event;
            }
            Some(_) => {}
            None => by_request.push(event),
        }
    }
    let mut groups: Vec<Group> = Vec::new();
    for event in by_request {
        let same = |kept: &Event| {
            kept.kind == event.kind
                && kept.code == event.code
                && kept.place() == event.place()
                && kept.route == event.route
                && kept.page == event.page
                && kept.build == event.build
                && kept.commit == event.commit
        };
        match groups.iter_mut().find(|group| same(&group.event)) {
            Some(group) => {
                group.count += 1;
                group.requests.extend(event.request);
            }
            None => groups.push(Group {
                requests: event.request.iter().cloned().collect(),
                event,
                count: 1,
            }),
        }
    }
    groups
}

// --- the screen ---------------------------------------------------------------

struct Explained<'g> {
    group: &'g Group,
    rebuilt: Rebuilt,
    /// The version of Jadpo the build was rebuilt with, when it was.
    compiler: Option<String>,
    /// The lines around the event's line, as its build held them.
    then: Vec<(u32, String)>,
    now: Now,
    path: Path,
}

/// The event's path number, decoded.
enum Path {
    /// The event carries no path.
    None,
    /// Drawn as `jadpo path` draws it: the route, the number and key,
    /// and the lines, with what `jadpo path --json` gives.
    Drawn {
        number: String,
        route: String,
        key: String,
        lines: Vec<Vec<Bit>>,
        data: Value,
    },
    /// Not drawn, and why.
    NotDrawn(String, String),
}

/// Text from the event or a file, with nothing that moves a terminal:
/// every control character shown as `�`.
pub(crate) fn clean(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c == '\t' {
                ' '
            } else if c.is_control() {
                '\u{fffd}'
            } else {
                c
            }
        })
        .collect()
}

fn field(label: &str, value: Vec<Bit>) -> Vec<Bit> {
    let mut line = vec![
        Bit::Text("  ".to_string()),
        Bit::Painted(Token::Muted, format!("{label:<width$}", width = VALUE - 2)),
    ];
    line.extend(value);
    line
}

/// A line under a field's value.
fn more(value: Vec<Bit>) -> Vec<Bit> {
    let mut line = vec![Bit::Text(" ".repeat(VALUE))];
    line.extend(value);
    line
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl Explained<'_> {
    fn event(&self) -> &Event {
        &self.group.event
    }

    fn subject(&self) -> String {
        let event = self.event();
        match (event.place(), event.route.as_ref().or(event.page.as_ref())) {
            (Some(place), _) => format!("{} in {}", event.code, place.label),
            (None, Some(route)) => format!("{} in {route}", event.code),
            (None, None) => event.code.clone(),
        }
    }

    /// The callables it went through, outermost first, by name: `POST
    /// /orders → place_order → price_line`.
    fn path(&self) -> Vec<String> {
        let event = self.event();
        let named = |label: &str| {
            label
                .split_once(' ')
                .map_or(label, |(_, name)| name)
                .to_string()
        };
        let mut path: Vec<String> = match event.kind {
            Kind::Fault => event
                .stack
                .iter()
                .rev()
                .filter_map(|frame| match frame {
                    Frame::Place(place) => Some(named(&place.label)),
                    Frame::More(_) => Some("…".to_string()),
                    Frame::Runtime(_) => None,
                })
                .collect(),
            Kind::Failure => event.trace.iter().rev().map(|label| named(label)).collect(),
        };
        if let Some(route) = &event.route
            && path.first() != Some(route)
        {
            path.insert(0, route.clone());
        }
        if let Some(page) = &event.page {
            path.insert(0, page.clone());
        }
        path.dedup();
        path
    }

    fn lines(&self, full: bool) -> Vec<Vec<Bit>> {
        let event = self.event();
        let (word, token) = match event.kind {
            Kind::Fault => ("fault", Token::Failure),
            Kind::Failure => ("failed", Token::Failure),
        };
        let mut lines = vec![vec![
            Bit::Symbol(Symbol::Failure, token),
            Bit::Painted(token, word.to_string()),
            Bit::Text("  ".to_string()),
            Bit::Bold(self.subject()),
        ]];
        if let Some(component) = event.runtime() {
            lines.push(field(
                "runtime",
                vec![Bit::Text(format!(
                    "{component}, in Jadpo's own code rather than your app's"
                ))],
            ));
        }
        if let Some(connection) = &event.connection {
            lines.push(field("connection", vec![Bit::Text(connection.clone())]));
        }
        lines.extend(self.build_lines());
        if let Some(place) = event.place() {
            lines.push(field(
                "then",
                vec![Bit::Text(format!("{}:{}", place.file, place.line))],
            ));
            lines.extend(self.frame_lines(place));
            lines.extend(self.now_lines());
        }
        match &self.path {
            Path::Drawn {
                number,
                route,
                key,
                lines: drawn,
                ..
            } => {
                let mut bits = Vec::new();
                if !route.is_empty() {
                    bits.push(Bit::Text(route.clone()));
                    bits.push(Bit::Text("  ".to_string()));
                }
                bits.push(Bit::Painted(Token::Muted, format!("path {number} · {key}")));
                lines.push(field("path", bits));
                lines.extend(drawn.iter().cloned());
            }
            Path::None | Path::NotDrawn(..) => {
                let path = self.path();
                if !path.is_empty() {
                    let mut bits = Vec::new();
                    for (at, step) in path.iter().enumerate() {
                        if at > 0 {
                            bits.push(Bit::Painted(Token::Muted, " → ".to_string()));
                        }
                        bits.push(Bit::Text(step.clone()));
                    }
                    lines.push(field("path", bits));
                }
                if let Path::NotDrawn(number, why) = &self.path {
                    let said = format!("path {number} isn't drawn: {why}");
                    lines.push(if path.is_empty() {
                        field("path", vec![Bit::Fit(Some(Token::Muted), said)])
                    } else {
                        more(vec![Bit::Fit(Some(Token::Muted), said)])
                    });
                }
            }
        }
        let group = self.group;
        if group.count > 0 {
            let shown: Vec<&String> = if full {
                group.requests.iter().collect()
            } else {
                group.requests.iter().take(MOST_REQUESTS).collect()
            };
            let mut text = shown
                .iter()
                .map(|id| id.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let rest = group.count - shown.len();
            if group.requests.is_empty() {
                text = format!(
                    "{}, none with an id",
                    plural(group.count, "request", "requests")
                );
            } else if rest > 0 {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(&format!(
                    "and {}",
                    plural(rest, "more request", "more requests")
                ));
            }
            let label = if group.count == 1 {
                "request"
            } else {
                "requests"
            };
            lines.push(field(label, vec![Bit::Fit(None, text)]));
        }
        lines
    }

    fn build_lines(&self) -> Vec<Vec<Bit>> {
        let event = self.event();
        let Some(build) = &event.build else {
            return Vec::new();
        };
        let commit = event.commit.as_deref().map(short);
        let from = match (commit, &self.rebuilt) {
            (Some(commit), Rebuilt::ModifiedTree) => {
                format!("{build} from a modified tree at {commit}")
            }
            (Some(commit), _) => format!("{build} from {commit}"),
            (None, _) => build.clone(),
        };
        // Rebuilt with the release that made it, when that isn't this one.
        let with = match &self.compiler {
            Some(compiler) if compiler != crate::help::VERSION => {
                format!(" with jadpo {compiler}")
            }
            _ => String::new(),
        };
        let said = match &self.rebuilt {
            Rebuilt::Matches => {
                return vec![field(
                    "build",
                    vec![Bit::Text(format!("{from}, rebuilt{with} and it matches"))],
                )];
            }
            Rebuilt::Differs => (
                Token::Warning,
                format!(
                    "rebuilt{with} from the commit to another id, so what ran isn't its source as it is here"
                ),
            ),
            Rebuilt::OtherCompiler(version, why) => {
                return vec![
                    field("build", vec![Bit::Text(from)]),
                    more(vec![Bit::Painted(
                        Token::Muted,
                        format!(
                            "built by jadpo {version}, not this {}, so its id can't be checked",
                            crate::help::VERSION
                        ),
                    )]),
                    more(vec![Bit::Fit(
                        Some(Token::Muted),
                        format!("jadpo {version} couldn't be fetched: {}", clean(why)),
                    )]),
                ];
            }
            Rebuilt::ModifiedTree => (
                Token::Muted,
                "only that tree explains it, so it isn't rebuilt".to_string(),
            ),
            Rebuilt::NoCommit => (
                Token::Muted,
                "built where git didn't track the project, so it can't be rebuilt".to_string(),
            ),
            Rebuilt::CommitMissing => (
                Token::Warning,
                "this repository doesn't hold the commit: run `git fetch`, then this again"
                    .to_string(),
            ),
            Rebuilt::NoBuild => return Vec::new(),
        };
        vec![
            field("build", vec![Bit::Text(from)]),
            more(vec![Bit::Painted(said.0, said.1)]),
        ]
    }

    /// The lines around the event's, as its build held them, the line
    /// itself underlined with the classification.
    fn frame_lines(&self, place: &Place) -> Vec<Vec<Bit>> {
        let mut lines = Vec::new();
        for (number, text) in &self.then {
            let text = clean(text);
            lines.push(vec![
                Bit::Painted(
                    Token::Muted,
                    format!("{number:>width$} ", width = VALUE - 2),
                ),
                Bit::Gutter,
                Bit::Fit(None, format!(" {text}")),
            ]);
            if *number == place.line {
                let indent = text.len() - text.trim_start().len();
                let length = text.trim().chars().count().clamp(1, 60);
                lines.push(vec![
                    Bit::Text(" ".repeat(VALUE - 1)),
                    Bit::Gutter,
                    Bit::Text(" ".repeat(indent + 1)),
                    Bit::Painted(
                        Token::Failure,
                        format!("{} {}", "^".repeat(length), self.event().code),
                    ),
                ]);
            }
        }
        lines
    }

    fn now_lines(&self) -> Vec<Vec<Bit>> {
        let since = self
            .event()
            .commit
            .as_deref()
            .map(|commit| format!(" since {}", short(commit)))
            .unwrap_or_default();
        let place = |at: &At| Bit::Text(format!("{}:{}", at.file, at.line));
        let also = |at: &At| {
            let mut said = Vec::new();
            if let Some(name) = &at.renamed_from {
                said.push(format!("renamed from `{name}`"));
            }
            if let Some(file) = &at.moved_from {
                said.push(format!("moved from {file}"));
            }
            said
        };
        match &self.now {
            Now::Unchanged(at) => {
                let mut lines = vec![
                    field("now", vec![place(at)]),
                    more(vec![Bit::Painted(
                        Token::Muted,
                        format!("unchanged{since}"),
                    )]),
                ];
                for also in also(at) {
                    lines.push(more(vec![Bit::Painted(Token::Muted, also)]));
                }
                lines
            }
            Now::Changed {
                at,
                followed,
                commits,
                uncommitted,
            } => {
                let mut when = match (commits, uncommitted) {
                    (Some(0), true) => " in the working tree, not yet committed".to_string(),
                    (Some(n), _) if *n > 0 => {
                        format!(" in {}{since}", plural(*n, "commit", "commits"))
                    }
                    _ => since.clone(),
                };
                if *uncommitted && commits.is_some_and(|n| n > 0) {
                    when.push_str(", and in the working tree");
                }
                let said = vec![
                    Bit::Painted(Token::Warning, "changed".to_string()),
                    Bit::Text(when),
                ];
                let mut lines = vec![field("now", vec![place(at)]), more(said)];
                for also in also(at) {
                    lines.push(more(vec![Bit::Painted(Token::Muted, also)]));
                }
                if !followed {
                    lines.push(more(vec![Bit::Painted(
                        Token::Muted,
                        "the line itself changed, so this is its declaration's first line"
                            .to_string(),
                    )]));
                }
                lines
            }
            Now::Split { at, into } => vec![
                field("now", vec![place(at)]),
                more(vec![
                    Bit::Painted(Token::Warning, "split".to_string()),
                    Bit::Text(format!("{since}: the line is now in {into}")),
                ]),
            ],
            Now::Removed => vec![field(
                "now",
                vec![
                    Bit::Painted(Token::Failure, "removed".to_string()),
                    Bit::Text(format!("{since}: nothing has its identity now")),
                ],
            )],
            Now::Unknown(why) => vec![field(
                "now",
                vec![Bit::Painted(
                    Token::Muted,
                    format!("can't be followed: {}", clean(why)),
                )],
            )],
        }
    }

    fn json(&self) -> Value {
        let event = self.event();
        let at = |at: &At| {
            json!({
                "file": at.file,
                "line": at.line,
                "renamedFrom": at.renamed_from,
                "movedFrom": at.moved_from,
            })
        };
        let mut now = match &self.now {
            Now::Unchanged(place) => at(place),
            Now::Changed {
                at: place,
                followed,
                commits,
                uncommitted,
            } => {
                let mut out = at(place);
                out["followed"] = json!(followed);
                out["commits"] = json!(commits);
                out["uncommitted"] = json!(uncommitted);
                out
            }
            Now::Split { at: place, into } => {
                let mut out = at(place);
                out["into"] = json!(into);
                out
            }
            Now::Removed => json!({}),
            Now::Unknown(why) => json!({ "why": why }),
        };
        now["state"] = json!(self.now.word());
        json!({
            "event": event.kind.event(),
            "code": event.code,
            "in": event.place().map(|place| place.label.clone()),
            "runtime": event.runtime(),
            "route": event.route,
            "page": event.page,
            "requests": self.group.requests,
            "count": self.group.count,
            "build": {
                "id": event.build,
                "commit": event.commit,
                "modified": event.modified,
                "compiler": event.compiler,
                "deployable": event.deployable,
                "target": event.target,
                "rebuilt": self.rebuilt.word(),
                "rebuiltWith": self.compiler,
                "unfetched": match &self.rebuilt {
                    Rebuilt::OtherCompiler(_, why) => Some(why),
                    _ => None,
                },
            },
            "then": event.place().map(|place| json!({
                "file": place.file,
                "line": place.line,
                "source": self.then.iter().map(|(n, text)| json!([n, text])).collect::<Vec<_>>(),
            })),
            "now": now,
            "path": self.path(),
            "pathNumber": event.path,
            "pathKey": event.path_key,
            "drawn": match &self.path {
                Path::Drawn { data, .. } => Some(data),
                _ => None,
            },
            "notDrawn": match &self.path {
                Path::NotDrawn(_, why) => Some(why),
                _ => None,
            },
        })
    }
}
