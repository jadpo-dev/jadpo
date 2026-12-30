//! Finding a deployable's events in log text (area 14, "`jadpo incident`";
//! area 17, "Production incidents after the code has changed").
//!
//! The text comes from production, pasted or piped in, so it is read as
//! untrusted: nothing in it is run, opened or followed, and every value
//! the command keeps from it is checked against the form the runtime
//! writes (a build id, a commit, a `.jadpo` file and line, a label), so
//! nothing else, such as a terminal's escape sequence or a path outside
//! the project, ever reaches the screen, git or the disk. A value of the
//! wrong form is left out, as if the event hadn't carried it.
//!
//! An event is a JSON object whose `event` is `operation.failed` or
//! `failure.rejected`, found wherever it sits: a line of its own, after a
//! timestamp or a platform's prefix, nested in a platform's record (a
//! Workers log's `source`, `wrangler tail`'s `logs[].message[]`), as a
//! string of JSON inside one, or escaped inside a line that isn't JSON at
//! all. The same event found twice is kept once.

use serde_json::{Map, Value};

/// The most text read: a log export larger than this is cut to the part
/// it needs.
pub const MAX_INPUT: usize = 64 << 20;

/// The most events kept from one text.
pub const MAX_EVENTS: usize = 10_000;

/// How deeply a platform's records are searched for an event.
const MAX_DEPTH: usize = 8;

/// The most places on one line an object is looked for.
const MAX_TRIES: usize = 64;

/// The longest value kept from a field.
const MAX_VALUE: usize = 300;

/// What ended the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// `operation.failed`: a fault, or a 500 the runtime answered.
    Fault,
    /// `failure.rejected`: a failure the app declares.
    Failure,
}

impl Kind {
    pub fn event(self) -> &'static str {
        match self {
            Kind::Fault => "operation.failed",
            Kind::Failure => "failure.rejected",
        }
    }
}

/// A frame of a stack, innermost first.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Frame {
    /// A `.jadpo` place and the callable there.
    Place(Place),
    /// The runtime's own code: `runtime: store`.
    Runtime(String),
    /// Frames the log counted rather than listed.
    More(u64),
}

/// A `.jadpo` file and line, and the callable that was there.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place {
    /// Project-relative, ending `.jadpo`.
    pub file: String,
    pub line: u32,
    /// `action price_line`, `route POST /orders`.
    pub label: String,
    /// How many frames it stands for, as a recursion is logged.
    pub repeats: u64,
}

impl Place {
    /// The label's kind: `action`, `route`.
    pub fn kind(&self) -> &str {
        self.label.split(' ').next().unwrap_or_default()
    }

    /// The label without its kind: `price_line`, `POST /orders`.
    pub fn name(&self) -> &str {
        self.label
            .split_once(' ')
            .map_or(self.label.as_str(), |(_, name)| name)
    }
}

/// One event, as much of it as is of the right form.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Event {
    pub kind: Kind,
    /// A fault's classification or a failure's code.
    pub code: String,
    /// The request's id.
    pub request: Option<String>,
    /// `POST /orders`; for a page's fault, the route it called.
    pub route: Option<String>,
    /// The page's own address, `POST /repairs/{repair_id}`, when a page's
    /// request went wrong (area 17, "A page's report"; chunk PG12).
    pub page: Option<String>,
    /// Innermost first. A failure's is its site, then the callables it
    /// travelled through, which its trace names without places.
    pub stack: Vec<Frame>,
    /// A failure's callables, innermost first, as its trace names them.
    pub trace: Vec<String>,
    pub build: Option<String>,
    pub commit: Option<String>,
    pub modified: Option<bool>,
    pub compiler: Option<String>,
    pub deployable: Option<String>,
    pub target: Option<String>,
    pub connection: Option<String>,
    /// The way the request went through the build, as a number that
    /// decodes against that build alone: decimal digits.
    pub path: Option<String>,
    /// The path's key, the same in any build: `pk_` and sixteen hex
    /// digits.
    pub path_key: Option<String>,
    /// A failure's kind: `not_found`, `conflict`.
    pub failure_kind: Option<String>,
    /// Whether policy concealed the record a failure was raised for, which
    /// its internal fields say as `concealed_by: "policy"` (area 4,
    /// "Concealing records"): what `jadpo why` explains of it (chunk E3).
    pub concealed: bool,
}

