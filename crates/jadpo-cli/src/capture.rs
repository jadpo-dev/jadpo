//! Capturing a request as a test (area 17, "Capturing a failing request as
//! a test"; chunk E0c).
//!
//! - **Keeping it** ([`document`]): `jadpo dev` keeps, beside each
//!   request's timeline, what replaying it needs, whole: the route's
//!   placeholders and input as they were read, each record its reads gave,
//!   each provider call's answer, its caller and its clock, one document a
//!   line in `build/dev/requests.jsonl`, the last 500, readable by its
//!   owner alone. It holds personal data, so it stays on the developer's
//!   machine, is never logged, and is read by `jadpo test new --from`
//!   alone; a `Password` or other secret is never kept.
//! - **`jadpo test new --from <request id>`** ([`test_new`]): writes a
//!   route test beside the route that replays the request: its clock, the
//!   records it read as fixtures in the route's domain, each made through
//!   its entity's builder (`make.Todo { … }`), the caller among them,
//!   personal fields left to the builder or given generated values, the
//!   provider calls' answers as `fakes:`, and assertions of what was
//!   observed.
//! - **`--from-event <file>`**: the same from a production event, which
//!   keeps no records, so it writes no fixtures.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use jadpo_check::data::{EntityModel, FieldModel};
use jadpo_check::types::{Def, Ty, TypeTable, TypeView};
use jadpo_diag::{Diagnostic, rule};
use jadpo_term::{Block, Fact, Json, Outcome, Screen};
use serde_json::{Value, json};

use jadpo_runtime::recording::placeholders;

use crate::page_report::OnPage;
use crate::run::{Call, Reply};

/// Where `jadpo dev` keeps each request whole, relative to the project.
pub(crate) const REQUESTS: &str = "build/dev/requests.jsonl";
/// The version of a kept request's document.
const SCHEMA_VERSION: u32 = 1;

// --- keeping ------------------------------------------------------------------

/// What `jadpo test new --from` replays `answered` with, from its
/// timeline: `None` for a request no declared route ran.
pub(crate) fn document(
    answered: &jadpo_runtime::serve::Answered<'_>,
    timeline: &jadpo_runtime::timeline::Timeline,
) -> Option<Value> {
    let captured = &timeline.captured;
    let started = captured.started?;
    let response = answered.response;
    let route = response.route.as_deref()?;
    // A page's holds the values of the route it is replayed by (chunk
    // PG12), which is among those it called.
    let page = timeline.page.as_deref();
    let called =
        page.map(|page| page["calls"][page["replays"].as_u64()? as usize]["route"].as_str());
    let names = placeholders(called.unwrap_or(Some(route)).unwrap_or_default());
    let params: serde_json::Map<String, Value> = names
        .iter()
        .zip(&captured.params)
        .map(|(name, value)| (name.clone(), value.as_ref().map_or(Value::Null, tagged)))
        .collect();
    let records: Vec<Value> = captured
        .records
        .iter()
        .map(|(table, record)| json!({ "table": table, "record": tagged(record) }))
        .collect();
    let calls: Vec<Value> = captured
        .calls
        .iter()
        .map(|(operation, answer)| match answer {
            Ok(value) => json!({ "operation": operation, "answer": tagged(value) }),
            Err(code) => json!({ "operation": operation, "condition": code }),
        })
        .collect();
    let mut document = json!({
        "schemaVersion": SCHEMA_VERSION,
        "requestId": response.header("x-request-id").unwrap_or_default(),
        "at": jadpo_std::format_instant(started),
        "method": answered.request.method,
        "path": answered.request.path,
        "route": route,
        "status": response.status,
        "code": response.code,
        "caller": timeline.caller,
        "params": params,
        "input": captured.input.as_ref().map_or(Value::Null, tagged),
        "records": records,
        "recordsDropped": captured.records_dropped,
        "calls": calls,
    });
    if let (Some(document), Some(page)) = (document.as_object_mut(), page) {
        document.insert("page".into(), page.clone());
    }
    Some(document)
}

/// `value` as a kept request holds it: each kind of value told apart, so
/// it is written back as it was; a secret as only that it was one.
fn tagged(value: &jadpo_value::Value) -> Value {
    jadpo_runtime::recording::tagged(value, None)
}

/// A kept value, read back.
#[derive(Clone, Debug, PartialEq)]
enum Kept {
    None,
    Unit,
    Bool(bool),
    Int(i64),
    Decimal(String),
    Text(String),
    Uuid(String),
    Instant(i64),
    Date(i32),
    Duration(i64),
    List(Vec<Kept>),
    Set(Vec<Kept>),
    Record {
        ty: String,
        fields: Vec<(String, Kept)>,
        omitted: Vec<String>,
    },
    Variant {
        ty: String,
        name: String,
        fields: Vec<(String, Kept)>,
    },
    /// A secret: only its type was kept.
    Secret(String),
    /// Personal data a production recording kept only as its keyed hash
    /// (area 17, "Replaying a production request"; chunk E1b).
    Personal(String),
    /// A value of a kind a kept request doesn't hold.
    Unkept(String),
    /// Source text already written, from a column read as text.
    Written(String),
}

