//! Recording a failing request in production, for `jadpo replay` (area 17,
//! "Replaying a production request"; chunk E1b).
//!
//! A deployment opts in by setting [`VARIABLE`] to `true`. Then each request
//! it answers keeps, beside a timeline of its own, what replaying it needs:
//! the route's placeholders and input as they were read, with the clock;
//! each record its reads gave; each provider call's answer; who it ran as;
//! and the random bytes it drew. A request a route answered that ended in a
//! failure its code raised, or in a fault, is logged once as [`EVENT`], a
//! log event like any other, so its recording goes wherever the
//! deployment's logs go and expires as they do. Every other request's is
//! dropped.
//!
//! Each value is written as `jadpo dev`'s kept request writes it
//! ([`tagged`]), so `jadpo test new --from` and `jadpo replay` read both
//! the same way, but personal data never leaves the process: a field
//! marked `personal:` or of a standard type that is personal data, and a
//! placeholder of such a type, is only its keyed hash, the one a log keeps
//! (area 15, "Marked fields in logs"); a secret is only its type. The
//! random bytes are the ones the request's own code drew: the bytes a
//! session, token, key or nonce is made from are never on the tape (area
//! 19, "Recordings for replay").
//!
//! A request for a page is recorded without being asked for, once for each
//! fault, and says what was done on the page (`crate::http`'s `reports`).

use serde_json::{Map, Value as Json, json};

use jadpo_value::Value;

use crate::http::{App, Response};
use crate::logging::Hasher;
use crate::observability::standins::StandIns;
use crate::{Ctx, Host};

/// The variable a deployment sets to `true` to record its failing requests.
pub const VARIABLE: &str = "JADPO_RECORD_FAILING_REQUESTS";

/// The log event a recording is.
pub const EVENT: &str = "request.recorded";

/// The log event that says a report's fault has been met again, with how
/// many times: at the 10th, the 100th and so on (chunk PG16).
pub const AGAIN: &str = "request.recorded_again";

/// The version of a recording's document.
pub const SCHEMA_VERSION: u32 = 1;

/// Whether `host`'s deployment records its failing requests: [`VARIABLE`]
/// is `true`.
pub fn wanted(host: &dyn Host) -> bool {
    host.variable(VARIABLE)
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("true"))
}

/// Whether `host`'s deployment turned every recording off, a page's report
/// too: [`VARIABLE`] is `false`.
pub(crate) fn refused(host: &dyn Host) -> bool {
    host.variable(VARIABLE)
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("false"))
}

/// Starts keeping what replaying the request `ctx` is about to answer
/// needs. Out of line, so answering a request keeps no room for it.
#[cold]
#[inline(never)]
pub(crate) fn start(ctx: &mut Ctx<'_>) {
    ctx.keep_timeline();
    ctx.record_run();
}

/// Logs the recording of the request `ctx` answered with `response`, as
/// request `id`, when a route answered it with a failure its code raised
/// or a fault; otherwise drops it. Out of line and cold, so answering a
/// request keeps no room for it.
#[cold]
#[inline(never)]
pub(crate) fn finish(ctx: &Ctx<'_>, app: &App<'_>, host: &dyn Host, id: &str, response: &Response) {
    // A page's says what was done on it too (chunk PG12).
    if crate::parts::PAGES && ctx.trail().is_some() {
        crate::http::reports::log(ctx, app, host, id, response);
        return;
    }
    let Some(route) = response.route.as_deref() else {
        return;
    };
    let Some(timeline) = ctx.timeline() else {
        return;
    };
    let failed = response.fault.is_some() || timeline.raised.is_some() || response.status >= 500;
    if !failed {
        return;
    }
    let captured = &timeline.captured;
    let Some(started) = captured.started else {
        return;
    };
    let hasher = Hasher::of(host);
    let hiding = Hiding::new(&app.table.personal, &hasher);
    let path = response.path();
    let mut fields = Map::new();
    fields.insert("request_id".into(), Json::from(id));
    fields.insert("route".into(), Json::from(route));
    fields.insert("status".into(), Json::from(response.status));
    fields.insert(
        "code".into(),
        response.code.as_deref().map_or(Json::Null, Json::from),
    );
    fields.insert(
        "path".into(),
        path.map_or(Json::Null, |id| Json::from(id.path.as_str())),
    );
    fields.insert(
        "path_key".into(),
        path.map_or(Json::Null, |id| Json::from(id.key.as_str())),
    );
    fields.insert(
        "recording".into(),
        Replayed {
            started,
            caller: timeline.caller.as_deref(),
            params: params(app, route, &captured.params, &hiding),
            input: captured.input.as_ref(),
            records: captured.records.iter().collect(),
            records_dropped: captured.records_dropped,
            calls: &captured.calls,
            random: ctx
                .recorded_run()
                .map_or(&[][..], |recording| &recording.random),
        }
        .document(&hiding),
    );
    host.log(EVENT, fields);
}

