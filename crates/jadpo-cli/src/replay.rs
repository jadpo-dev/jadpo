//! `jadpo replay [file | -]` (area 17, "Replaying a production request";
//! chunk E1b): runs a request a deployment recorded on this machine and
//! says whether it gets the same results.
//!
//! A deployment that sets `JADPO_RECORD_FAILING_REQUESTS=true` logs each
//! failing request it answers as a `request.recorded` event
//! (`jadpo_runtime::recording`). The command reads the log text it is given,
//! a file or standard input, finds that event, and writes the route test
//! `jadpo test new --from` would write from it: its clock, the records it
//! read as fixtures, each provider call's answer in `fakes:`, personal data
//! given generated values, the same value for the same keyed hash. That
//! test is never saved: it runs beside the project's files under `jadpo
//! test`'s runner, on a throwaway database of its own, its provider calls
//! answered by fakes and its request given the random bytes it drew in
//! production. Nothing is written in the project, and nothing reaches
//! production or a provider.
//!
//! The results are the request's status, its failure's code and its path's
//! key: the same three are `✓ replayed`; any other is `replay.differed`,
//! naming what differs.
//!
//! ```text
//! jadpo replay  POST /lobby · req_0b1e2f3a4b5c · 2026-11-30T09:12:44Z
//!
//!   recorded  422 no_guest · path 86 · pk_3df0b27971c13a61
//!   replayed  422 no_guest · path 86 · pk_3df0b27971c13a61
//!   build     b_9a1f03c6d2e4 recorded it; replayed on the source now
//!
//! ✓ replayed  the same status, code and path
//! → jadpo path dev 86  draws the way it went
//! ```

use std::io::Read as _;
use std::path::PathBuf;
use std::sync::Arc;

use jadpo_diag::{Decider, Diagnostic, rule};
use jadpo_term::{Block, Fact, Json, Outcome, Screen};
use serde_json::Value;

use crate::fmt::project_needed;
use crate::run::{Call, Reply};

fn arguments(message: String, reason: String, next: String) -> Diagnostic {
    Diagnostic::new(&rule::CLI_REPLAY_ARGUMENTS, message)
        .reason(reason)
        .next_for(next, Decider::Agent)
}