impl Kept {
    fn read(json: &Value) -> Kept {
        match json {
            Value::Null => Kept::None,
            Value::Bool(bool) => Kept::Bool(*bool),
            Value::Number(number) => number
                .as_i64()
                .map_or(Kept::Unkept("number".into()), Kept::Int),
            Value::String(text) => Kept::Text(text.clone()),
            Value::Array(items) => Kept::List(items.iter().map(Kept::read).collect()),
            Value::Object(object) => {
                let text = |key: &str| object.get(key).and_then(Value::as_str).map(str::to_string);
                let fields = |key: &str| -> Vec<(String, Kept)> {
                    object
                        .get(key)
                        .and_then(Value::as_array)
                        .map(|fields| {
                            fields
                                .iter()
                                .filter_map(|pair| {
                                    let name = pair[0].as_str().filter(|name| is_name(name))?;
                                    Some((name.to_string(), Kept::read(&pair[1])))
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                };
                if object.contains_key("unit") {
                    Kept::Unit
                } else if let Some(decimal) = text("decimal") {
                    if is_number(&decimal) {
                        Kept::Decimal(decimal)
                    } else {
                        Kept::Unkept("Decimal".into())
                    }
                } else if let Some(uuid) = text("uuid") {
                    Kept::Uuid(uuid)
                } else if let Some(ms) = object.get("instant").and_then(Value::as_i64) {
                    Kept::Instant(ms)
                } else if let Some(days) = object.get("date").and_then(Value::as_i64) {
                    Kept::Date(i32::try_from(days).unwrap_or_default())
                } else if let Some(ms) = object.get("duration").and_then(Value::as_i64) {
                    Kept::Duration(ms)
                } else if let Some(items) = object.get("set").and_then(Value::as_array) {
                    Kept::Set(items.iter().map(Kept::read).collect())
                } else if let Some(ty) = text("record") {
                    if !is_type(&ty) {
                        return Kept::Unkept("value".into());
                    }
                    Kept::Record {
                        ty,
                        fields: fields("fields"),
                        omitted: object
                            .get("omitted")
                            .and_then(Value::as_array)
                            .map(|names| {
                                names
                                    .iter()
                                    .filter_map(Value::as_str)
                                    .map(str::to_string)
                                    .collect()
                            })
                            .unwrap_or_default(),
                    }
                } else if let Some(ty) = text("variant") {
                    let name = text("name").unwrap_or_default();
                    if !is_type(&ty) || !is_name(&name) {
                        return Kept::Unkept("value".into());
                    }
                    Kept::Variant {
                        ty,
                        name,
                        fields: fields("fields"),
                    }
                } else if let Some(kind) = text("secret") {
                    Kept::Secret(kind)
                } else if object.contains_key("personal") {
                    Kept::Personal(text("personal").unwrap_or_default())
                } else {
                    Kept::Unkept(text("unkept").unwrap_or_else(|| "value".to_string()))
                }
            }
        }
    }

    fn field(&self, name: &str) -> Option<&Kept> {
        match self {
            Kept::Record { fields, .. } => fields
                .iter()
                .find(|(field, _)| field == name)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    fn uuid(&self) -> Option<&str> {
        match self {
            Kept::Uuid(uuid) => Some(uuid),
            _ => None,
        }
    }
}

// What is read back is written into source, and a log is anybody's text, so
// each word that isn't quoted there has to be one word.

/// A name as Jadpo declares one: `owner_id`, `Loan`.
fn is_name(text: &str) -> bool {
    text.len() <= 200
        && text
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Names joined by dots: `AcmeCouriers.Booking`, `couriers.bookings.create`.
fn is_type(text: &str) -> bool {
    text.split('.').all(is_name)
}

/// A decimal's digits: `-12.50`.
fn is_number(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, places) = digits.split_once('.').unwrap_or((digits, "0"));
    let all = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    text.len() <= 80 && all(whole) && all(places)
}

/// The failure a provider's fake raises: `ProviderFailure.timeout`, or one
/// with its own values, which a recording has none of.
fn is_condition(text: &str) -> bool {
    is_type(text)
}

/// `text` for a comment, which ends with its line.
fn one_line(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}'))
        .take(400)
        .collect()
}

/// `id` as a request's id is written; what isn't one is left out.
fn request_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .take(80)
        .collect()
}

// --- the command --------------------------------------------------------------

fn arguments(headline: String, reason: &str, next: String) -> Diagnostic {
    Diagnostic::new(&rule::CLI_TEST_ARGUMENTS, headline)
        .reason(reason.to_string())
        .next(next)
}

/// `jadpo test new --from <request id>` or `--from-event <file>`.
pub fn test_new(call: &Call) -> Reply {
    let from = call.value("--from");
    let event = call.value("--from-event");
    if let Some(extra) = call.arguments.get(1) {
        return Reply::failed(arguments(
            format!("`jadpo test new` takes no `{extra}`"),
            "It writes a route test from a request `jadpo dev` kept, named with `--from`, or from a production event, named with `--from-event`.",
            "Run `jadpo test new --from <request id>`".to_string(),
        ));
    }
    let source = match (from, event) {
        (Some(_), Some(_)) => {
            return Reply::failed(arguments(
                "`--from` and `--from-event` can't both be given".to_string(),
                "A captured test replays one request: one `jadpo dev` kept, or one a production event names.",
                "Give `--from <request id>` or `--from-event <file>`".to_string(),
            ));
        }
        (None, None) => {
            return Reply::failed(arguments(
                "`jadpo test new` needs `--from` or `--from-event`".to_string(),
                "It writes a route test that replays a request: one `jadpo dev` kept, by its id, or one a production event names, from its file.",
                "Run `jadpo test new --from <request id>` with an id `jadpo dev` printed"
                    .to_string(),
            ));
        }
        (Some(id), None) => Source::Request(id.to_string()),
        (None, Some(file)) => Source::Event(file.to_string()),
    };
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return crate::fmt::project_not_found("test");
    };
    if let Source::Event(file) = &source
        && let Some(report) = browser_report(&cwd.join(file))
    {
        return page_test(&root, &report);
    }
    let captured = match &source {
        Source::Request(id) => kept_request(&root, id),
        Source::Event(file) => event_request(&cwd, file),
        Source::Recording => return crate::fmt::project_not_found("test"),
    };
    let captured = match captured {
        Ok(captured) => captured,
        Err(diagnostic) => return Reply::failed(*diagnostic),
    };
    let loaded = jadpo_db::load(&root);
    let known = Known::of(&loaded);
    let Some((group, route)) = known.route(&captured.route) else {
        return Reply::failed(arguments(
            format!("No route `{}` is declared", captured.route),
            "A captured test sends its request to the route that answered it, and the project declares that route no longer.",
            "Run `jadpo routes` to see the routes it declares".to_string(),
        ));
    };
    let mut captured = captured;
    let caller_record = match &source {
        Source::Request(_) => fill(call, &loaded, &known, &mut captured),
        Source::Event(_) | Source::Recording => None,
    };
    let mut writer = Writer::new(&known, &captured);
    let written = writer.write(&group, &route, caller_record, &source);
    let written = match written {
        Ok(written) => written,
        Err(diagnostic) => return Reply::failed(*diagnostic),
    };
    for (path, text) in written.files() {
        let full = root.join(&path);
        let saved = full
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&full, text));
        if let Err(error) = saved {
            return Reply::failed(
                Diagnostic::new(
                    &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
                    format!("`{path}` couldn't be written"),
                )
                .reason(format!("Writing it failed: {error}."))
                .next("Check the folder can be written to, then run the command again"),
            );
        }
    }
    reply(call, &root, &captured, &written, &source)
}

/// The browser's report of a page in the log at `path`, when the first
/// thing in it a test can be made from is one (chunk PG17).
fn browser_report(path: &Path) -> Option<jadpo_test::pages::Report> {
    let text = std::fs::read_to_string(path).ok()?;
    let whole = serde_json::from_str::<Value>(&text).ok();
    let lines = text.lines().filter_map(|line| {
        let start = line.find('{')?;
        serde_json::from_str::<Value>(line.get(start..)?.trim()).ok()
    });
    for event in whole.into_iter().chain(lines) {
        match event["event"].as_str() {
            Some("failure.rejected" | "operation.failed") => return None,
            Some(jadpo_runtime::recording::EVENT) => {
                if let Some(report) = jadpo_test::pages::Report::read(&event) {
                    return Some(report);
                }
            }
            _ => {}
        }
    }
    None
}

/// Keeps `report` in the project as a test.
fn page_test(root: &Path, report: &jadpo_test::pages::Report) -> Reply {
    if !report.testable() {
        return Reply::failed(arguments(
            format!("`{}` was only sent an old answer", report.page),
            "The page showed what it was given, and what it was given was out of date when it was drawn. A test of the page gives it the same answers again, so it would fail whatever is put right.",
            "Look at what the route reads: a cache kept too long, or a replica read just after a change. Test the route instead"
                .to_string(),
        ));
    }
    let (path, text) = report.file();
    let full = root.join(&path);
    let saved = full
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&full, text));
    if let Err(error) = saved {
        return Reply::failed(
            Diagnostic::new(
                &rule::TOOLCHAIN_ARTIFACT_WRITE_FAILED,
                format!("`{path}` couldn't be written"),
            )
            .reason(format!("Writing it failed: {error}."))
            .next("Check the folder can be written to, then run the command again"),
        );
    }
    let mut screen = Screen::new();
    screen.push(Block::header("jadpo test new", [path.clone()]));
    screen.push(Block::Fields(vec![
        ("test".to_string(), format!("\"{}\"", report.sentence())),
        ("replays".to_string(), format!("page {}: {}", report.page, report.what())),
        (
            "holds".to_string(),
            "what was done on the page and what it was sent, with stand-ins for what was typed and personal"
                .to_string(),
        ),
    ]));
    screen.push(Block::summary(
        Outcome::Success,
        "written",
        [Fact::plain("it fails until the page is put right")],
    ));
    screen.push(Block::Hint {
        command: format!("jadpo test {path}"),
        reason: "opens the page in Chrome and does it again".to_string(),
    });
    let data = Json::object([
        ("file", Json::from(path.as_str())),
        ("test", Json::from(report.sentence().as_str())),
        ("page", Json::from(report.page.as_str())),
        ("fingerprint", Json::from(report.fingerprint.as_str())),
    ]);
    Reply::screen(screen, data)
}

/// What the test is captured from.
enum Source {
    Request(String),
    Event(String),
    /// A production recording `jadpo replay` runs (chunk E1b).
    Recording,
}

/// A record as a capture holds it: each field and its value.
type Fields = Vec<(String, Kept)>;

/// The request a test replays, from what `jadpo dev` kept or what an event
/// recorded.
#[derive(Clone, Debug, Default)]
struct Captured {
    /// `req_0b1e…`.
    request: String,
    at: Option<String>,
    route: String,
    status: u16,
    code: Option<String>,
    /// `user <id>` or `service <id>`.
    caller: Option<String>,
    params: Vec<(String, Kept)>,
    input: Option<Kept>,
    /// Each record a read gave, by its table.
    records: Vec<(String, Kept)>,
    records_dropped: bool,
    /// Each provider call: its operation and its answer, or the
    /// condition it gave.
    calls: Vec<(String, Result<Kept, String>)>,
    /// For a production event: the event, where the failure was raised and
    /// the values its internal fields logged as they were.
    event: Option<String>,
    site: Option<String>,
    internal: BTreeMap<String, String>,
}

impl Captured {
    /// The route `document`'s request is sent to, and what it answered: for
    /// a page's, the route it called (chunk PG12), or none when it was the
    /// page that went wrong.
    fn answered(&mut self, document: &Value) {
        if let Some(page) = OnPage::read(document) {
            if let Some(called) = page.replays() {
                self.route.clone_from(&called.route);
                self.status = called.status;
                self.code.clone_from(&called.code);
            }
            return;
        }
        let text = |key: &str| document[key].as_str().map(str::to_string);
        self.route = text("route").unwrap_or_default();
        self.status = document["status"]
            .as_u64()
            .and_then(|s| u16::try_from(s).ok())
            .unwrap_or(0);
        self.code = text("code").map(|code| one_line(&code));
    }

    /// The id of the user it ran as: a caller's key is `user` and the id,
    /// quoted as JSON writes it.
    fn caller_user(&self) -> Option<&str> {
        let id = self.caller.as_deref()?.strip_prefix("user ")?;
        Some(id.trim_matches('"'))
    }
}

/// The request `id` names in `jadpo dev`'s kept requests: any start of
/// its id, the newest when one start fits several of the same request.
fn kept_request(root: &Path, id: &str) -> Result<Captured, Box<Diagnostic>> {
    let all: Vec<Value> = std::fs::read_to_string(root.join(REQUESTS))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let matching: Vec<&Value> = all
        .iter()
        .filter(|document| {
            document["requestId"]
                .as_str()
                .is_some_and(|request| request.starts_with(id))
        })
        .collect();
    let requests: BTreeSet<&str> = matching
        .iter()
        .filter_map(|document| document["requestId"].as_str())
        .collect();
    let document = match matching.as_slice() {
        [] => {
            // A request `jadpo trace` shows that ran no declared route.
            let traced = std::fs::read_to_string(root.join(crate::trace::REQUESTS))
                .unwrap_or_default()
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .any(|document| {
                    document["requestId"]
                        .as_str()
                        .is_some_and(|request| request.starts_with(id))
                });
            if traced {
                return Err(Box::new(arguments(
                    format!("Request `{id}` ran no route the app declares"),
                    "A captured test replays a request to one of the app's own routes; this one was answered before any ran, as a request to a path no route has, or one the runtime answers itself.",
                    "Capture a request one of the app's routes answered".to_string(),
                )));
            }
            return Err(Box::new(arguments(
                format!("No request `{id}` is kept"),
                &format!(
                    "`jadpo dev` keeps the last {} requests whole for `jadpo test new --from`{}.",
                    crate::trace::KEPT,
                    match all.last().and_then(|last| last["requestId"].as_str()) {
                        Some(last) => format!(", the newest `{last}`"),
                        None => ", and holds none yet".to_string(),
                    }
                ),
                "Run `jadpo traces` to see the requests kept".to_string(),
            )));
        }
        [.., last] if requests.len() == 1 => *last,
        _ => {
            return Err(Box::new(arguments(
                format!("`{id}` starts {} requests' ids", requests.len()),
                &format!(
                    "It could be {}.",
                    crate::run::either(&crate::run::quoted(requests.iter()))
                ),
                "Give more of the id".to_string(),
            )));
        }
    };
    let text = |key: &str| document[key].as_str().map(str::to_string);
    let mut captured = values(document);
    captured.request = text("requestId").unwrap_or_default();
    captured.answered(document);
    if captured.route.is_empty() {
        return Err(Box::new(undeclared(&captured.request)));
    }
    Ok(captured)
}

