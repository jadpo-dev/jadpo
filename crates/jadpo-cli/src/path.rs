//! `jadpo path <build> <path>` (area 16, "Path IDs"; chunk E1): draws the
//! way a request went from its path's number alone.
//!
//! A request's telemetry carries `jadpo.build` and `jadpo.path`, and its
//! failure's and fault's events `path` beside the build. The command checks
//! the project, finds the build among its deployables' (`dev` is what
//! `jadpo dev` runs), makes that build's manifest as the manifest protocol
//! sends it, reads the control flow back from that JSON, so it decodes
//! exactly what a monitoring product would, and draws the number against
//! it: the route, each frame its action entered, each choice and the way
//! it went with the line it took, each loop's ways, each query and write
//! on the way, and where the frame returned or stopped.
//!
//! ```text
//! POST /lobby  path 86 · pk_3df0b27971c13a61 · build dev
//!   route     domains/lobby/routes/lobby.jadpo:9
//!   action    welcome_guest           domains/lobby/actions/welcome_guest.jadpo:13
//!     if        :14  if (guest.name == "Nemo") {
//!     stopped   :15  reject NoGuest
//! ```
//!
//! A number no request of the build took is `cli.path_arguments`, saying
//! why, and so is a build this source isn't.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use jadpo_diag::{Decider, Diagnostic, rule};
use jadpo_graph::flow::{self, Drawn, DrawnFrame, Went};
use jadpo_graph::manifest::{Build, ControlFlow, build_manifest};
use jadpo_std::path_ids::{Number, Unread};
use jadpo_term::{Bit, Block, Screen, Token};
use serde_json::{Value, json};

use crate::check::{Checked, JudgedOn, checked_before, reported};
use crate::fmt::project_needed;
use crate::help::VERSION;
use crate::run::{Call, Reply, say};
use crate::stamp;

/// The build `jadpo dev` runs, which its telemetry names.
pub const DEV: &str = "dev";

/// Where a line's value starts.
const VALUE: usize = 12;

fn arguments(message: String, reason: String, next: String) -> Diagnostic {
    Diagnostic::new(&rule::CLI_PATH_ARGUMENTS, message)
        .reason(reason)
        .next_for(next, Decider::Agent)
}

/// `jadpo path <build> <path>`.
pub fn path(call: &Call) -> Reply {
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return project_needed("path");
    };
    let [build, number] = call.arguments.as_slice() else {
        return Reply::failed(arguments(
            "`jadpo path` takes a build and a path".to_string(),
            "A request's telemetry carries the build it ran as `jadpo.build` and its path as `jadpo.path`, and `jadpo dev`'s build is `dev`.".to_string(),
            "Run `jadpo path <build> <path>` with the two a request carries".to_string(),
        ));
    };
    let Some(parsed) = Number::parse(number) else {
        return Reply::failed(arguments(
            format!("`{number}` isn't a path"),
            "A path is a whole number, written in decimal, as `jadpo.path` carries it.".to_string(),
            format!("Give the path a request carries, `jadpo path {build} <path>`"),
        ));
    };
    let started = std::time::Instant::now();
    say("Checking");
    let checked = match checked_before(call, &root, JudgedOn::Commit) {
        Ok(checked) => checked,
        Err(reply) => return *reply,
    };
    if !checked.diagnostics.is_empty() {
        return reported(
            &cwd,
            checked,
            started.elapsed(),
            "path not drawn",
            call.flag("--full"),
        );
    }
    let Checked { loaded, .. } = checked;
    let db = &loaded.db;
    let project = loaded.project;
    let graph = jadpo_check::graph::graph(db, project);
    let manifest = match manifest_of(db, project, graph, &root, build) {
        Ok(manifest) => manifest,
        Err(diagnostic) => return Reply::failed(*diagnostic),
    };
    // Read back from the JSON the protocol sends, as a product reads it.
    let text = manifest.to_text();
    let read = jadpo_graph::json::parse(&text)
        .ok()
        .and_then(|value| ControlFlow::read(&value).map(|flow| (value, flow)));
    let Some((value, control)) = read else {
        return Reply::failed(arguments(
            format!("`{build}`'s manifest couldn't be read back"),
            "Its control flow isn't the manifest protocol's. This is Jadpo's own mistake."
                .to_string(),
            "Report it with the project that shows it".to_string(),
        ));
    };
    let routes: Vec<(String, Option<String>)> = control
        .routes
        .iter()
        .map(|route| (route.id.clone(), route.runs.clone()))
        .collect();
    let decoded = match flow::read(&parsed, &routes, &control) {
        Ok(decoded) => decoded,
        Err(unread) => {
            let reason = match unread {
                Unread::Route => format!(
                    "It names a route `{build}` doesn't have: the build has {}.",
                    plural(control.routes.len(), "route", "routes")
                ),
                Unread::Callable => format!(
                    "It names a frame of a callable `{build}` doesn't hold, so it was recorded by another build."
                ),
                Unread::TooLarge => format!(
                    "It is past every path through `{build}`, so it was recorded by another build."
                ),
            };
            return Reply::failed(arguments(
                format!("`{number}` isn't a path of `{build}`"),
                reason,
                "Give the build and path one request carries, as `jadpo.build` and `jadpo.path`"
                    .to_string(),
            ));
        }
    };
    let nodes = Nodes::of(&value);
    let route = control.routes.get(decoded.route as usize);
    let drawn = decoded
        .root
        .as_ref()
        .map(|frame| flow::draw(frame, &control));
    let mut sources = Sources::new(&root);
    let mut lines = Vec::new();
    let label_of = route.map_or("", |route| {
        route.id.strip_prefix("route ").unwrap_or(&route.id)
    });
    lines.push(vec![
        Bit::Bold(label_of.to_string()),
        Bit::Painted(
            Token::Muted,
            format!("  path {number} · {} · build {build}", decoded.key),
        ),
    ]);
    if let Some(route) = route {
        let mut line = label(2, "route", None);
        line.push(Bit::Text(format!("{}:{}", route.file, route.line)));
        lines.push(line);
    }
    match &drawn {
        Some(frame) => frame_lines(frame, 2, &nodes, &mut sources, &mut lines),
        None => {
            let mut line = label(2, "ran", None);
            line.push(Bit::Text(
                match route.and_then(|route| route.runs.as_ref()) {
                    Some(_) => "nothing: the request stopped before its action".to_string(),
                    None => "the runtime's own answer".to_string(),
                },
            ));
            lines.push(line);
        }
    }
    let data = json!({
        "build": build,
        "path": number,
        "key": decoded.key,
        "route": route.map(|route| json!({
            "id": route.id,
            "file": route.file,
            "line": route.line,
        })),
        "frame": drawn.as_ref().map(|frame| frame_json(frame, &nodes)),
    });
    Reply::screen(
        Screen::new().with(Block::Lines(lines)),
        crate::telemetry::to_json(&data),
    )
}