/// `jadpo replay [file | -] [--request <id>]`.
pub fn replay(call: &Call) -> Reply {
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return project_needed("replay");
    };
    let source = match call.arguments.as_slice() {
        [source] => source.clone(),
        [] => {
            return Reply::failed(arguments(
                "`jadpo replay` takes the log a recording is in".to_string(),
                "A deployment that records its failing requests logs each as a `request.recorded` event; the command reads it from a file, or from standard input with `-`.".to_string(),
                "Run `jadpo replay <file>`, or pipe the log in with `jadpo replay -`".to_string(),
            ));
        }
        [_, extra, ..] => {
            return Reply::failed(arguments(
                format!("`jadpo replay` takes one log, not `{extra}` as well"),
                "It replays one recorded request, from one file or standard input.".to_string(),
                "Run `jadpo replay <file>`, naming the request with `--request <id>`".to_string(),
            ));
        }
    };
    let text = if source == "-" {
        let mut text = String::new();
        match std::io::stdin().read_to_string(&mut text) {
            Ok(_) => text,
            Err(error) => {
                return Reply::failed(arguments(
                    "Standard input can't be read".to_string(),
                    format!("Reading it failed: {error}."),
                    "Pipe the log in as text, or give the file it was saved to".to_string(),
                ));
            }
        }
    } else {
        match std::fs::read_to_string(cwd.join(&source)) {
            Ok(text) => text,
            Err(error) => {
                return Reply::failed(arguments(
                    format!("`{source}` can't be read"),
                    format!("Reading it failed: {error}."),
                    "Give the file the deployment's log was saved to, such as `jadpo replay recording.log`".to_string(),
                ));
            }
        }
    };
    let event = match chosen(&recordings(&text), call.value("--request"), &source) {
        Ok(event) => event,
        Err(diagnostic) => return Reply::failed(*diagnostic),
    };
    let started = std::time::Instant::now();
    crate::run::say("Replaying");
    let loaded = jadpo_db::load(&root);
    let replaying = match crate::capture::replaying(&loaded, &event) {
        Ok(replaying) => replaying,
        Err(diagnostic) => return Reply::failed(*diagnostic),
    };
    drop(loaded);
    let random = event["recording"]["random"]
        .as_str()
        .and_then(jadpo_value::encoding::from_base64)
        .unwrap_or_default();
    let random_bytes = random.len();
    let ran = jadpo_test::run(jadpo_test::Options {
        cwd: root.clone(),
        name: Some(replaying.name.clone()),
        seed: Some(1),
        ci: crate::run::in_ci(&call.environment),
        replay: Some(Arc::new(jadpo_test::Replay {
            files: replaying.files.clone(),
            random,
        })),
        ..jadpo_test::Options::default()
    });
    let jadpo_test::Ran::Done(run) = ran else {
        return crate::test::reply(ran);
    };
    let route = event["route"].as_str().unwrap_or_default().to_string();
    let answered = run
        .results
        .iter()
        .find_map(|result| {
            result
                .requests
                .iter()
                .find(|request| request.route == route)
        })
        .cloned();
    // A test that never sent the request, its fixtures having failed,
    // says why as `jadpo test` would.
    let Some(answered) = answered else {
        return crate::test::reply(jadpo_test::Ran::Done(run));
    };
    let recorded = Results {
        status: event["status"]
            .as_u64()
            .and_then(|status| u16::try_from(status).ok())
            .unwrap_or(0),
        code: event["code"].as_str().map(str::to_string),
        path: event["path"].as_str().map(str::to_string),
        key: event["path_key"].as_str().map(str::to_string),
    };
    let replayed = Results {
        status: answered.status,
        code: answered.code.clone(),
        path: Some(answered.id.path.clone()),
        key: Some(answered.id.key.clone()),
    };
    let found = Found {
        event: &event,
        source: &source,
        route: &route,
        replaying: &replaying,
        random_bytes,
        elapsed: started.elapsed(),
    };
    shown(&found, &recorded, &replayed)
}

/// What a request was answered with and the way it went: the results a
/// replay compares.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Results {
    status: u16,
    code: Option<String>,
    path: Option<String>,
    key: Option<String>,
}

impl Results {
    /// `422 no_guest · path 86 · pk_3df0b27971c13a61`.
    fn line(&self) -> String {
        let mut parts = vec![self.answer()];
        if let Some(path) = &self.path {
            parts.push(format!("path {path}"));
        }
        if let Some(key) = &self.key {
            parts.push(key.clone());
        }
        parts.join(" · ")
    }

    /// `422 no_guest`, or `200`.
    fn answer(&self) -> String {
        match &self.code {
            Some(code) => format!("{} {code}", self.status),
            None => self.status.to_string(),
        }
    }

    fn json(&self) -> Json {
        Json::object([
            ("status", Json::Int(i64::from(self.status))),
            ("code", self.code.as_deref().map_or(Json::Null, Json::from)),
            ("path", self.path.as_deref().map_or(Json::Null, Json::from)),
            ("key", self.key.as_deref().map_or(Json::Null, Json::from)),
        ])
    }
}

/// What the replay found, beside the results it compares.
struct Found<'a> {
    event: &'a Value,
    /// The log's file as given, or `-`.
    source: &'a str,
    route: &'a str,
    replaying: &'a crate::capture::Replaying,
    random_bytes: usize,
    elapsed: std::time::Duration,
}