/// Why a page's request that no route of the app's went wrong in has no
/// test.
fn undeclared(request: &str) -> Diagnostic {
    arguments(
        format!("No route went wrong in request `{request}`"),
        "It was for a page, and each route the page called answered it, or none was called. A route test sends its request to one of the app's routes, so none reaches what went wrong.",
        "Read what the page did in its `request.recorded` event, and open the page to see it"
            .to_string(),
    )
}

/// What a kept request's or a recording's document holds of the request's
/// values: its clock, caller, placeholders, input, records and calls.
fn values(document: &Value) -> Captured {
    let text = |key: &str| document[key].as_str().map(str::to_string);
    Captured {
        at: text("at"),
        caller: text("caller"),
        params: document["params"]
            .as_object()
            .map(|params| {
                params
                    .iter()
                    .map(|(name, value)| (name.clone(), Kept::read(value)))
                    .collect()
            })
            .unwrap_or_default(),
        input: (!document["input"].is_null()).then(|| Kept::read(&document["input"])),
        records: document["records"]
            .as_array()
            .map(|records| {
                records
                    .iter()
                    .filter_map(|record| {
                        Some((
                            record["table"].as_str()?.to_string(),
                            Kept::read(&record["record"]),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default(),
        records_dropped: document["recordsDropped"].as_bool().unwrap_or(false),
        calls: document["calls"]
            .as_array()
            .map(|calls| {
                calls
                    .iter()
                    .filter_map(|call| {
                        let operation = call["operation"]
                            .as_str()
                            .filter(|operation| is_type(operation))?
                            .to_string();
                        Some(match call["condition"].as_str() {
                            Some(code) if is_condition(code) => (operation, Err(code.to_string())),
                            Some(_) => return None,
                            None => (operation, Ok(Kept::read(&call["answer"]))),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        ..Captured::default()
    }
}

// --- replaying a production recording -----------------------------------------

/// The test `jadpo replay` runs in place of a production request (area 17,
/// "Replaying a production request"; chunk E1b), written as `jadpo test
/// new --from` writes one but never saved: its files, beside the
/// project's, and what writing it gave.
#[derive(Debug)]
pub(crate) struct Replaying {
    /// Each file the test needs, by its path from the root: the route's
    /// test file with the test in it, and a fixture for each record.
    pub files: Vec<(String, String)>,
    /// The test's sentence.
    pub name: String,
    /// The personal fields given generated values, `User.email`.
    pub personal: Vec<String>,
    /// Each operation answered from the recording.
    pub fakes: Vec<String>,
    /// What couldn't be copied and was left to the builder.
    pub left: Vec<String>,
    /// How many records the request read, and whether it read or changed
    /// others that weren't kept.
    pub records: usize,
    pub records_dropped: bool,
}

/// The test that replays the request `event`, a `request.recorded` event,
/// recorded, against the project `loaded` holds; Err says why it can't be
/// written.
pub(crate) fn replaying(
    loaded: &jadpo_db::Loaded,
    event: &Value,
) -> Result<Replaying, Box<Diagnostic>> {
    let recording = &event["recording"];
    let mut captured = values(recording);
    captured.request = request_id(event["request_id"].as_str().unwrap_or_default());
    captured.answered(event);
    let known = Known::of(loaded);
    let Some((group, route)) = known.route(&captured.route) else {
        return Err(Box::new(
            Diagnostic::new(
                &rule::CLI_REPLAY_ARGUMENTS,
                format!("No route `{}` is declared", captured.route),
            )
            .reason(
                "A replay sends its request to the route that answered it in production, and the project declares that route no longer.",
            )
            .next("Run `jadpo routes` to see the routes it declares"),
        ));
    };
    let mut writer = Writer::new(&known, &captured);
    let written = writer.write(&group, &route, None, &Source::Recording)?;
    Ok(Replaying {
        files: written.files(),
        name: written.name,
        personal: written.personal,
        fakes: written.fakes,
        left: written.left,
        records: captured.records.len(),
        records_dropped: captured.records_dropped,
    })
}

/// The request a production event names: the first Jadpo event in `file`
/// that ended a route, `failure.rejected` or `operation.failed`, one JSON
/// object a line or the file one object.
fn event_request(cwd: &Path, file: &str) -> Result<Captured, Box<Diagnostic>> {
    let path = cwd.join(file);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        Box::new(arguments(
            format!("`{file}` can't be read"),
            &format!("Reading it failed: {error}."),
            "Give the file a production event was saved to, such as `--from-event event.json`"
                .to_string(),
        ))
    })?;
    let mut events: Vec<Value> = text
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let start = line.find('{')?;
            serde_json::from_str(&line[start..]).ok()
        })
        .collect();
    if let Ok(whole) = serde_json::from_str::<Value>(&text) {
        events.insert(0, whole);
    }
    let route_of = |event: &Value| -> Option<String> {
        // A page's fault names the route it called; empty when none did.
        if event.get("fingerprint").is_some() && event.get("called").is_some() {
            return Some(event["called"].as_str().unwrap_or_default().to_string());
        }
        if let Some(route) = event["route"].as_str() {
            return Some(route.to_string());
        }
        event["trace"]
            .as_array()?
            .iter()
            .rev()
            .find_map(|step| step.as_str()?.strip_prefix("route ").map(str::to_string))
    };
    let Some((event, route)) = events.iter().find_map(|event| {
        let name = event["event"].as_str()?;
        if name != "failure.rejected" && name != "operation.failed" {
            return None;
        }
        Some((event, route_of(event)?))
    }) else {
        return Err(Box::new(arguments(
            format!("`{file}` holds no event of a route's failure"),
            "`--from-event` reads a `failure.rejected` or `operation.failed` event a deployable logged for a request, one JSON object a line, and finds none with its route here.",
            "Save the event's line from the production log to a file, then run the command again"
                .to_string(),
        )));
    };
    let text = |key: &str| event[key].as_str().map(str::to_string);
    if route.is_empty() {
        return Err(Box::new(undeclared(&request_id(
            event["request_id"].as_str().unwrap_or_default(),
        ))));
    }
    let failure = text("event").as_deref() == Some("failure.rejected");
    let code = if failure {
        text("code")
    } else {
        text("classification")
    }
    .map(|code| one_line(&code));
    let status = if failure {
        text("kind")
            .and_then(|kind| jadpo_graph::catalogue::status_of(&kind))
            .unwrap_or(0)
    } else {
        500
    };
    // Identifiers, numbers and the rest a log keeps as they were; text and
    // personal data are logged as a keyed hash, which is never copied.
    let internal: BTreeMap<String, String> = event["internal"]
        .as_object()
        .map(|internal| {
            internal
                .iter()
                .filter_map(|(name, value)| {
                    let value = match value {
                        Value::String(text) if !text.starts_with("hmac-") => text.clone(),
                        Value::Number(number) => number.to_string(),
                        Value::Bool(bool) => bool.to_string(),
                        _ => return None,
                    };
                    Some((name.clone(), value))
                })
                .collect()
        })
        .unwrap_or_default();
    let at = ["at", "time", "timestamp"]
        .iter()
        .find_map(|key| event[*key].as_str())
        .filter(|at| jadpo_std::instant_millis(at).is_some())
        .map(str::to_string);
    Ok(Captured {
        request: request_id(event["request_id"].as_str().unwrap_or_default()),
        at,
        route,
        status,
        code,
        event: text("event"),
        site: text("site").map(|site| one_line(&site)),
        internal,
        ..Captured::default()
    })
}

// --- what the compiler knows -------------------------------------------------

/// What writing a captured test needs of the project as it is now.
struct Known<'a> {
    loaded: &'a jadpo_db::Loaded,
    entities: Vec<EntityModel>,
    table: &'a TypeTable,
    marks: std::sync::Arc<jadpo_check::ai_personal::Marks>,
    /// The entity people sign in as.
    user: Option<String>,
    /// Each declaration's file, by name.
    declared: BTreeMap<String, Vec<jadpo_db::Symbol>>,
    groups: std::sync::Arc<jadpo_check::routes::Groups>,
    /// The `use` line each package is reached by, by its name in code:
    /// `shared/providers/acme_couriers`.
    packages: BTreeMap<String, String>,
}

impl<'a> Known<'a> {
    fn of(loaded: &'a jadpo_db::Loaded) -> Known<'a> {
        let db = &loaded.db;
        let project = loaded.project;
        Known {
            loaded,
            entities: jadpo_check::data::data_model(db, project).entities.clone(),
            table: jadpo_check::types::type_table(db, project),
            marks: jadpo_check::ai_personal::marks(db, project).clone(),
            user: jadpo_check::identity::identity(db, project)
                .variants
                .iter()
                .find(|variant| variant.kind == jadpo_std::http::PrincipalKind::User)
                .map(|variant| variant.entity.clone()),
            declared: jadpo_db::symbols(db, project).declarations.clone(),
            groups: jadpo_check::routes::groups(db, project).clone(),
            packages: jadpo_db::symbols(db, project)
                .homes
                .iter()
                .filter_map(|(code, homes)| {
                    let home = homes.first()?;
                    let module = home
                        .folder
                        .strip_suffix(&format!("/{}", home.version))
                        .unwrap_or(&home.folder)
                        .to_string();
                    Some((code.clone(), module))
                })
                .collect(),
        }
    }

    /// The route `label` names, `POST /todos/{todo_id}/done`, with its
    /// group.
    fn route(
        &self,
        label: &str,
    ) -> Option<(
        jadpo_check::routes::GroupModel,
        jadpo_check::routes::RouteModel,
    )> {
        // A socket's message isn't written as a `request { }` (area 7,
        // "Sockets in a route test").
        self.groups
            .routes()
            .find(|(_, route)| !route.socket && route.label() == label)
            .map(|(group, route)| (group.clone(), route.clone()))
    }

    fn entity(&self, name: &str) -> Option<&EntityModel> {
        self.entities.iter().find(|entity| entity.name == name)
    }

    fn by_table(&self, table: &str) -> Option<&EntityModel> {
        self.entities.iter().find(|entity| entity.table == table)
    }

    /// Where `name` is declared, as a `use` line names it: its domain and
    /// folder, `planning/entities`, and whether it is public.
    fn module(&self, name: &str) -> Option<(String, String, bool)> {
        let symbol = self.declared.get(name)?.first()?;
        let mut parts = symbol.path.split('/');
        if parts.next()? != "domains" {
            return None;
        }
        let domain = parts.next()?.to_string();
        let folder = parts.next()?.to_string();
        Some((domain, folder, symbol.public))
    }

    /// Whether `host`'s field `field`, of type `declared`, holds personal
    /// data: marked `personal:`, of a standard type that is, or a field of
    /// an entity's that is (area 15, "Marking personal fields").
    fn personal(&self, host: &str, field: &str, declared: &Ty) -> bool {
        jadpo_check::ai_personal::holds_personal(self.table, &self.marks, host, field, declared)
    }

    /// The declared type of `host`'s field `field`.
    fn field_type(&self, host: &str, field: &str) -> Option<Ty> {
        self.table
            .field(&self.host(host), &[field.to_string()])
            .map(|def| def.declared.clone())
    }

    /// The name the type tables know a value's type by: its own, a
    /// package's through its package (`AcmeCouriers.Booking`), or a
    /// domain's private one by its bare name.
    fn host(&self, ty: &str) -> String {
        if self.table.def(ty).is_some() {
            return ty.to_string();
        }
        if let Some(code) = self
            .packages
            .keys()
            .find(|code| self.table.def(&format!("{code}.{ty}")).is_some())
        {
            return format!("{code}.{ty}");
        }
        ty.rsplit('.').next().unwrap_or(ty).to_string()
    }
}

/// The record of entity `entity` with `id` as the local database `jadpo
/// dev` keeps it now, each field a column can be read as text. A capture
/// fills from it what the request's reads didn't give: the caller's
/// record, which no read gives, and the fields a read left out, such as
/// the owner policy checked in its statement. Err says why it couldn't be
/// read.
fn stored(
    call: &Call,
    loaded: &jadpo_db::Loaded,
    known: &Known<'_>,
    entity: &EntityModel,
    id: &str,
) -> Result<Vec<(String, Kept)>, String> {
    let store = entity
        .store
        .clone()
        .ok_or_else(|| format!("`{}` has no store", entity.name))?;
    if entity.redis {
        return Err(format!("`{}` is kept in Redis", entity.name));
    }
    let shown: Vec<(&FieldModel, String)> = entity
        .fields
        .iter()
        .filter(|field| field.compound.is_none() && field.json.is_none() && field.sealed.is_none())
        .filter_map(|field| {
            let column = jadpo_sql::ident(&field.column);
            let sql = match field.sql_type.as_deref()? {
                ty if ty.starts_with("timestamptz") => {
                    format!("(extract(epoch from {column}) * 1000)::bigint::text")
                }
                _ => format!("{column}::text"),
            };
            Some((field, sql))
        })
        .collect();
    let columns: Vec<&str> = shown.iter().map(|(_, sql)| sql.as_str()).collect();
    let sql = format!(
        "SELECT {} FROM {} WHERE \"id\" = $1::uuid",
        columns.join(", "),
        jadpo_sql::ident(&entity.table)
    );
    let url = crate::schedules::url_of(call, &loaded.root, loaded, &store)
        .map_err(|_| format!("the address of the database `{store}` can't be read"))?
        .ok_or_else(|| format!("no `jadpo dev` keeps the database `{store}`"))?;
    let rows = {
        use jadpo_runtime::Database;
        let runtime = jadpo_host_native::Runtime::new().map_err(|error| error.to_string())?;
        let database = url
            .open()
            .map_err(|_| format!("the database `{store}` can't be reached"))?;
        runtime
            .block_on(database.query_once(&sql, &[jadpo_std::SqlValue::Text(id.to_string())]))
            .map_err(|_| format!("the database `{store}` couldn't be read"))?
    };
    let row = rows
        .first()
        .ok_or_else(|| format!("no `{}` has the id `{id}` any more", entity.name))?;
    let mut out = Vec::new();
    for ((field, _), value) in shown.iter().zip(row) {
        let jadpo_std::SqlValue::Text(text) = value else {
            out.push((field.name.clone(), Kept::None));
            continue;
        };
        out.push((field.name.clone(), column_value(known, field, text)));
    }
    Ok(out)
}

/// Fills each record `captured` holds with the fields its reads didn't
/// give, from the local database, and gives the caller's record, as the
/// request read it or as it is stored: Err for the caller says why it
/// couldn't be read.
fn fill(
    call: &Call,
    loaded: &jadpo_db::Loaded,
    known: &Known<'_>,
    captured: &mut Captured,
) -> Option<Result<Vec<(String, Kept)>, String>> {
    let mut cache: BTreeMap<(String, String), Result<Fields, String>> = BTreeMap::new();
    let mut read = |entity: &EntityModel, id: &str| {
        cache
            .entry((entity.name.clone(), id.to_string()))
            .or_insert_with(|| stored(call, loaded, known, entity, id))
            .clone()
    };
    for (table, record) in &mut captured.records {
        let Some(entity) = known.by_table(table) else {
            continue;
        };
        let Some(id) = record.field("id").and_then(Kept::uuid).map(str::to_string) else {
            continue;
        };
        let Kept::Record { ty, fields, .. } = record else {
            continue;
        };
        // A query's output is the record only where its fields are the
        // entity's own.
        if *ty != entity.name && !ty.ends_with(&format!(".{}", entity.name)) {
            fields.retain(|(name, _)| entity.fields.iter().any(|field| field.name == *name));
        }
        if let Ok(stored) = read(entity, &id) {
            for (name, value) in stored {
                if !fields.iter().any(|(seen, _)| *seen == name) {
                    fields.push((name, value));
                }
            }
        }
    }
    let id = captured.caller_user()?.to_string();
    let Some(entity) = known.user.as_deref().and_then(|name| known.entity(name)) else {
        return Some(Err("the app has no user entity".to_string()));
    };
    if let Some((_, Kept::Record { fields, .. })) =
        captured.records.iter().find(|(table, record)| {
            *table == entity.table && record.field("id").and_then(Kept::uuid) == Some(id.as_str())
        })
    {
        return Some(Ok(fields.clone()));
    }
    Some(read(entity, &id))
}

/// A column's text as the value its field holds.
fn column_value(known: &Known<'_>, field: &FieldModel, text: &str) -> Kept {
    use jadpo_std::Builtin;
    if field.reference.is_some() {
        return Kept::Uuid(text.to_string());
    }
    if field
        .sql_type
        .as_deref()
        .is_some_and(|ty| ty.starts_with("timestamptz"))
    {
        return text
            .parse()
            .map_or(Kept::Unkept("Instant".into()), Kept::Instant);
    }
    match field.builtin {
        Some(Builtin::Bool) => Kept::Bool(text == "t" || text == "true"),
        Some(Builtin::Int) => text.parse().map_or(Kept::Unkept("Int".into()), Kept::Int),
        Some(Builtin::Decimal) => Kept::Decimal(text.to_string()),
        Some(Builtin::Uuid) => Kept::Uuid(text.to_string()),
        Some(Builtin::CalendarDate) => Kept::Written(quote(text)),
        Some(Builtin::Text | Builtin::Email | Builtin::Url) => Kept::Text(text.to_string()),
        Some(_) => Kept::Unkept("value".into()),
        None => {
            // An enum without data, stored by its variant's name, or the
            // name it was born with.
            let named = match field.ty.strip_nullable() {
                Ty::Named(name) => Some(name.clone()),
                _ => None,
            };
            let Some(name) = named else {
                return Kept::Unkept("value".into());
            };
            let Some(Def::Enum { variants }) = known.table.def(&name) else {
                return Kept::Unkept("value".into());
            };
            let variant = field
                .born_variants
                .as_ref()
                .and_then(|born| born.iter().find(|(_, stored)| stored == text))
                .map_or(text.to_string(), |(variant, _)| variant.clone());
            if variants.iter().any(|known| known.name == variant) {
                Kept::Variant {
                    ty: name,
                    name: variant,
                    fields: Vec::new(),
                }
            } else {
                Kept::Unkept("value".into())
            }
        }
    }
}

// --- writing ------------------------------------------------------------------

/// What a capture wrote.
struct Written {
    test_file: String,
    test_text: String,
    /// The test's name and the line it starts on.
    name: String,
    line: usize,
    fixtures: Vec<(String, String)>,
    /// The personal fields given generated values, `User.email`.
    personal: Vec<String>,
    /// Each operation scripted in `fakes:`.
    fakes: Vec<String>,
    /// What couldn't be copied and was left to the builder or the reader.
    left: Vec<String>,
    /// Why the caller's record wasn't read, when it wasn't.
    caller_unread: Option<String>,
}

impl Written {
    fn files(&self) -> Vec<(String, String)> {
        let mut out = self.fixtures.clone();
        out.push((self.test_file.clone(), self.test_text.clone()));
        out
    }
}

/// A record the test makes: its entity, the variable it is held in and
/// its fixture.
#[derive(Clone, Debug)]
struct Made {
    entity: String,
    id: Option<String>,
    fields: Vec<(String, Kept)>,
    variable: String,
    fixture: String,
    /// The domain its fixture is in, and whether it is called through it.
    domain: String,
    through: bool,
    /// Whether it is the caller, made as a `Principal.user`.
    caller: bool,
}

/// Writes the source of a captured test.
struct Writer<'k> {
    known: &'k Known<'k>,
    captured: &'k Captured,
    /// Each generated value given so far, for numbering.
    generated: usize,
    personal: BTreeSet<String>,
    left: Vec<String>,
    /// The `use` lines the file being written needs: module, then names.
    uses: BTreeMap<String, BTreeSet<String>>,
    /// The value generated for each keyed hash a production recording
    /// kept of personal data, so the same person's data is the same
    /// value wherever the request saw it (chunk E1b).
    by_hash: BTreeMap<String, String>,
}

const INDENT: &str = "    ";

impl<'k> Writer<'k> {
    fn new(known: &'k Known<'k>, captured: &'k Captured) -> Writer<'k> {
        Writer {
            known,
            captured,
            generated: 0,
            personal: BTreeSet::new(),
            left: Vec::new(),
            uses: BTreeMap::new(),
            by_hash: BTreeMap::new(),
        }
    }

    /// A generated value of type `ty` for the personal data a recording
    /// kept as the keyed hash `hash`: the same one for the same hash.
    fn personal_value(&mut self, hash: &str, ty: &Ty, domain: &str) -> Option<String> {
        if let Some(value) = self.by_hash.get(hash) {
            return Some(value.clone());
        }
        let value = self.generated(ty, domain)?;
        if !hash.is_empty() {
            self.by_hash.insert(hash.to_string(), value.clone());
        }
        Some(value)
    }

    fn write(
        &mut self,
        group: &jadpo_check::routes::GroupModel,
        route: &jadpo_check::routes::RouteModel,
        caller_record: Option<Result<Vec<(String, Kept)>, String>>,
        source: &Source,
    ) -> Result<Written, Box<Diagnostic>> {
        let root = &self.known.loaded.root;
        let domain = group
            .domain
            .clone()
            .ok_or_else(|| {
                Box::new(arguments(
                    format!("The route `{}` is outside every domain", route.label()),
                    "A captured test is written beside its route, with its fixtures in the route's domain, and this route's group is declared outside `domains/`.",
                    "Move the routes into a domain, then capture the request again".to_string(),
                ))
            })?;
        let test_file = group.path.replace(".jadpo", ".test.jadpo");
        let existing = std::fs::read_to_string(root.join(&test_file)).ok();
        let mut made = self.made(&domain, caller_record.as_ref());
        let caller_unread = match &caller_record {
            Some(Err(why)) => Some(why.clone()),
            _ => None,
        };
        // Each fixture's number, after the ones the domain has.
        let mut taken: BTreeMap<String, usize> = BTreeMap::new();
        for one in &mut made {
            let stem = format!("captured_{}", snake(&one.entity));
            let next = taken.entry(stem.clone()).or_insert_with(|| {
                next_number(
                    &root.join("domains").join(&one.domain).join("fixtures"),
                    &stem,
                )
            });
            one.fixture = format!("{stem}_{next}");
            *next += 1;
        }
        let ids: BTreeMap<String, usize> = made
            .iter()
            .enumerate()
            .filter_map(|(at, one)| Some((one.id.clone()?, at)))
            .collect();
        let tag = match source {
            Source::Request(_) => format!(
                "Captured from {} by jadpo test new --from",
                self.captured.request
            ),
            Source::Event(_) => format!(
                "Captured from {} by jadpo test new --from-event",
                if self.captured.request.is_empty() {
                    "a production event"
                } else {
                    self.captured.request.as_str()
                }
            ),
            Source::Recording => format!("Replayed from {} by jadpo replay", self.captured.request),
        };
        let mut fixtures = Vec::new();
        for at in 0..made.len() {
            let path = format!(
                "domains/{}/fixtures/{}.jadpo",
                made[at].domain, made[at].fixture
            );
            let text = self.fixture(&made, at, &ids, &tag);
            fixtures.push((path, text));
        }
        // The test.
        self.uses.clear();
        let base = match source {
            Source::Recording => format!("replays {}", self.captured.request),
            _ => test_name(route, self.captured),
        };
        let name = match &existing {
            Some(text) if text.contains(&format!("test \"{base}\"")) => {
                format!("{base} ({})", self.captured.request)
            }
            _ => base,
        };
        let body = self.test(route, &made, &ids, &name, &tag, &domain, source);
        let (test_text, line) = merged(existing.as_deref(), &self.uses, &body);
        Ok(Written {
            test_file,
            test_text,
            name,
            line,
            fixtures,
            personal: self.personal.iter().cloned().collect(),
            fakes: self
                .captured
                .calls
                .iter()
                .map(|(operation, _)| operation.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            left: std::mem::take(&mut self.left),
            caller_unread,
        })
    }

    /// The records the test makes, each once, those a record refers to
    /// before it: the caller first.
    fn made(
        &mut self,
        domain: &str,
        caller_record: Option<&Result<Vec<(String, Kept)>, String>>,
    ) -> Vec<Made> {
        let mut found: Vec<Made> = Vec::new();
        let user = self.known.user.clone();
        if let (Some(id), Some(user)) = (self.captured.caller_user(), user.as_deref())
            && self.known.entity(user).is_some()
        {
            let fields = match caller_record {
                Some(Ok(fields)) => fields.clone(),
                _ => vec![("id".to_string(), Kept::Uuid(id.to_string()))],
            };
            found.push(self.one(user, Some(id.to_string()), fields, domain, true));
        }
        for (table, record) in &self.captured.records {
            let Some(entity) = self.known.by_table(table) else {
                continue;
            };
            let Kept::Record { fields, .. } = record else {
                continue;
            };
            let Some(id) = record.field("id").and_then(Kept::uuid).map(str::to_string) else {
                continue;
            };
            if let Some(seen) = found
                .iter_mut()
                .find(|one| one.entity == entity.name && one.id.as_deref() == Some(id.as_str()))
            {
                // What it read first is what it saw; a later read adds
                // only the fields an earlier one didn't.
                for (name, value) in fields {
                    if !seen.fields.iter().any(|(seen, _)| seen == name) {
                        seen.fields.push((name.clone(), value.clone()));
                    }
                }
                continue;
            }
            let name = entity.name.clone();
            found.push(self.one(&name, Some(id), fields.clone(), domain, false));
        }
        // Those each refers to first.
        let mut ordered: Vec<Made> = Vec::new();
        let mut placed: BTreeSet<usize> = BTreeSet::new();
        fn place(
            at: usize,
            found: &[Made],
            known: &Known<'_>,
            placed: &mut BTreeSet<usize>,
            ordered: &mut Vec<Made>,
            depth: usize,
        ) {
            if placed.contains(&at) || depth > 32 {
                return;
            }
            placed.insert(at);
            let one = &found[at];
            if let Some(entity) = known.entity(&one.entity) {
                for field in &entity.fields {
                    let Some(reference) = &field.reference else {
                        continue;
                    };
                    let Some(Kept::Uuid(target)) = one
                        .fields
                        .iter()
                        .find(|(name, _)| *name == field.name)
                        .map(|(_, value)| value)
                    else {
                        continue;
                    };
                    if let Some(other) = found.iter().position(|other| {
                        other.entity == reference.target
                            && other.id.as_deref() == Some(target.as_str())
                    }) {
                        place(other, found, known, placed, ordered, depth + 1);
                    }
                }
            }
            ordered.push(one.clone());
        }
        for at in 0..found.len() {
            place(at, &found, self.known, &mut placed, &mut ordered, 0);
        }
        // Each one's variable, numbered by entity.
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for one in &mut ordered {
            let count = counts.entry(one.entity.clone()).or_insert(0);
            *count += 1;
            one.variable = format!("{}_{count}", snake(&one.entity));
        }
        ordered
    }

    fn one(
        &self,
        entity: &str,
        id: Option<String>,
        fields: Vec<(String, Kept)>,
        domain: &str,
        caller: bool,
    ) -> Made {
        // Its fixture is in the route's domain when it can make the
        // entity there; otherwise in the entity's own, offered to the
        // route's.
        let (home, through) = match self.known.module(entity) {
            Some((home, _, public)) if home != domain && !public => (home, true),
            _ => (domain.to_string(), false),
        };
        Made {
            entity: entity.to_string(),
            id,
            fields,
            variable: String::new(),
            fixture: String::new(),
            domain: home,
            through,
            caller,
        }
    }

    /// The fixture that makes `made[at]`.
    fn fixture(
        &mut self,
        made: &[Made],
        at: usize,
        ids: &BTreeMap<String, usize>,
        tag: &str,
    ) -> String {
        self.uses.clear();
        let one = &made[at];
        let entity = self.known.entity(&one.entity).cloned();
        let mut params: Vec<(String, String)> = Vec::new();
        let mut lines: Vec<String> = Vec::new();
        let mut notes: Vec<String> = Vec::new();
        self.import(&one.entity, &one.domain);
        if let Some(entity) = &entity {
            for field in &entity.fields {
                if field.name == "id" || field.generated.is_some() {
                    continue;
                }
                let Some(value) = one
                    .fields
                    .iter()
                    .find(|(name, _)| *name == field.name)
                    .map(|(_, value)| value)
                else {
                    continue;
                };
                if self.known.personal(&entity.name, &field.name, &field.ty) {
                    self.personal
                        .insert(format!("{}.{}", entity.name, field.name));
                    // A recording's keyed hash is given the value the rest
                    // of the request gets for it; otherwise the builder
                    // makes a value of its own.
                    if let Kept::Personal(hash) = value
                        && let Some(text) = self.personal_value(hash, &field.ty, &one.domain)
                    {
                        lines.push(format!("{}: {text}", field.name));
                    }
                    continue;
                }
                if let Some(reference) = &field.reference {
                    let linked = value
                        .uuid()
                        .and_then(|target| ids.get(target))
                        .map(|other| &made[*other])
                        .filter(|other| other.entity == reference.target);
                    match linked {
                        Some(other) => {
                            if !params.iter().any(|(name, _)| *name == other.variable) {
                                let ty = if other.caller {
                                    "Principal.user".to_string()
                                } else {
                                    self.import(&other.entity, &one.domain);
                                    other.entity.clone()
                                };
                                params.push((other.variable.clone(), ty));
                            }
                            lines.push(format!("{}: {}.id", field.name, other.variable));
                        }
                        None if *value == Kept::None => {}
                        None => notes.push(format!(
                            "`{}` referred to a record the request didn't read: the builder makes one",
                            field.name
                        )),
                    }
                    continue;
                }
                match self.literal(value, Some(&field.ty), &one.domain, 1) {
                    Some(text) => lines.push(format!("{}: {text}", field.name)),
                    None => {
                        notes.push(format!(
                            "`{}` held a value a test can't write: the builder makes one",
                            field.name
                        ));
                        self.left.push(format!("{}.{}", entity.name, field.name));
                    }
                }
            }
        }
        let mut text = String::new();
        let uses = std::mem::take(&mut self.uses);
        for (module, names) in &uses {
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            text.push_str(&format!("use {module} {{ {} }}\n", names.join(", ")));
        }
        if !uses.is_empty() {
            text.push('\n');
        }
        let what = if one.caller {
            format!("the {} it ran as", snake(&one.entity).replace('_', " "))
        } else {
            format!("a {} it read", snake(&one.entity).replace('_', " "))
        };
        text.push_str(&format!("/// {tag}: {what}.\n"));
        let public = if one.through { "public " } else { "" };
        let params_text: Vec<String> = params
            .iter()
            .map(|(name, ty)| format!("{name}: {ty}"))
            .collect();
        let returns = if one.caller {
            "Principal.user"
        } else {
            one.entity.as_str()
        };
        text.push_str(&format!(
            "{public}fixture {}({}) -> {returns} {{\n",
            one.fixture,
            params_text.join(", ")
        ));
        for note in &notes {
            text.push_str(&format!("{INDENT}// {note}\n"));
        }
        let builder = if lines.is_empty() {
            format!("make.{} {{}}", one.entity)
        } else {
            let mut builder = format!("make.{} {{\n", one.entity);
            for line in &lines {
                builder.push_str(&format!("{INDENT}{INDENT}{line}\n"));
            }
            builder.push_str(&format!("{INDENT}}}"));
            builder
        };
        if one.caller {
            text.push_str(&format!(
                "{INDENT}var {}: {} = {builder}\n",
                snake(&one.entity),
                one.entity
            ));
            text.push_str(&format!(
                "{INDENT}return Principal.user({})\n",
                snake(&one.entity)
            ));
        } else {
            text.push_str(&format!("{INDENT}return {builder}\n"));
        }
        text.push_str("}\n");
        formatted(text)
    }

    /// The test's own source, from its doc line to its closing brace.
    #[allow(clippy::too_many_arguments)]
    fn test(
        &mut self,
        route: &jadpo_check::routes::RouteModel,
        made: &[Made],
        ids: &BTreeMap<String, usize>,
        name: &str,
        tag: &str,
        domain: &str,
        source: &Source,
    ) -> String {
        let mut out = format!("/// {tag}.\ntest \"{}\" {{\n", escape(name));
        let mut settings = false;
        if let Some(at) = &self.captured.at {
            out.push_str(&format!("{INDENT}clock: {}\n", quote(at)));
            settings = true;
        }
        // Each provider call's answer, in the order the request received
        // them.
        let mut scripted: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut order: Vec<String> = Vec::new();
        for (operation, answer) in &self.captured.calls {
            let written = match answer {
                Err(condition) => Some(condition.clone()),
                Ok(Kept::Unit) => None,
                Ok(value) => self.literal(value, None, domain, 3),
            };
            let Some(written) = written else {
                continue;
            };
            if !order.contains(operation) {
                order.push(operation.clone());
                // Its connection, which the app declares.
                if let Some((connection, _)) = operation.split_once('.') {
                    self.uses
                        .entry("app".to_string())
                        .or_default()
                        .insert(connection.to_string());
                }
            }
            scripted.entry(operation.clone()).or_default().push(written);
        }
        if !order.is_empty() {
            out.push_str(&format!("{INDENT}fakes: {{\n"));
            for operation in &order {
                let answers = &scripted[operation];
                out.push_str(&format!(
                    "{INDENT}{INDENT}{operation}: [{}]\n",
                    answers.join(", ")
                ));
            }
            out.push_str(&format!("{INDENT}}}\n"));
            settings = true;
        }
        if settings {
            out.push('\n');
        }
        if let Source::Event(_) = source {
            out.push_str(&format!(
                "{INDENT}// A production event keeps no records: make the ones this request\n{INDENT}// read here, with builders or fixtures, and give their ids below.\n"
            ));
        }
        for one in made {
            let fixture = if one.through {
                self.uses.entry(one.domain.clone()).or_default();
                format!("{}.{}", one.domain, one.fixture)
            } else {
                self.uses
                    .entry(format!("{}/fixtures", one.domain))
                    .or_default()
                    .insert(one.fixture.clone());
                one.fixture.clone()
            };
            let args: Vec<String> = self
                .references(one, made, ids)
                .into_iter()
                .map(|other| made[other].variable.clone())
                .collect();
            let ty = if one.caller {
                "Principal.user".to_string()
            } else {
                self.import(&one.entity, domain);
                one.entity.clone()
            };
            out.push_str(&format!(
                "{INDENT}var {}: {ty} = {fixture}({})\n",
                one.variable,
                args.join(", ")
            ));
        }
        out.push_str(&format!("{INDENT}var response: Response = request {{\n"));
        out.push_str(&format!(
            "{INDENT}{INDENT}method: HttpMethod.{}\n",
            route.method.word().to_ascii_lowercase()
        ));
        out.push_str(&format!("{INDENT}{INDENT}path: {}\n", quote(&route.path())));
        let params: Vec<(String, Ty)> = route
            .params()
            .map(|(name, ty)| (name.to_string(), ty.clone()))
            .collect();
        if !params.is_empty() {
            out.push_str(&format!("{INDENT}{INDENT}params: {{\n"));
            for (name, ty) in &params {
                let kept = self
                    .captured
                    .params
                    .iter()
                    .find(|(param, _)| param == name)
                    .map(|(_, value)| value.clone());
                let value = match kept {
                    Some(value) => match value.uuid().and_then(|id| ids.get(id)) {
                        Some(other) => format!("{}.id", made[*other].variable),
                        None => self
                            .literal(&value, Some(ty), domain, 3)
                            .unwrap_or_else(|| {
                                self.generated(ty, domain)
                                    .unwrap_or_else(|| "none".to_string())
                            }),
                    },
                    None => match self.captured.internal.get(name) {
                        Some(logged) => quote(logged),
                        None => self
                            .generated(ty, domain)
                            .unwrap_or_else(|| "none".to_string()),
                    },
                };
                out.push_str(&format!("{INDENT}{INDENT}{INDENT}{name}: {value}\n"));
            }
            out.push_str(&format!("{INDENT}{INDENT}}}\n"));
        }
        match made.iter().find(|one| one.caller) {
            Some(caller) => out.push_str(&format!("{INDENT}{INDENT}as: {}\n", caller.variable)),
            None => match (source, self.captured.caller.as_deref()) {
                (Source::Event(_), _)
                    if route.authentication != jadpo_std::http::Authentication::Public => out.push_str(&format!(
                    "{INDENT}{INDENT}// The event doesn't say who called: give `as:` the caller this route needs.\n"
                )),
                (Source::Request(_), Some(caller)) => out.push_str(&format!(
                    "{INDENT}{INDENT}// It ran as {}: give `as:` that caller.\n",
                    caller.split_once(' ').map_or(caller, |(kind, _)| kind)
                )),
                _ => {}
            },
        }
        if let Some(input) = &route.input {
            let written = match &self.captured.input {
                Some(value) => self.literal(value, Some(&Ty::Named(input.clone())), domain, 2),
                None => self.generated(&Ty::Named(input.clone()), domain),
            };
            match written {
                Some(written) => {
                    out.push_str(&format!("{INDENT}{INDENT}input: {written}\n"));
                }
                None => out.push_str(&format!(
                    "{INDENT}{INDENT}// Give `input:` the `{input}` this request sent.\n"
                )),
            }
        }
        out.push_str(&format!("{INDENT}}}\n"));
        let observed = match (&self.captured.code, &self.captured.site) {
            (Some(code), Some(site)) => {
                format!("{} {code}, raised at {site}", self.captured.status)
            }
            (Some(code), None) => format!("{} {code}", self.captured.status),
            (None, _) => self.captured.status.to_string(),
        };
        out.push_str(&format!("{INDENT}// observed: {observed}\n"));
        out.push_str(&format!(
            "{INDENT}assert response.status == {}\n",
            self.captured.status
        ));
        match &self.captured.code {
            Some(code) => out.push_str(&format!(
                "{INDENT}assert response.code == {}\n",
                quote(code)
            )),
            None => out.push_str(&format!("{INDENT}assert response.code == none\n")),
        }
        out.push_str("}\n");
        out
    }

    /// The records `one`'s fixture takes: each it refers to that the test
    /// makes.
    fn references(&self, one: &Made, made: &[Made], ids: &BTreeMap<String, usize>) -> Vec<usize> {
        let mut out = Vec::new();
        let Some(entity) = self.known.entity(&one.entity) else {
            return out;
        };
        for field in &entity.fields {
            let Some(reference) = &field.reference else {
                continue;
            };
            if self.known.personal(&entity.name, &field.name, &field.ty) {
                continue;
            }
            let Some(target) = one
                .fields
                .iter()
                .find(|(name, _)| *name == field.name)
                .and_then(|(_, value)| value.uuid())
            else {
                continue;
            };
            if let Some(other) = ids.get(target)
                && made[*other].entity == reference.target
                && !out.contains(other)
            {
                out.push(*other);
            }
        }
        out
    }

    /// Adds the `use` line `name` needs, from a file in `domain`.
    fn import(&mut self, name: &str, domain: &str) {
        let _ = domain;
        if let Some((home, folder, _)) = self.known.module(name) {
            self.uses
                .entry(format!("{home}/{folder}"))
                .or_default()
                .insert(name.to_string());
        }
    }

    /// The name a value's type is written by, and imported by: an app's
    /// type by its own name, a package's through its package.
    fn type_name(&mut self, ty: &str, domain: &str) -> String {
        if let Some((package, _)) = ty.split_once('.')
            && let Some(module) = self.known.packages.get(package)
        {
            self.uses.entry(module.clone()).or_default();
            return ty.to_string();
        }
        // A package's type, which a value names by its own name: written
        // through its package.
        let package = self.known.declared.get(ty).and_then(|symbols| {
            symbols.iter().find_map(|symbol| {
                self.known
                    .packages
                    .iter()
                    .find(|(_, module)| symbol.path.starts_with(&format!("{module}/")))
                    .map(|(code, module)| (code.clone(), module.clone()))
            })
        });
        let in_domain = self.known.declared.get(ty).is_some_and(|symbols| {
            symbols
                .iter()
                .any(|symbol| symbol.path.starts_with("domains/"))
        });
        if let (Some((code, module)), false) = (package, in_domain) {
            self.uses.entry(module).or_default();
            return format!("{code}.{ty}");
        }
        if self.known.declared.contains_key(ty) {
            self.import(ty, domain);
            return ty.to_string();
        }
        // A domain's private type whose name another declares too.
        if let Some((_, bare)) = ty.split_once('.')
            && self.known.declared.contains_key(bare)
        {
            self.import(bare, domain);
            return bare.to_string();
        }
        ty.to_string()
    }

    /// `value` as source, `expected` its type where known, indented for
    /// `depth` levels; `None` for a value a test can't write.
    fn literal(
        &mut self,
        value: &Kept,
        expected: Option<&Ty>,
        domain: &str,
        depth: usize,
    ) -> Option<String> {
        Some(match value {
            Kept::None => "none".to_string(),
            Kept::Unit => return None,
            Kept::Personal(hash) => {
                return expected.and_then(|ty| self.personal_value(hash, ty, domain));
            }
            Kept::Bool(bool) => bool.to_string(),
            Kept::Int(int) => int.to_string(),
            Kept::Decimal(decimal) => decimal.clone(),
            Kept::Text(text) => quote(text),
            Kept::Uuid(uuid) => quote(uuid),
            Kept::Instant(ms) => quote(&jadpo_std::format_instant(*ms)),
            Kept::Date(days) => quote(&jadpo_std::format_date(*days)),
            Kept::Duration(ms) => format!("{ms}ms"),
            Kept::Written(text) => text.clone(),
            Kept::List(items) | Kept::Set(items) => {
                let inner = expected.and_then(|ty| match ty.strip_nullable() {
                    Ty::List(inner) | Ty::Set(inner) => Some((**inner).clone()),
                    _ => None,
                });
                let mut out = Vec::new();
                for item in items {
                    out.push(self.literal(item, inner.as_ref(), domain, depth)?);
                }
                format!("[{}]", out.join(", "))
            }
            Kept::Variant { ty, name, fields } => {
                if !fields.is_empty() {
                    return None;
                }
                format!("{}.{name}", self.type_name(ty, domain))
            }
            Kept::Record {
                ty,
                fields,
                omitted,
            } => {
                let written = self.type_name(ty, domain);
                let host = self.known.host(ty);
                let pad = INDENT.repeat(depth + 1);
                let mut out = format!("{written} {{\n");
                for (name, value) in fields {
                    if omitted.contains(name) {
                        continue;
                    }
                    let declared = self.known.field_type(&host, name);
                    let personal = declared
                        .as_ref()
                        .is_some_and(|declared| self.known.personal(&host, name, declared))
                        || self.known.marks.mark(&host, name).is_some();
                    let required = declared
                        .as_ref()
                        .is_some_and(|declared| !matches!(declared, Ty::Nullable(_)));
                    let text = if *value == Kept::None && required && !personal {
                        // A field the code didn't read, which wasn't decoded:
                        // any value of its type does.
                        declared
                            .as_ref()
                            .and_then(|declared| self.generated(declared, domain))
                    } else if personal || matches!(value, Kept::Secret(_)) {
                        if personal {
                            self.personal.insert(format!(
                                "{}.{name}",
                                host.rsplit('.').next().unwrap_or(&host)
                            ));
                        }
                        match value {
                            Kept::None => Some("none".to_string()),
                            Kept::Secret(kind) => Some(self.secret(kind)),
                            Kept::Personal(hash) => declared
                                .as_ref()
                                .and_then(|declared| self.personal_value(hash, declared, domain)),
                            _ => declared
                                .as_ref()
                                .and_then(|declared| self.generated(declared, domain)),
                        }
                    } else {
                        self.literal(value, declared.as_ref(), domain, depth + 1)
                    };
                    match text {
                        Some(text) => out.push_str(&format!("{pad}{name}: {text}\n")),
                        None => {
                            out.push_str(&format!(
                                "{pad}// Give `{name}`: its value can't be copied into a test.\n"
                            ));
                            self.left.push(format!(
                                "{}.{name}",
                                host.rsplit('.').next().unwrap_or(&host)
                            ));
                        }
                    }
                }
                out.push_str(&format!("{}}}", INDENT.repeat(depth)));
                out
            }
            Kept::Secret(kind) => self.secret(kind),
            Kept::Unkept(_) => return None,
        })
    }

    /// A made-up value for a secret, which is never kept.
    fn secret(&mut self, kind: &str) -> String {
        self.generated += 1;
        self.personal.insert(format!("a {kind}"));
        quote(&format!(
            "captured-{}-{}",
            snake(kind).replace('_', "-"),
            self.generated
        ))
    }

    /// A generated value of type `ty` in place of personal data, keeping
    /// its rules where they say how long it is; `None` for a type this
    /// can't make a value of, such as text that must match a pattern.
    fn generated(&mut self, ty: &Ty, domain: &str) -> Option<String> {
        self.generated += 1;
        let n = self.generated;
        self.generate(ty, domain, n, jadpo_std::Rules::default(), 0)
    }

    fn generate(
        &mut self,
        ty: &Ty,
        domain: &str,
        n: usize,
        mut rules: jadpo_std::Rules,
        depth: usize,
    ) -> Option<String> {
        use jadpo_std::Builtin;
        if depth > 8 {
            return None;
        }
        match ty {
            Ty::Nullable(inner) => self.generate(inner, domain, n, rules, depth + 1),
            Ty::List(_) | Ty::Set(_) => Some("[]".to_string()),
            Ty::Field(host, path) => {
                let declared = self.known.table.field(host, path)?.declared.clone();
                if let Some(def) = self.known.table.field(host, path) {
                    merge(&mut rules, &def.rules);
                }
                self.generate(&declared, domain, n, rules, depth + 1)
            }
            Ty::Prim(prim) => {
                if rules.pattern.is_some() {
                    return None;
                }
                Some(match prim {
                    Builtin::Email => quote(&format!("person-{n}@example.test")),
                    Builtin::Text => quote(&sized(&format!("Captured {n}"), &rules)),
                    Builtin::Int => rules
                        .min
                        .as_ref()
                        .map_or("0".to_string(), |min| min.to_string()),
                    Builtin::Decimal => rules
                        .min
                        .as_ref()
                        .map_or("0".to_string(), |min| min.to_string()),
                    Builtin::Bool => "false".to_string(),
                    Builtin::Uuid => quote(&format!("00000000-0000-4000-8000-{n:012}")),
                    Builtin::Url => quote(&format!("https://example.test/{n}")),
                    Builtin::Instant => self
                        .captured
                        .at
                        .as_deref()
                        .map_or_else(|| "clock.now".to_string(), quote),
                    Builtin::CalendarDate => quote(
                        self.captured
                            .at
                            .as_deref()
                            .and_then(|at| at.get(..10))
                            .unwrap_or("2000-01-01"),
                    ),
                    _ => return None,
                })
            }
            Ty::Named(name) => match name.as_str() {
                "PhoneNumber" => Some(quote(&format!("+44 7700 900{:03}", n % 1000))),
                "PersonName" => Some(quote(&format!("Person {n}"))),
                "GivenName" => Some(quote("Person")),
                "FamilyName" => Some(quote(&format!("Example {n}"))),
                "EmailWithName" => Some(quote(&format!("Person {n} <person-{n}@example.test>"))),
                _ => match self.known.table.def(name)?.clone() {
                    Def::Scalar { parent, rules: own } => {
                        merge(&mut rules, &own);
                        self.generate(&parent, domain, n, rules, depth + 1)
                    }
                    Def::Enum { variants } => {
                        let first = variants.iter().find(|variant| variant.fields.is_none())?;
                        let written = self.type_name(name, domain);
                        Some(format!("{written}.{}", first.name))
                    }
                    Def::Fields { fields, .. } => {
                        let written = self.type_name(name, domain);
                        let pad = INDENT.repeat(3);
                        let mut out = format!("{written} {{\n");
                        for field in fields {
                            if field.optional || matches!(field.declared, Ty::Nullable(_)) {
                                continue;
                            }
                            let mut own = jadpo_std::Rules::default();
                            merge(&mut own, &field.rules);
                            let value =
                                self.generate(&field.declared, domain, n, own, depth + 1)?;
                            out.push_str(&format!("{pad}{}: {value}\n", field.name));
                        }
                        out.push_str(&format!("{}}}", INDENT.repeat(2)));
                        Some(out)
                    }
                    Def::Format { .. } | Def::Channel => None,
                },
            },
            _ => None,
        }
    }
}

/// Adds the length and bounds `from` gives to `rules`, where `rules` says
/// nothing of its own.
fn merge(rules: &mut jadpo_std::Rules, from: &jadpo_std::Rules) {
    rules.min_length = rules.min_length.or(from.min_length);
    rules.max_length = rules.max_length.or(from.max_length);
    rules.pattern = rules.pattern.clone().or_else(|| from.pattern.clone());
    rules.min = rules.min.or(from.min);
}

/// `text`, cut or filled to the lengths `rules` allows.
fn sized(text: &str, rules: &jadpo_std::Rules) -> String {
    let mut out: String = text.to_string();
    if let Some(max) = rules.max_length {
        out = out
            .chars()
            .take(usize::try_from(max).unwrap_or(usize::MAX))
            .collect();
    }
    if let Some(min) = rules.min_length {
        while (out.chars().count() as u64) < min {
            out.push('x');
        }
    }
    out
}

/// The test's sentence: the route and what it answered.
fn test_name(route: &jadpo_check::routes::RouteModel, captured: &Captured) -> String {
    match &captured.code {
        Some(code) => format!("{} answers {} {code}", route.label(), captured.status),
        None => format!("{} answers {}", route.label(), captured.status),
    }
}

/// The next number after each `<stem>_<n>` fixture in `folder`.
fn next_number(folder: &Path, stem: &str) -> usize {
    let mut most = 0;
    if let Ok(entries) = std::fs::read_dir(folder) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if let Some(number) = name
                .strip_suffix(".jadpo")
                .and_then(|name| name.strip_prefix(&format!("{stem}_")))
                .and_then(|number| number.parse::<usize>().ok())
            {
                most = most.max(number);
            }
        }
    }
    most + 1
}

/// `name` in lower_snake_case: `todo_item` from `TodoItem`.
fn snake(name: &str) -> String {
    let mut out = String::new();
    for (at, c) in name.chars().enumerate() {
        if c.is_uppercase() {
            if at > 0 {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

fn quote(text: &str) -> String {
    format!("\"{}\"", escape(text))
}

/// `text` as the formatter writes it, or as it is when it doesn't parse.
fn formatted(text: String) -> String {
    jadpo_fmt::format_file(&text).unwrap_or(text)
}

/// The test file with `body` added: after what `existing` holds, its `use`
/// lines joined with those `uses` needs; and the line `body`'s test starts
/// on.
fn merged(
    existing: Option<&str>,
    uses: &BTreeMap<String, BTreeSet<String>>,
    body: &str,
) -> (String, usize) {
    let mut lines: Vec<String> = existing
        .map(|text| text.lines().map(str::to_string).collect())
        .unwrap_or_default();
    for (module, names) in uses {
        let prefix = format!("use {module}");
        let found = lines.iter().position(|line| {
            line.starts_with(&prefix)
                && line[prefix.len()..].chars().next().is_none_or(|c| c == ' ')
        });
        match found {
            Some(at) => {
                let line = &lines[at];
                if names.is_empty() {
                    continue;
                }
                let mut held: BTreeSet<String> = line
                    .split_once('{')
                    .and_then(|(_, rest)| rest.split_once('}'))
                    .map(|(inside, _)| {
                        inside
                            .split(',')
                            .map(|name| name.trim().to_string())
                            .filter(|name| !name.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                held.extend(names.iter().cloned());
                let held: Vec<String> = held.into_iter().collect();
                lines[at] = format!("{prefix} {{ {} }}", held.join(", "));
            }
            None => {
                let line = if names.is_empty() {
                    prefix.clone()
                } else {
                    let names: Vec<&str> = names.iter().map(String::as_str).collect();
                    format!("{prefix} {{ {} }}", names.join(", "))
                };
                let after = lines.iter().rposition(|line| line.starts_with("use "));
                match after {
                    Some(at) => lines.insert(at + 1, line),
                    None => {
                        let blank = !lines.is_empty();
                        lines.insert(0, line);
                        if blank {
                            lines.insert(1, String::new());
                        }
                    }
                }
            }
        }
    }
    let mut text = lines.join("\n");
    if !text.is_empty() {
        let trimmed = text.trim_end().len();
        text.truncate(trimmed);
        text.push_str("\n\n");
    }
    text.push_str(body);
    let text = formatted(text);
    let marker = body.lines().nth(1).unwrap_or_default().trim().to_string();
    let line = text
        .lines()
        .position(|line| line.trim() == marker)
        .map_or(1, |at| at + 1);
    (text, line)
}

// --- the screen ---------------------------------------------------------------

fn reply(
    call: &Call,
    root: &Path,
    captured: &Captured,
    written: &Written,
    source: &Source,
) -> Reply {
    let mut rows: Vec<(String, String)> =
        vec![("test".to_string(), format!("\"{}\"", written.name))];
    match source {
        Source::Request(_) => rows.push((
            "replays".to_string(),
            format!(
                "{}  {}",
                captured.request,
                [
                    Some(captured.route.clone()),
                    Some(captured.status.to_string()),
                    captured.code.clone(),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ")
            ),
        )),
        Source::Event(_) | Source::Recording => rows.push((
            "replays".to_string(),
            format!(
                "{} {}{}",
                captured.event.as_deref().unwrap_or("event"),
                captured.route,
                captured
                    .code
                    .as_deref()
                    .map(|code| format!(" {} {code}", captured.status))
                    .unwrap_or_default()
            ),
        )),
    }
    match (source, written.fixtures.as_slice()) {
        (Source::Event(_), _) => rows.push((
            "fixtures".to_string(),
            "none: an event keeps no records, so make the ones it read".to_string(),
        )),
        (_, []) => rows.push((
            "fixtures".to_string(),
            "none: it read no records".to_string(),
        )),
        (_, fixtures) => {
            for (at, (path, _)) in fixtures.iter().enumerate() {
                rows.push((
                    if at == 0 {
                        "fixtures".to_string()
                    } else {
                        String::new()
                    },
                    path.clone(),
                ));
            }
        }
    }
    if !written.personal.is_empty() {
        rows.push((
            "personal".to_string(),
            format!("generated in place of {}", written.personal.join(", ")),
        ));
    }
    if !written.fakes.is_empty() {
        rows.push(("fakes".to_string(), written.fakes.join(", ")));
    }
    if let Some(why) = &written.caller_unread {
        rows.push((
            "caller".to_string(),
            format!("made by the builder: its record couldn't be read, as {why}"),
        ));
    }
    if captured.records_dropped {
        rows.push((
            "records".to_string(),
            if captured.records.len() < jadpo_runtime::timeline::MOST_RECORDS {
                "not each one it changed could be kept; give the rest".to_string()
            } else {
                format!(
                    "the first {} it read; give the rest",
                    jadpo_runtime::timeline::MOST_RECORDS
                )
            },
        ));
    }
    if !written.left.is_empty() {
        rows.push(("give".to_string(), written.left.join(", ")));
    }
    let mut screen = Screen::new();
    screen.push(Block::Status {
        outcome: Outcome::Success,
        text: format!("Wrote {}", written.test_file),
        rows,
    });
    // What the written files don't check for, said as `jadpo check` says it.
    let mut diagnostics = Vec::new();
    let mut sources = BTreeMap::new();
    let wrote: BTreeSet<String> = written.files().into_iter().map(|(path, _)| path).collect();
    if let Ok(checked) = crate::check::checked_before(call, root, crate::check::JudgedOn::Today) {
        for diagnostic in checked.diagnostics {
            if diagnostic
                .primary
                .as_ref()
                .is_some_and(|label| wrote.contains(&label.span.path))
            {
                diagnostics.push(diagnostic);
            }
        }
        sources = jadpo_db::source_texts(&checked.loaded.db, checked.loaded.project)
            .into_iter()
            .filter(|(path, _)| wrote.contains(path))
            .collect();
    }
    let rerun = format!("jadpo test {}:{}", written.test_file, written.line);
    let data = Json::object([
        ("file", written.test_file.as_str().into()),
        ("test", written.name.as_str().into()),
        ("line", Json::Int(written.line as i64)),
        ("request", captured.request.as_str().into()),
        ("route", captured.route.as_str().into()),
        ("status", Json::Int(i64::from(captured.status))),
        (
            "code",
            captured.code.as_deref().map_or(Json::Null, Json::from),
        ),
        (
            "fixtures",
            Json::array(
                written
                    .fixtures
                    .iter()
                    .map(|(path, _)| Json::from(path.as_str())),
            ),
        ),
        (
            "personal",
            Json::array(
                written
                    .personal
                    .iter()
                    .map(|field| Json::from(field.as_str())),
            ),
        ),
        (
            "fakes",
            Json::array(written.fakes.iter().map(|fake| Json::from(fake.as_str()))),
        ),
        (
            "give",
            Json::array(written.left.iter().map(|field| Json::from(field.as_str()))),
        ),
        ("rerun", rerun.as_str().into()),
    ]);
    if diagnostics.is_empty() {
        screen.push(Block::hint(
            rerun,
            "runs it; change its assertion to what should happen, watch it fail, then fix the code",
        ));
        return Reply::screen(screen, data);
    }
    for diagnostic in &diagnostics {
        screen.push(Block::diagnostic_from(diagnostic, &sources, None));
    }
    let count = diagnostics.len();
    screen.push(Block::Summary {
        outcome: Outcome::Failure,
        headline: "test new failed".to_string(),
        facts: vec![jadpo_term::Fact::problem(format!(
            "{count} {} in what it wrote",
            if count == 1 { "error" } else { "errors" }
        ))],
        plain: None,
    });
    Reply::Report {
        screen,
        data,
        diagnostics,
        sources,
    }
}