/// What replaying a request needs.
pub(crate) struct Replayed<'a> {
    pub started: i64,
    pub caller: Option<&'a str>,
    /// As [`params`] writes them.
    pub params: Json,
    pub input: Option<&'a Value>,
    pub records: Vec<&'a (String, Value)>,
    pub records_dropped: bool,
    pub calls: &'a [(String, Result<Value, String>)],
    pub random: &'a [u8],
}

impl Replayed<'_> {
    pub fn document(self, hiding: &Hiding<'_>) -> Json {
        let records: Vec<Json> = self
            .records
            .iter()
            .map(
                |(table, record)| json!({ "table": table, "record": tagged(record, Some(hiding)) }),
            )
            .collect();
        let calls: Vec<Json> = self
            .calls
            .iter()
            .map(|(operation, answer)| match answer {
                Ok(value) => {
                    json!({ "operation": operation, "answer": tagged(value, Some(hiding)) })
                }
                Err(code) => json!({ "operation": operation, "condition": code }),
            })
            .collect();
        json!({
            "schemaVersion": SCHEMA_VERSION,
            "at": jadpo_std::format_instant(self.started),
            "caller": self.caller,
            "params": self.params,
            "input": self.input.map_or(Json::Null, |input| tagged(input, Some(hiding))),
            "records": records,
            "recordsDropped": self.records_dropped,
            "calls": calls,
            "random": jadpo_value::encoding::to_base64(self.random),
        })
    }
}

/// The placeholders of the route labelled `route`, given `values`, by name.
pub(crate) fn params(
    app: &App<'_>,
    route: &str,
    values: &[Option<Value>],
    hiding: &Hiding<'_>,
) -> Json {
    let number = app
        .table
        .routes
        .iter()
        .position(|plan| plan.key.strip_prefix("route ") == Some(route))
        .and_then(|at| u32::try_from(at).ok());
    let params: Map<String, Json> = placeholders(route)
        .into_iter()
        .zip(values)
        .enumerate()
        .map(|(at, (name, value))| {
            let at = u32::try_from(at).unwrap_or(u32::MAX);
            let written = match value {
                None => Json::Null,
                Some(value) if number.is_some_and(|number| hiding.personal.param(number, at)) => {
                    hiding.hidden(value)
                }
                Some(value) => tagged(value, Some(hiding)),
            };
            (name, written)
        })
        .collect();
    Json::Object(params)
}

/// The most faults [`Reported`] remembers.
const MOST_REPORTED: usize = 256;

/// The page faults an app instance has reported, by fingerprint, so each is
/// saved once however often it happens (area 17, "A page's report"; chunk
/// PG12): natively one for the process, which every worker thread shares,
/// and an isolate's on Workers. It forgets the oldest past
/// [`MOST_REPORTED`], and everything when the program stops.
#[derive(Debug, Default)]
pub struct Reported(std::sync::Mutex<std::collections::VecDeque<(String, u64)>>);