impl Event {
    /// The innermost `.jadpo` frame.
    pub fn place(&self) -> Option<&Place> {
        self.stack.iter().find_map(|frame| match frame {
            Frame::Place(place) => Some(place),
            _ => None,
        })
    }

    /// The runtime's frame, when the fault happened in its own code.
    pub fn runtime(&self) -> Option<&str> {
        match self.stack.first() {
            Some(Frame::Runtime(component)) => Some(component),
            _ => None,
        }
    }
}

/// Every event in `text`, in the order they come, each once.
pub fn find(text: &str) -> Vec<Event> {
    let mut found = Found::default();
    let trimmed = text.trim();
    // A whole document: an exported list of records, or one event
    // printed over several lines.
    if trimmed.starts_with(['{', '['])
        && let Ok(value) = serde_json::from_str::<Value>(trimmed)
    {
        found.visit(&value, 0);
    }
    if found.events.is_empty() {
        for line in text.lines() {
            if found.full() {
                break;
            }
            if line.contains("event") {
                found.scan(line, 0);
            }
        }
    }
    found.events
}

#[derive(Default)]
struct Found {
    events: Vec<Event>,
}

impl Found {
    fn full(&self) -> bool {
        self.events.len() >= MAX_EVENTS
    }

    fn keep(&mut self, event: Event) {
        if !self.full() && !self.events.contains(&event) {
            self.events.push(event);
        }
    }

    /// Each JSON object on `line`, wherever it starts.
    fn scan(&mut self, line: &str, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let mut from = 0;
        let mut tries = 0;
        while tries < MAX_TRIES && !self.full() {
            let Some(at) = line[from..].find('{') else {
                break;
            };
            tries += 1;
            let start = from + at;
            let mut stream =
                serde_json::Deserializer::from_str(&line[start..]).into_iter::<Value>();
            match stream.next() {
                Some(Ok(value)) => {
                    self.visit(&value, depth);
                    from = start + stream.byte_offset().max(1);
                }
                _ => from = start + 1,
            }
            if from >= line.len() {
                break;
            }
        }
        // An event escaped inside text that isn't JSON: `msg="{\"event\":…}"`.
        if line.contains("\\\"event\\\"") {
            self.scan(&unescaped(line), depth + 1);
        }
    }

    fn visit(&mut self, value: &Value, depth: usize) {
        if depth > MAX_DEPTH || self.full() {
            return;
        }
        match value {
            Value::Object(map) => {
                if let Some(event) = read(map) {
                    self.keep(event);
                    return;
                }
                for value in map.values() {
                    self.visit(value, depth + 1);
                }
            }
            Value::Array(values) => {
                for value in values {
                    self.visit(value, depth + 1);
                }
            }
            Value::String(text) if text.contains("\"event\"") => self.scan(text, depth + 1),
            _ => {}
        }
    }
}