/// The replay's screen and data: the same results are `✓ replayed`; any
/// other is `replay.differed`.
fn shown(found: &Found<'_>, recorded: &Results, replayed: &Results) -> Reply {
    let event = found.event;
    let text = |key: &str| event[key].as_str().map(str::to_string);
    let request = text("request_id").unwrap_or_default();
    let at = event["recording"]["at"].as_str().unwrap_or_default();
    let mut screen = Screen::new();
    screen.push(Block::header(
        "jadpo replay",
        [found.route.to_string(), request.clone(), at.to_string()]
            .into_iter()
            .filter(|fact| !fact.is_empty()),
    ));
    let mut rows: Vec<(String, String)> = vec![
        ("recorded".to_string(), recorded.line()),
        ("replayed".to_string(), replayed.line()),
    ];
    let build = match (text("build"), text("commit")) {
        (Some(build), Some(commit)) => {
            format!("{build} at {commit} recorded it; replayed on the source now")
        }
        (Some(build), None) => format!("{build} recorded it; replayed on the source now"),
        _ => "replayed on the source now".to_string(),
    };
    rows.push(("build".to_string(), build));
    let replaying = found.replaying;
    if replaying.records > 0 {
        rows.push((
            "records".to_string(),
            format!(
                "{} the request read, made in a throwaway database{}",
                replaying.records,
                if replaying.records_dropped {
                    ", and more it read that weren't kept"
                } else {
                    ""
                }
            ),
        ));
    }
    if !replaying.fakes.is_empty() {
        rows.push((
            "fakes".to_string(),
            format!("{} answered as recorded", replaying.fakes.join(", ")),
        ));
    }
    if !replaying.personal.is_empty() {
        rows.push((
            "personal".to_string(),
            format!("generated in place of {}", replaying.personal.join(", ")),
        ));
    }
    if found.random_bytes > 0 {
        rows.push((
            "random".to_string(),
            format!("{} bytes drawn as recorded", found.random_bytes),
        ));
    }
    if !replaying.left.is_empty() {
        rows.push((
            "left".to_string(),
            format!("{} made by their builders", replaying.left.join(", ")),
        ));
    }
    screen.push(Block::Fields(rows));
    let differs: Vec<&str> = [
        (recorded.status != replayed.status, "status"),
        (recorded.code != replayed.code, "code"),
        (recorded.key != replayed.key, "path"),
    ]
    .into_iter()
    .filter_map(|(differs, what)| differs.then_some(what))
    .collect();
    let took = if found.elapsed >= std::time::Duration::from_millis(100) {
        format!(" in {:.1} s", found.elapsed.as_secs_f64())
    } else {
        String::new()
    };
    let data = Json::object([
        ("request", Json::from(request.as_str())),
        ("route", Json::from(found.route)),
        ("at", Json::from(at)),
        ("build", text("build").map_or(Json::Null, Json::from)),
        ("commit", text("commit").map_or(Json::Null, Json::from)),
        ("recorded", recorded.json()),
        ("replayed", replayed.json()),
        ("same", differs.is_empty().into()),
        (
            "differs",
            Json::array(differs.iter().map(|what| Json::from(*what))),
        ),
        ("records", replaying.records.into()),
        ("recordsDropped", replaying.records_dropped.into()),
        ("fakes", Json::array(replaying.fakes.iter().map(Json::from))),
        (
            "personal",
            Json::array(replaying.personal.iter().map(Json::from)),
        ),
        ("left", Json::array(replaying.left.iter().map(Json::from))),
        ("randomBytes", found.random_bytes.into()),
    ]);
    if differs.is_empty() {
        screen.push(Block::summary(
            Outcome::Success,
            "replayed",
            [Fact::plain(format!("the same status, code and path{took}"))],
        ));
        if let Some(path) = &replayed.path {
            screen.push(Block::Hint {
                command: format!("jadpo path {} {path}", crate::path::DEV),
                reason: "draws the way it went".to_string(),
            });
        }
        return Reply::screen(screen, data);
    }
    let headline = if differs.contains(&"status") || differs.contains(&"code") {
        format!(
            "The replayed request was answered {}, not {}",
            replayed.answer(),
            recorded.answer()
        )
    } else {
        format!(
            "The replayed request took path {}, not {}",
            replayed.path.as_deref().unwrap_or("?"),
            recorded.path.as_deref().unwrap_or("?")
        )
    };
    // The test that keeps it reads the same log's failure event.
    let keep = if found.source == "-" {
        "`jadpo test new --from-event <file>`, the log saved to a file".to_string()
    } else {
        format!("`jadpo test new --from-event {}`", found.source)
    };
    let next = match text("commit") {
        Some(commit) => format!(
            "If the change since `{commit}` is the fix, keep the replay as a test with {keep}; otherwise replay it on that commit, `git checkout {commit}`"
        ),
        None => format!(
            "If the change since it was recorded is the fix, keep the replay as a test with {keep}; otherwise replay it on the commit that recorded it"
        ),
    };
    let diagnostic = Diagnostic::new(&rule::REPLAY_DIFFERED, headline)
        .reason(
            "A replay gives the request the records it read, its providers' answers, its clock and its random bytes as recorded, so on the code that answered it the status, code and path are the same. Here they aren't: the code on its way has changed since it was recorded, or the request read something the recording didn't keep."
                .to_string(),
        )
        .next_for(next, Decider::Agent);
    screen.push(Block::diagnostic(&diagnostic, &()));
    screen.push(Block::summary(
        Outcome::Failure,
        "replay differed",
        [Fact::problem(format!(
            "the {}{took}",
            crate::run::both(
                &differs
                    .iter()
                    .map(|what| (*what).to_string())
                    .collect::<Vec<_>>()
            )
        ))],
    ));
    Reply::Report {
        screen,
        data,
        diagnostics: vec![diagnostic],
        sources: std::collections::BTreeMap::new(),
    }
}