impl Reported {
    /// The process's own.
    pub fn process() -> &'static Reported {
        static PROCESS: std::sync::OnceLock<Reported> = std::sync::OnceLock::new();
        PROCESS.get_or_init(Reported::default)
    }

    fn held(&self) -> std::sync::MutexGuard<'_, std::collections::VecDeque<(String, u64)>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether `fingerprint` has been reported, as far as it remembers.
    pub(crate) fn known(&self, fingerprint: &str) -> bool {
        self.held().iter().any(|(known, _)| known == fingerprint)
    }

    /// Whether `fingerprint` is reported now for the first time.
    pub fn first(&self, fingerprint: &str) -> bool {
        self.times(fingerprint) == 1
    }

    /// How many times `fingerprint` has been met, this one among them.
    pub(crate) fn times(&self, fingerprint: &str) -> u64 {
        let mut held = self.held();
        if let Some((_, times)) = held.iter_mut().find(|(known, _)| known == fingerprint) {
            *times = times.saturating_add(1);
            return *times;
        }
        if held.len() >= MOST_REPORTED {
            held.pop_front();
        }
        held.push_back((fingerprint.to_string(), 1));
        1
    }
}

/// What a recording keeps of personal data: its keyed hash; and, in a
/// page's report, what stands for the rest of what it hides.
pub struct Hiding<'a> {
    personal: &'a jadpo_std::http::Personal,
    hasher: &'a Hasher,
    standins: Option<&'a StandIns<'a>>,
}

impl std::fmt::Debug for Hiding<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hiding")
            .field("personal", self.personal)
            .finish_non_exhaustive()
    }
}

impl<'a> Hiding<'a> {
    pub(crate) fn new(personal: &'a jadpo_std::http::Personal, hasher: &'a Hasher) -> Hiding<'a> {
        Hiding {
            personal,
            hasher,
            standins: None,
        }
    }

    /// With every text, and each number and date typed, given its stand-in.
    pub(crate) fn standing_in(self, standins: &'a StandIns<'a>) -> Hiding<'a> {
        Hiding {
            standins: Some(standins),
            ..self
        }
    }

    /// `value`, personal data, as a recording keeps it: `{ "personal":
    /// <keyed hash> }`, or `null` for none.
    fn hidden(&self, value: &Value) -> Json {
        match value {
            Value::None => Json::Null,
            Value::Secret(secret) => json!({ "secret": secret.kind() }),
            Value::Key(_) => json!({ "secret": "Key" }),
            _ => {
                json!({ "personal": crate::logging::hashed(value, self.hasher).unwrap_or(Json::Null) })
            }
        }
    }
}

/// The placeholders of a route's label, in its path's order: `todo_id`
/// from `POST /todos/{todo_id}/done`.
pub fn placeholders(route: &str) -> Vec<String> {
    route
        .split('/')
        .filter_map(|segment| {
            segment
                .strip_prefix('{')
                .and_then(|rest| rest.strip_suffix('}'))
                .map(|name| name.split(':').next().unwrap_or(name).trim().to_string())
        })
        .collect()
}