/// `\"` as `"` and `\\` as `\`: one level of a string's escaping.
fn unescaped(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The event `map` is, when it is one of the two this command explains.
fn read(map: &Map<String, Value>) -> Option<Event> {
    let kind = match map.get("event")?.as_str()? {
        "operation.failed" => Kind::Fault,
        "failure.rejected" => Kind::Failure,
        _ => return None,
    };
    let text = |key: &str| map.get(key).and_then(Value::as_str);
    let code = match kind {
        Kind::Fault => text("classification"),
        Kind::Failure => text("code"),
    }
    .filter(|code| is_word(code))?
    .to_string();
    let trace: Vec<String> = match kind {
        Kind::Failure => list(map.get("trace"))
            .filter_map(|step| label(step).map(str::to_string))
            .collect(),
        Kind::Fault => Vec::new(),
    };
    let stack = match kind {
        Kind::Fault => list(map.get("stack")).filter_map(frame).collect(),
        Kind::Failure => {
            // Its site, the place it was raised, is the innermost frame's.
            let site = text("site").and_then(site);
            let mut stack = Vec::new();
            if let (Some((file, line)), Some(first)) = (site, trace.first()) {
                stack.push(Frame::Place(Place {
                    file,
                    line,
                    label: first.clone(),
                    repeats: 1,
                }));
            }
            stack
        }
    };
    // A page's fault has a fingerprint, and names the route it called, when
    // one of them went wrong.
    let on_page = kind == Kind::Fault && map.contains_key("fingerprint");
    let page = text("route")
        .filter(|route| on_page && is_route(route))
        .map(str::to_string);
    let route = text(if on_page { "called" } else { "route" })
        .filter(|route| is_route(route))
        .map(str::to_string)
        .or_else(|| {
            trace
                .iter()
                .rev()
                .find_map(|step| step.strip_prefix("route "))
                .map(str::to_string)
        });
    Some(Event {
        kind,
        code,
        request: text("request_id")
            .filter(|id| is_id(id))
            .map(str::to_string),
        route,
        page,
        stack,
        trace,
        build: text("build").filter(|id| is_build(id)).map(str::to_string),
        commit: text("commit")
            .filter(|commit| is_commit(commit))
            .map(str::to_string),
        modified: map.get("modified").and_then(Value::as_bool),
        compiler: text("compiler")
            .filter(|version| is_version(version))
            .map(str::to_string),
        deployable: text("deployable")
            .filter(|name| is_word(name))
            .map(str::to_string),
        target: text("target")
            .filter(|target| matches!(*target, "native" | "wasm"))
            .map(str::to_string),
        connection: text("connection")
            .filter(|name| is_word(name))
            .map(str::to_string),
        path: match map.get("path") {
            Some(Value::String(number)) => Some(number.clone()),
            Some(Value::Number(number)) => number.as_u64().map(|n| n.to_string()),
            _ => None,
        }
        .filter(|number| is_path(number)),
        path_key: text("path_key")
            .filter(|key| is_path_key(key))
            .map(str::to_string),
        failure_kind: match kind {
            Kind::Failure => text("kind")
                .filter(|kind| is_word(kind))
                .map(str::to_string),
            Kind::Fault => None,
        },
        concealed: kind == Kind::Failure
            && map
                .get("internal")
                .and_then(|internal| internal.get("concealed_by"))
                .and_then(Value::as_str)
                == Some("policy"),
    })
}

fn list(value: Option<&Value>) -> impl Iterator<Item = &str> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .take(1_000)
}

/// One of a stack's entries: `file:line  label`, `runtime: <component>`,
/// or `… N more frames`.
fn frame(text: &str) -> Option<Frame> {
    if let Some(component) = text.strip_prefix(jadpo_runtime::RUNTIME_FRAME) {
        return is_component(component).then(|| Frame::Runtime(component.to_string()));
    }
    if let Some(count) = text
        .strip_prefix("… ")
        .and_then(|rest| rest.strip_suffix(" more frames"))
    {
        return count.parse().ok().map(Frame::More);
    }
    let (at, rest) = text.split_once("  ")?;
    let (file, line) = site(at)?;
    let (label, repeats) = match rest
        .strip_suffix(" times)")
        .and_then(|rest| rest.rsplit_once(" ("))
    {
        Some((label, count)) => (label, count.parse().ok()?),
        None => (rest, 1),
    };
    let label = self::label(label)?.to_string();
    Some(Frame::Place(Place {
        file,
        line,
        label,
        repeats,
    }))
}

/// A `.jadpo` file and line, `domains/ordering/actions/price_line.jadpo:4`:
/// a relative path inside the project, each part plain, never `..`.
pub fn site(text: &str) -> Option<(String, u32)> {
    let (file, line) = text.rsplit_once(':')?;
    let line: u32 = line
        .parse()
        .ok()
        .filter(|line| (1..=10_000_000).contains(line))?;
    is_file(file).then(|| (file.to_string(), line))
}

/// A project-relative `.jadpo` path, each part of plain characters.
pub fn is_file(file: &str) -> bool {
    file.len() <= MAX_VALUE
        && file.ends_with(".jadpo")
        && file.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && !part.starts_with('-')
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        })
}