/// Every `request.recorded` event in `text`: log text with a JSON object
/// on each line, words before it allowed, or one JSON document.
fn recordings(text: &str) -> Vec<Value> {
    let mut events: Vec<Value> = text
        .lines()
        .filter_map(|line| {
            let start = line.find('{')?;
            serde_json::from_str(line[start..].trim()).ok()
        })
        .collect();
    if events.is_empty()
        && let Ok(whole) = serde_json::from_str::<Value>(text)
    {
        events.push(whole);
    }
    events.retain(|event| event["event"] == jadpo_runtime::recording::EVENT);
    events
}

/// The recording `request` names, any start of its request id, among
/// `found`; the only one when none is named.
fn chosen(found: &[Value], request: Option<&str>, source: &str) -> Result<Value, Box<Diagnostic>> {
    let id = |event: &Value| event["request_id"].as_str().unwrap_or_default().to_string();
    let ids: Vec<String> = found.iter().map(id).collect();
    let shown = |ids: &[String]| crate::run::either(&crate::run::quoted(ids.iter()));
    let given = if source == "-" {
        "Standard input".to_string()
    } else {
        format!("`{source}`")
    };
    if found.is_empty() {
        return Err(Box::new(arguments(
            format!("{given} holds no recording"),
            format!(
                "A deployment that sets `{}=true` logs each failing request it answers as a `{}` event, one JSON object a line, and none is here.",
                jadpo_runtime::recording::VARIABLE,
                jadpo_runtime::recording::EVENT
            ),
            "Save the event's line from the deployment's log, then run the command again"
                .to_string(),
        )));
    }
    let matching: Vec<&Value> = match request {
        Some(start) => found
            .iter()
            .filter(|event| id(event).starts_with(start))
            .collect(),
        None => found.iter().collect(),
    };
    match (matching.as_slice(), request) {
        ([one], _) => Ok((*one).clone()),
        ([], Some(start)) => Err(Box::new(arguments(
            format!("No recording of `{start}` is here"),
            format!("{given} holds recordings of {}.", shown(&ids)),
            "Give `--request` the start of one of their ids".to_string(),
        ))),
        (several, request) => {
            let ids: Vec<String> = several.iter().map(|event| id(event)).collect();
            Err(Box::new(arguments(
                match request {
                    Some(start) => format!("`{start}` starts {} recordings' ids", ids.len()),
                    None => format!("{given} holds {} recordings", ids.len()),
                },
                format!("It could be {}.", shown(&ids)),
                "Name one with `--request <id>`".to_string(),
            )))
        }
    }
}