/// `value` as a kept request and a recording hold it: each kind of value
/// told apart, so it is written back as it was; a secret as only that it
/// was one. With `hiding`, a record's field holding personal data is only
/// its keyed hash.
pub fn tagged(value: &Value, hiding: Option<&Hiding<'_>>) -> Json {
    use jadpo_value::Value as V;
    let fields = |ty: &str, fields: &[(std::rc::Rc<str>, Value)]| -> Vec<Json> {
        fields
            .iter()
            .map(|(name, value)| {
                let written = match hiding {
                    Some(hiding) if hiding.personal.field(ty, name) => hiding.hidden(value),
                    _ => tagged(value, hiding),
                };
                json!([name.as_ref(), written])
            })
            .collect()
    };
    if let Some(standins) = hiding.and_then(|hiding| hiding.standins) {
        match value {
            V::Int(int) => return json!(standins.int(*int)),
            V::Decimal(decimal) => return json!({ "decimal": standins.decimal(*decimal) }),
            V::Text(text) => {
                return standins
                    .text(text)
                    .map_or_else(|| json!({ "unkept": "Text" }), Json::from);
            }
            V::Instant(ms) => return json!({ "instant": standins.instant(*ms) }),
            V::Date(days) => return json!({ "date": standins.date(*days).unwrap_or(*days) }),
            _ => {}
        }
    }
    match value {
        V::Unit => json!({ "unit": true }),
        V::None => Json::Null,
        V::Bool(bool) => json!(bool),
        V::Int(int) => json!(int),
        V::Decimal(decimal) => json!({ "decimal": decimal.to_string() }),
        V::Text(text) => json!(text.as_ref()),
        V::Uuid(uuid) => json!({ "uuid": uuid.as_ref() }),
        V::Instant(ms) => json!({ "instant": ms }),
        V::Date(days) => json!({ "date": days }),
        V::Duration(ms) => json!({ "duration": ms }),
        V::List(items) => Json::Array(items.iter().map(|item| tagged(item, hiding)).collect()),
        V::Set(items) => {
            json!({ "set": items.iter().map(|item| tagged(item, hiding)).collect::<Vec<_>>() })
        }
        V::Record(record) => {
            let omitted: Vec<&str> = record
                .omitted
                .iter()
                .flat_map(|omitted| omitted.iter())
                .filter_map(|at| record.fields.get(*at as usize))
                .map(|(name, _)| name.as_ref())
                .collect();
            // In the order the type declares them.
            json!({
                "record": record.ty.as_ref(),
                "fields": fields(&record.ty, &record.fields),
                "omitted": omitted,
            })
        }
        V::Variant(variant) => json!({
            "variant": variant.ty.as_ref(),
            "name": variant.name.as_ref(),
            "fields": fields(&variant.ty, &variant.fields),
        }),
        V::Secret(secret) => json!({ "secret": secret.kind() }),
        V::Key(_) => json!({ "secret": "Key" }),
        V::Bytes(_) => json!({ "unkept": "Bytes" }),
        V::Zoned(_) => json!({ "unkept": "ZonedTime" }),
        V::Money(_) => json!({ "unkept": "Money" }),
        V::Quantity(_) => json!({ "unkept": "Quantity" }),
        V::Percentage(_) => json!({ "unkept": "Percentage" }),
        V::Map(_) => json!({ "unkept": "Map" }),
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use jadpo_value::{Record, Value};

    use super::*;

    fn loan(email: &str) -> Value {
        Value::Record(Rc::new(Record {
            ty: "Loan".into(),
            fields: vec![
                ("email".into(), Value::Text(email.into())),
                ("note".into(), Value::Text("by the window".into())),
            ],
            omitted: None,
        }))
    }

    #[test]
    fn a_personal_field_is_kept_as_its_keyed_hash_and_the_rest_as_it_was() {
        let personal = jadpo_std::http::Personal {
            types: [("Loan".to_string(), vec!["email".to_string()])].into(),
            params: Default::default(),
        };
        let hasher = Hasher::with_key(b"a key");
        let hiding = Hiding::new(&personal, &hasher);
        let ada = tagged(&loan("ada@example.com"), Some(&hiding));
        let written = ada.to_string();
        assert!(!written.contains("ada@example.com"), "{written}");
        assert_eq!(
            ada["fields"][1],
            serde_json::json!(["note", "by the window"])
        );
        let hash = ada["fields"][0][1]["personal"].as_str().expect("a hash");
        assert!(hash.starts_with("hmac-sha256:"), "{hash}");
        // The same value hashes the same, wherever it is.
        let again = tagged(&loan("ada@example.com"), Some(&hiding));
        assert_eq!(again["fields"][0][1]["personal"], hash);
        let grace = tagged(&loan("grace@example.org"), Some(&hiding));
        assert_ne!(grace["fields"][0][1]["personal"], hash);
        // Without hiding, as `jadpo dev` keeps it on the developer's machine.
        let kept = tagged(&loan("ada@example.com"), None);
        assert_eq!(
            kept["fields"][0],
            serde_json::json!(["email", "ada@example.com"])
        );
    }

    #[test]
    fn a_route_s_placeholders_are_named_in_its_path_s_order() {
        assert_eq!(
            placeholders("POST /books/{book_id}/lend/{copy: Int}"),
            ["book_id", "copy"]
        );
        assert!(placeholders("GET /books").is_empty());
    }
}