/// The manifest of `build`, as the protocol sends it: `dev`'s is the
/// whole project's, as `jadpo dev` runs it, and any other is one of the
/// deployables' as this source builds them.
fn manifest_of(
    db: &dyn jadpo_db::Db,
    project: jadpo_db::Project,
    graph: &jadpo_graph::Graph,
    root: &Path,
    build: &str,
) -> Result<jadpo_graph::json::Value, Box<Diagnostic>> {
    if build == DEV {
        let plan = jadpo_plan::Plan::build(db, project);
        let reached = plan
            .callables()
            .iter()
            .map(|callable| callable.key.clone())
            .collect();
        return Ok(build_manifest(
            graph,
            &Build {
                deployable: DEV,
                target: DEV,
                build: DEV,
                compiler: VERSION,
            },
            &reached,
            &[],
            &plan.control_flow(),
        ));
    }
    let lock = std::fs::read(root.join(jadpo_db::LOCK)).unwrap_or_default();
    let stores = stamp::stores(db, project);
    let declared = jadpo_check::deployables::deployables(db, project);
    let mut builds = Vec::new();
    for deployable in &declared.list {
        let Ok(program) = stamp::program(db, project, deployable, VERSION, &lock, &stores) else {
            continue;
        };
        if program.build == build {
            return Ok(crate::manifest::protocol_manifest(
                db, project, graph, deployable, &program,
            ));
        }
        builds.push(format!("`{}` as `{}`", deployable.name, program.build));
    }
    let builds = if builds.is_empty() {
        String::new()
    } else {
        format!(" This source builds {}.", builds.join(", "))
    };
    Err(Box::new(arguments(
        format!("`{build}` isn't a build of this source"),
        format!(
            "A path is read against the build that recorded it, and `{DEV}` is `jadpo dev`'s.{builds}"
        ),
        format!("Check out the commit `{build}` was built from, then run this again"),
    )))
}

/// What the manifest says of each node a frame names.
struct Nodes(BTreeMap<String, (String, String, String, u32)>);