/// A callable's label as the runtime writes it: its kind, then its name or
/// route, of printable characters.
fn label(text: &str) -> Option<&str> {
    let (kind, name) = text.split_once(' ')?;
    let known = matches!(
        kind,
        "action"
            | "function"
            | "query"
            | "fixture"
            | "seed"
            | "test"
            | "route"
            | "subscriber"
            | "schedule"
            | "backfill"
            | "email"
            | "constant"
    );
    (known && !name.is_empty() && is_printable(name)).then_some(text)
}

fn is_printable(text: &str) -> bool {
    text.len() <= MAX_VALUE && text.chars().all(|c| (' '..='~').contains(&c))
}

/// A code, classification or name: lower-case letters, digits and `_`.
pub fn is_word(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 80
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

fn is_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 80
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

/// `b_` and twelve hex digits.
pub fn is_build(text: &str) -> bool {
    text.len() == 14
        && text.starts_with("b_")
        && text[2..]
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

/// A commit's hex name, whole or cut.
pub fn is_commit(text: &str) -> bool {
    (7..=64).contains(&text.len())
        && text
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

/// A path's number: decimal digits, no longer than any path a build
/// numbers.
pub fn is_path(text: &str) -> bool {
    (1..=80).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

/// `pk_` and sixteen hex digits.
pub fn is_path_key(text: &str) -> bool {
    text.len() == 19
        && text.starts_with("pk_")
        && text[3..]
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn is_version(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 40
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
}

fn is_component(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/' | ' '))
}

/// `POST /orders/{order_id}`: a method and a path of printable characters.
pub fn is_route(text: &str) -> bool {
    let Some((method, path)) = text.split_once(' ') else {
        return false;
    };
    (3..=9).contains(&method.len())
        && method.chars().all(|c| c.is_ascii_uppercase())
        && path.starts_with('/')
        && is_printable(path)
        && !path.contains(' ')
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVENT: &str = r#"{"event":"operation.failed","classification":"int_overflow","cause":null,"request_id":"req_0b1e5c","route":"POST /orders","build":"b_9a1f03c6d2e4","commit":"8d113e6","modified":false,"compiler":"0.1.0","deployable":"shop","target":"wasm","stack":["domains/ordering/actions/price_line.jadpo:4  action price_line","domains/ordering/actions/place_order.jadpo:12  action place_order","domains/ordering/routes/orders.jadpo:8  route POST /orders"]}"#;

    fn the_event(events: &[Event]) -> &Event {
        let [event] = events else {
            panic!("{events:?}")
        };
        event
    }

    #[test]
    fn an_event_is_read_whole() {
        let events = find(EVENT);
        let event = the_event(&events);
        assert_eq!(event.kind, Kind::Fault);
        assert_eq!(event.code, "int_overflow");
        assert_eq!(event.request.as_deref(), Some("req_0b1e5c"));
        assert_eq!(event.route.as_deref(), Some("POST /orders"));
        assert_eq!(event.build.as_deref(), Some("b_9a1f03c6d2e4"));
        assert_eq!(event.commit.as_deref(), Some("8d113e6"));
        assert_eq!(event.stack.len(), 3);
        let place = event.place().expect("a place");
        assert_eq!(
            (place.file.as_str(), place.line, place.kind(), place.name()),
            (
                "domains/ordering/actions/price_line.jadpo",
                4,
                "action",
                "price_line"
            )
        );
    }

    /// The wrappers a platform puts around a line: a timestamp, Workers
    /// Logs' record, `wrangler tail`'s messages and an escaped string.
    #[test]
    fn an_event_is_found_inside_what_a_platform_wraps_it_in() {
        let escaped = serde_json::to_string(EVENT).unwrap();
        let texts = [
            format!("2026-11-30T10:02:11.402Z stdout F {EVENT}"),
            format!("{{\"$metadata\":{{\"id\":\"x\"}},\"source\":{EVENT}}}"),
            format!(
                "{{\"outcome\":\"ok\",\"logs\":[{{\"level\":\"log\",\"message\":[{escaped}]}}]}}"
            ),
            format!("level=error msg={escaped} host=web-1"),
            format!("[\n  {EVENT}\n]"),
        ];
        for text in texts {
            let events = find(&text);
            assert_eq!(the_event(&events).code, "int_overflow", "{text}");
        }
    }

    #[test]
    fn the_same_event_twice_is_kept_once_and_others_are_left_out() {
        let text = format!(
            "{EVENT}\n{EVENT}\n{{\"event\":\"runtime.ticked\"}}\nnot json at all {{ nor this\n"
        );
        assert_eq!(find(&text).len(), 1);
    }

    #[test]
    fn a_failure_reads_its_site_and_trace() {
        let text = r#"{"event":"failure.rejected","code":"quantity_unavailable","kind":"conflict","site":"domains/inventory/actions/reserve.jadpo:6","trace":["action reserve","action place_order","route POST /orders"],"request_id":"req_77aa","internal":{"requested":12}}"#;
        let events = find(text);
        let event = the_event(&events);
        assert_eq!(event.kind, Kind::Failure);
        assert_eq!(event.route.as_deref(), Some("POST /orders"));
        let place = event.place().expect("its site");
        assert_eq!(place.label, "action reserve");
        assert_eq!(place.line, 6);
        assert_eq!(event.failure_kind.as_deref(), Some("conflict"));
        assert!(!event.concealed);
    }

    /// A failure policy concealed says so in its internal fields, which
    /// `jadpo why --log` explains (chunk E3).
    #[test]
    fn a_failure_policy_concealed_says_so() {
        let text = r#"{"event":"failure.rejected","code":"todo_not_found","kind":"not_found","site":"domains/planning/queries/find_todo.jadpo:9","trace":["query find_todo","route GET /todos/{todo_id}"],"request_id":"req_0b1e5f0a","internal":{"todo_id":"0192f0c4-3b5e-7c1a-9d2e-4f6a8b0c1df1","concealed_by":"policy"}}"#;
        let events = find(text);
        assert!(the_event(&events).concealed);
    }

    /// Log text is untrusted: a value not of the form the runtime writes is
    /// left out, so no escape sequence, path outside the project or option
    /// for git is ever kept.
    #[test]
    fn a_value_of_the_wrong_form_is_left_out() {
        let hostile = r#"{"event":"operation.failed","classification":"int_overflow\u001b[2J","request_id":"req_1","build":"b_9a1f03c6d2e4; rm -rf /","commit":"--output=/tmp/x","compiler":"0.1.0","stack":["../../etc/passwd.jadpo:4  action x","/abs/x.jadpo:4  action x","domains/a.jadpo:0  action x","domains/a.jadpo:4  action \u001b]8;;http://evil\u0007x","domains/a.jadpo:4  shell rm","runtime: store\u001b[31m","domains/ok.jadpo:9  action fine"]}"#;
        assert!(find(hostile).is_empty(), "a classification with an escape");
        let hostile = hostile.replace("int_overflow\\u001b[2J", "int_overflow");
        let events = find(&hostile);
        let event = the_event(&events);
        assert_eq!(event.build, None);
        assert_eq!(event.commit, None);
        assert_eq!(event.stack.len(), 1, "{:?}", event.stack);
        assert_eq!(event.place().unwrap().file, "domains/ok.jadpo");
    }

    #[test]
    fn deep_or_endless_text_is_read_within_its_limits() {
        let deep = format!("{}{EVENT}{}", "[".repeat(400), "]".repeat(400));
        let _ = find(&deep);
        let braces = "{".repeat(100_000);
        assert!(find(&format!("event {braces}")).is_empty());
        let many: String = (0..MAX_EVENTS + 10)
            .map(|n| EVENT.replace("req_0b1e5c", &format!("req_{n}")) + "\n")
            .collect();
        assert_eq!(find(&many).len(), MAX_EVENTS);
    }

    #[test]
    fn a_recursions_frame_keeps_its_count() {
        let Some(Frame::Place(place)) = frame("main.jadpo:5  function down (1000 times)") else {
            panic!()
        };
        assert_eq!(
            (place.label.as_str(), place.repeats),
            ("function down", 1000)
        );
        assert_eq!(frame("… 60 more frames"), Some(Frame::More(60)));
        assert_eq!(
            frame("runtime: store"),
            Some(Frame::Runtime("store".to_string()))
        );
    }
}