impl Nodes {
    fn of(manifest: &jadpo_graph::json::Value) -> Nodes {
        let mut out = BTreeMap::new();
        for node in manifest
            .get("nodes")
            .and_then(jadpo_graph::json::Value::as_array)
            .unwrap_or(&[])
        {
            let text = |name: &str| {
                node.get(name)
                    .and_then(jadpo_graph::json::Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            let line = match node
                .get("lines")
                .and_then(jadpo_graph::json::Value::as_array)
                .and_then(<[_]>::first)
            {
                Some(jadpo_graph::json::Value::Int(line)) => u32::try_from(*line).unwrap_or(0),
                _ => 0,
            };
            out.insert(text("id"), (text("kind"), text("name"), text("file"), line));
        }
        Nodes(out)
    }

    /// Its kind, name, file and first line.
    fn get(&self, key: &str) -> (String, String, String, u32) {
        self.0.get(key).cloned().unwrap_or_else(|| {
            let (kind, name) = key.split_once(' ').unwrap_or(("call", key));
            (kind.to_string(), name.to_string(), String::new(), 0)
        })
    }
}

/// The source files lines are shown from, read once each.
struct Sources {
    root: PathBuf,
    files: BTreeMap<String, Vec<String>>,
}

impl Sources {
    fn new(root: &Path) -> Sources {
        Sources {
            root: root.to_path_buf(),
            files: BTreeMap::new(),
        }
    }

    /// Line `line` of `file`, trimmed: empty when it can't be read.
    fn line(&mut self, file: &str, line: u32) -> String {
        let root = &self.root;
        let lines = self.files.entry(file.to_string()).or_insert_with(|| {
            std::fs::read_to_string(root.join(file))
                .map(|text| text.lines().map(str::to_string).collect())
                .unwrap_or_default()
        });
        lines
            .get((line as usize).saturating_sub(1))
            .map(|text| text.trim().to_string())
            .unwrap_or_default()
    }
}

/// A label at `indent`, padded to its value column: column 12 at the
/// top, and ten past the label's own column deeper in, so each frame's
/// lines line up with each other.
fn label(indent: usize, word: &str, token: Option<Token>) -> Vec<Bit> {
    let column = VALUE.max(indent + 10);
    let pad = column.saturating_sub(indent + word.chars().count()).max(2);
    let word = Bit::Painted(token.unwrap_or(Token::Muted), word.to_string());
    vec![
        Bit::Text(" ".repeat(indent)),
        word,
        Bit::Text(" ".repeat(pad)),
    ]
}

fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

/// A frame's lines: its callable, then what it took, at `indent`.
fn frame_lines(
    frame: &DrawnFrame,
    indent: usize,
    nodes: &Nodes,
    sources: &mut Sources,
    out: &mut Vec<Vec<Bit>>,
) {
    let (kind, name, file, line) = nodes.get(&frame.callable);
    let mut head = label(indent, &kind, None);
    head.push(Bit::Text(format!("{name:<22}")));
    head.push(Bit::Painted(Token::Muted, format!("  {file}:{line}")));
    out.push(head);
    drawn_lines(&frame.lines, indent + 2, &file, nodes, sources, out);
}

/// A source line as a value: `:6  if (visit.name == "Nemo") {`.
fn at(line: u32, file: &str, sources: &mut Sources) -> String {
    let text = sources.line(file, line);
    if text.is_empty() {
        format!(":{line}")
    } else {
        format!(":{line}  {text}")
    }
}

fn drawn_lines(
    lines: &[Drawn],
    indent: usize,
    file: &str,
    nodes: &Nodes,
    sources: &mut Sources,
    out: &mut Vec<Vec<Bit>>,
) {
    for drawn in lines {
        match drawn {
            Drawn::Choice {
                kind,
                line,
                went,
                taken,
                ..
            } => {
                let mut row = label(indent, kind, None);
                match went {
                    Went::Past => {
                        row.push(Bit::Fit(None, at(*line, file, sources)));
                        row.push(Bit::Painted(
                            Token::Muted,
                            "  no condition held".to_string(),
                        ));
                    }
                    Went::Right(worked) => {
                        row.push(Bit::Text(at(*line, file, sources)));
                        row.push(Bit::Painted(
                            Token::Muted,
                            if *worked {
                                "  right side worked out".to_string()
                            } else {
                                "  right side skipped".to_string()
                            },
                        ));
                    }
                    _ => row.push(Bit::Fit(None, at(taken.unwrap_or(*line), file, sources))),
                }
                out.push(row);
            }
            Drawn::Called {
                frame: Some(frame), ..
            } => frame_lines(frame, indent, nodes, sources, out),
            Drawn::Called {
                kind,
                callee,
                frame: None,
                line,
            } => {
                let (_, name, _, _) = nodes.get(callee);
                let mut row = label(indent, kind, None);
                row.push(Bit::Text(format!("{name:<22}")));
                row.push(Bit::Painted(
                    Token::Muted,
                    format!("  :{line} · again, recorded at its first entry"),
                ));
                out.push(row);
            }
            Drawn::Ran { line, kind, names } => {
                let word = if *kind == "read" { "query" } else { kind };
                let mut row = label(indent, word, None);
                row.push(Bit::Text(format!("{names:<22}")));
                row.push(Bit::Painted(Token::Muted, format!("  :{line}")));
                out.push(row);
            }
            Drawn::Loop {
                line,
                inline,
                turns,
            } => {
                let mut row = label(indent, if *inline { "each" } else { "for" }, None);
                row.push(Bit::Fit(None, at(*line, file, sources)));
                out.push(row);
                if turns.is_empty() {
                    let mut row = label(indent + 2, "turns", None);
                    row.push(Bit::Painted(Token::Muted, "none ran".to_string()));
                    out.push(row);
                }
                for (way, lines) in turns {
                    // A body of one way records none: it is drawn only for
                    // what ran in it.
                    if way.is_none() && lines.is_empty() {
                        continue;
                    }
                    let mut row = label(indent + 2, "turn", None);
                    row.push(Bit::Painted(
                        Token::Muted,
                        match way {
                            Some(way) => format!("way {way}"),
                            None => "its one way".to_string(),
                        },
                    ));
                    out.push(row);
                    drawn_lines(lines, indent + 4, file, nodes, sources, out);
                }
            }
            Drawn::Returned { line } => {
                let mut row = label(indent, "return", None);
                row.push(Bit::Fit(None, at(*line, file, sources)));
                out.push(row);
            }
            Drawn::Stopped { line, kind, names } => {
                let mut row = label(indent, "stopped", Some(Token::Failure));
                let what = match (kind, names) {
                    (Some(kind), Some(names)) => format!("{kind} {}", short(names)),
                    (Some(kind), None) => (*kind).to_string(),
                    _ => String::new(),
                };
                let value = match line {
                    Some(line) => format!(":{line}  {what}"),
                    None => "at its entry".to_string(),
                };
                row.push(Bit::Painted(Token::Failure, value.trim_end().to_string()));
                out.push(row);
            }
            Drawn::Unnumbered => {
                let mut row = label(indent, "ways", None);
                row.push(Bit::Painted(
                    Token::Muted,
                    "too many to number: only the calls that ran are shown".to_string(),
                ));
                out.push(row);
            }
        }
    }
}

/// A key as a line names it: `NoGuest` for `type lobby.NoGuest`.
fn short(key: &str) -> String {
    let name = key.split_once(' ').map_or(key, |(_, name)| name);
    name.rsplit('.').next().unwrap_or(name).to_string()
}

fn frame_json(frame: &DrawnFrame, nodes: &Nodes) -> Value {
    let (kind, name, file, line) = nodes.get(&frame.callable);
    json!({
        "callable": frame.callable,
        "kind": kind,
        "name": name,
        "file": file,
        "line": line,
        "steps": steps_json(&frame.lines, nodes),
    })
}

fn steps_json(lines: &[Drawn], nodes: &Nodes) -> Vec<Value> {
    lines
        .iter()
        .map(|drawn| match drawn {
            Drawn::Choice {
                kind,
                line,
                went,
                taken,
                branch,
            } => {
                let (way, arm) = match went {
                    Went::Arm(at) => ("arm", Some(*at)),
                    Went::MatchArm(at) => ("arm", Some(*at)),
                    Went::Else => ("else", None),
                    Went::Past => ("past", None),
                    Went::Right(true) => ("worked out", None),
                    Went::Right(false) => ("skipped", None),
                };
                json!({
                    "step": kind,
                    "line": line,
                    "went": way,
                    "arm": arm,
                    "taken": taken,
                    "branch": branch,
                })
            }
            Drawn::Called {
                line,
                kind,
                callee,
                frame,
            } => json!({
                "step": "call",
                "line": line,
                "kind": kind,
                "callable": callee,
                "recursive": frame.is_none(),
                "frame": frame.as_ref().map(|frame| frame_json(frame, nodes)),
            }),
            Drawn::Ran { line, kind, names } => json!({
                "step": kind,
                "line": line,
                "names": names,
            }),
            Drawn::Loop {
                line,
                inline,
                turns,
            } => json!({
                "step": if *inline { "each" } else { "for" },
                "line": line,
                "turns": turns.iter().map(|(way, lines)| json!({
                    "way": way,
                    "steps": steps_json(lines, nodes),
                })).collect::<Vec<_>>(),
            }),
            Drawn::Returned { line } => json!({ "step": "return", "line": line }),
            Drawn::Stopped { line, kind, names } => json!({
                "step": "stopped",
                "line": line,
                "kind": kind,
                "names": names,
            }),
            Drawn::Unnumbered => json!({ "step": "unnumbered" }),
        })
        .collect()
}
