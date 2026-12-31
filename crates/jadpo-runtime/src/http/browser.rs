//! What went wrong in a browser, reported (area 22, "When a page goes
//! wrong"; area 17, "A page's report"; chunk PG16).
//!
//! A page with a script says when that script or a component's stops with an
//! error, and when it was given an answer older than one it had. The page
//! sends its half to [`PATH`]: what was done on it, in order, which answers
//! arrived and when, and the browser's time zone, language and size. Everything
//! in it is data from outside: it is bounded, read against the plan, and
//! hidden again here though the page hid it before it was sent.
//!
//! The server's half is what the page had been sent. Each answer to such a
//! page has an id, in the header [`SENT`] or on its script, and what each of
//! the app's routes answered for it is kept for an hour in
//! `jadpo_page_answers`, hidden before it is written ([`keep`]), after the
//! response has gone. The first answer's id is the open page's own, which
//! each later request carries ([`SEEN`]). It is the key its stand-ins are
//! made with, so no report or log holds it.
//!
//! The two are logged as one [`crate::recording::EVENT`], once for each
//! fingerprint; one met again only adds to a count.

use jadpo_std::http::{Codec, CodecId};
use jadpo_std::pages::{Asks, PageSegment};
use jadpo_std::{Builtin, Num};
use jadpo_value::Decimal;
use serde_json::{Map, Value as Json, json};

use super::reports::{self, Asked};
use super::script::SCRIPT_PATH;
use super::trie::Found;
use super::{App, Request, Response, client_address, counted, identity, runtime_failure};
use crate::observability::standins::{Kind, StandIns};
use crate::{Ctx, Database as _, Host, SqlValue};

/// Where a page sends its half.
pub(super) const PATH: &str = "/_jadpo/report";
/// The header of an answer to a page with a script: its id, and when it was
/// made, in milliseconds.
pub(super) const SENT: &str = "jadpo-sent";
/// The header a page's script names the open page in.
pub(super) const SEEN: &str = "jadpo-seen";
/// Sent by a page's script when it only looks whether the page is right.
pub(crate) const CHECKS: &str = "jadpo-check";

/// The most of a report that is read, in bytes.
const MOST_REPORT: usize = 64 * 1024;
/// The most reports one address may send in a minute.
const LIMIT: super::RateLimit = super::RateLimit {
    requests: 20,
    window_ms: 60_000,
};
/// The most that is kept of what one open page is sent, in bytes.
const MOST_KEPT: i64 = 64 * 1024;
/// What an answer the page had before takes of that.
const SAME_SIZE: i64 = 64;
/// How long it is kept, in milliseconds.
pub const KEPT_MS: i64 = 60 * 60 * 1000;
/// The most steps, places of an error and characters of its message read.
const MOST_STEPS: usize = 200;
const MOST_PLACES: usize = 20;
const MOST_MESSAGE: usize = 500;
/// Where an answer's digest goes, as long as one.
const UNSETTLED: &str = "------------";
/// How deep an element or what a call sends may be.
const MOST_DEEP: usize = 40;
/// How long is waited for what is still being written, and how often.
const WAIT_MS: u64 = 300;
const WAITS: usize = 4;

/// Keeps one answer, unless the page has had its share: `$1` to `$6` the
/// open page, the answer, when it was sent, its digest, its size and what it
/// was drawn from, `$7` the page's share and `$8` what one it had before
/// takes of it.
pub const KEEP: &str = "INSERT INTO \"jadpo_page_answers\" (\"page\", \"answer\", \"sent_at\", \"digest\", \"size\", \"body\") SELECT $1::uuid, $2::uuid, $3::timestamptz, $4::text, CASE WHEN EXISTS (SELECT 1 FROM \"jadpo_page_answers\" WHERE \"page\" = $1 AND \"digest\" = $4) THEN $8::bigint ELSE $5::bigint END, CASE WHEN EXISTS (SELECT 1 FROM \"jadpo_page_answers\" WHERE \"page\" = $1 AND \"digest\" = $4) THEN NULL ELSE $6::text END WHERE (SELECT coalesce(sum(\"size\"), 0) FROM \"jadpo_page_answers\" WHERE \"page\" = $1) + $5::bigint <= $7::bigint ON CONFLICT (\"page\", \"answer\") DO NOTHING";

/// What the open page `$1` was sent since `$2`, in order.
pub const READ: &str = "SELECT \"answer\", \"sent_at\", \"digest\", \"body\" FROM \"jadpo_page_answers\" WHERE \"page\" = $1 AND \"sent_at\" > $2 ORDER BY \"sent_at\", \"answer\" LIMIT 1100";

/// Deletes up to `$2` sent by `$1`.
pub const OLD: &str = "DELETE FROM \"jadpo_page_answers\" WHERE (\"page\", \"answer\") IN (SELECT \"page\", \"answer\" FROM \"jadpo_page_answers\" WHERE \"sent_at\" <= $1 LIMIT $2) RETURNING 1";

/// What one answer is drawn from, while it is made.
pub(super) struct Drawing {
    page: [u8; 16],
    answer: [u8; 16],
    at: i64,
    routes: Vec<Answered>,
    /// What the routes answered, however long, in a few bytes: two answers
    /// with the same were drawn from the same (chunk PG18).
    digest: blake3::Hasher,
    /// How often the page is checked once it is drawn anew.
    often: &'static str,
    size: usize,
}

/// What one of the app's routes answered.
struct Answered {
    route: u32,
    status: u16,
    code: Option<String>,
    body: Vec<u8>,
    /// Which of the page's people the reader is.
    people: Vec<u32>,
}

/// One answer to keep, hidden, once the response has gone.
#[derive(Clone, PartialEq, Eq)]
pub struct Kept {
    store: String,
    page: [u8; 16],
    answer: [u8; 16],
    at: i64,
    body: String,
}

impl std::fmt::Debug for Kept {
    /// Never what it holds, nor the page's id.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kept")
            .field("store", &self.store)
            .field("size", &self.body.len())
            .finish_non_exhaustive()
    }
}

/// Starts keeping what the answer to `request` is drawn from, for a page of
/// the journey `name`; `None` for one with no script, or where reports are
/// turned off.
pub(super) fn start(
    ctx: &Ctx<'_>,
    app: &App<'_>,
    name: &str,
    request: &Request,
) -> Option<Box<Drawing>> {
    let script = app.table.script.as_ref()?;
    if !script.journeys.iter().any(|held| held == name) || crate::recording::refused(ctx.host()) {
        return None;
    }
    let mut answer = [0u8; 16];
    if !ctx.host().random(&mut answer) {
        return None;
    }
    let page = request
        .header(SEEN)
        .and_then(super::magic_links::parse_uuid);
    Some(Box::new(Drawing {
        page: page.unwrap_or(answer),
        answer,
        at: ctx.now(),
        routes: Vec::new(),
        digest: blake3::Hasher::new(),
        often: ctx.host().page_checks(),
        size: 0,
    }))
}

impl Drawing {
    /// Route `route` answered with `response`, read by `people`.
    pub(super) fn called(&mut self, route: u32, response: &Response, people: &[u32]) {
        self.size = self.size.saturating_add(response.body.len());
        self.digest.update(&route.to_be_bytes());
        self.digest.update(&response.status.to_be_bytes());
        self.digest
            .update(&(response.body.len() as u64).to_be_bytes());
        self.digest.update(&response.body);
        // More than a page may keep is kept of nothing.
        if self.size > MOST_KEPT as usize {
            self.routes.clear();
            return;
        }
        self.routes.push(Answered {
            route,
            status: response.status,
            code: response.code.clone(),
            body: response.body.clone(),
            people: people.to_vec(),
        });
    }

    /// The answer's id, when it was made, a digest of what it was drawn from
    /// and how often its page is checked, as the page is told them. Not all
    /// it is drawn from is known until it is, so [`Drawing::settle`] puts
    /// the digest where [`UNSETTLED`] is.
    pub(super) fn sent(&self) -> String {
        self.told(UNSETTLED)
    }

    fn told(&self, digest: &str) -> String {
        let id = crate::uuid_text(&self.answer);
        format!("{id} {} {digest} {}", self.at, self.often)
    }

    /// Puts the digest in what `response` tells the page.
    pub(super) fn settle(&self, response: &mut Response) {
        let digest = self.digest.finalize().to_hex();
        let (from, to) = (
            self.sent(),
            self.told(digest.get(..UNSETTLED.len()).unwrap_or(UNSETTLED)),
        );
        for (_, value) in &mut response.headers {
            if *value == from {
                value.clone_from(&to);
            }
        }
        // Its script is at the end.
        let body = &mut response.body;
        let at = body
            .windows(from.len())
            .rposition(|held| held == from.as_bytes());
        if let Some(held) = at.and_then(|at| body.get_mut(at..at + to.len())) {
            held.copy_from_slice(to.as_bytes());
        }
    }
}

/// Leaves what `response` was drawn from to be kept once it has gone. It is
/// hidden here, so nothing else is ever held for longer than the request.
#[cold]
#[inline(never)]
pub(super) fn keep(
    ctx: &mut Ctx<'_>,
    app: &App<'_>,
    drawing: &Drawing,
    segments: &[PageSegment],
    language: &str,
    (request, response): (&Request, &Response),
) {
    let store = app
        .table
        .script
        .as_ref()
        .and_then(|script| script.store.clone());
    let Some(store) = store.filter(|_| response.header(SENT).is_some()) else {
        return;
    };
    let host = ctx.host();
    let standins = StandIns::of_page(host, drawing.at, &drawing.page);
    let asked = reports::asked(app);
    let walk = Walk {
        app,
        standins: &standins,
        asked: &asked,
    };
    let routes: Vec<Json> = drawing
        .routes
        .iter()
        .map(|held| walk.answered(held))
        .collect();
    let query: Vec<Json> = super::pages::pairs(request.query.as_deref().unwrap_or(""))
        .iter()
        .map(|(name, value)| json!([walk.name(name), walk.sent(name, value)]))
        .collect();
    let body = json!({
        "path": walk.path(&request.path, segments),
        "query": query,
        "language": language,
        "status": response.status,
        "whole": drawing.size <= MOST_KEPT as usize,
        "routes": routes,
    })
    .to_string();
    ctx.defer(crate::runner::Deferred::Page(Box::new(Kept {
        store,
        page: drawing.page,
        answer: drawing.answer,
        at: drawing.at,
        body,
    })));
}

/// Gives the object `held` the member `name`.
fn put(held: &mut Json, name: &str, value: Json) {
    if let Some(held) = held.as_object_mut() {
        held.insert(name.to_string(), value);
    }
}

fn micros(ms: i64) -> SqlValue {
    SqlValue::Timestamp(ms.saturating_mul(1000))
}

/// Writes `kept`. A store that can't be written keeps nothing, and a report
/// then says that part is missing: nobody waits for it.
pub(crate) async fn write(host: &dyn Host, kept: Kept) {
    let Some(database) = host.database(&kept.store) else {
        return;
    };
    let size = i64::try_from(kept.body.len()).unwrap_or(i64::MAX);
    if size > MOST_KEPT {
        return;
    }
    let digest = blake3::hash(kept.body.as_bytes()).to_hex().to_string();
    let _ = database
        .query_once(
            KEEP,
            &[
                SqlValue::Uuid(kept.page),
                SqlValue::Uuid(kept.answer),
                micros(kept.at),
                SqlValue::Text(digest),
                SqlValue::Int8(size),
                SqlValue::Text(kept.body),
                SqlValue::Int8(MOST_KEPT),
                SqlValue::Int8(SAME_SIZE),
            ],
        )
        .await;
}

/// What hides a page's data where it is written as JSON.
struct Walk<'w> {
    app: &'w App<'w>,
    standins: &'w StandIns<'w>,
    asked: &'w Asked<'w>,
}

impl Walk<'_> {
    fn answered(&self, held: &Answered) -> Json {
        let route = self.app.table.routes.get(held.route as usize);
        let mut body: Json = serde_json::from_slice(&held.body).unwrap_or(Json::Null);
        match route.and_then(|route| route.output) {
            Some(output) if held.status < 400 => self.hide(&mut body, output, None, false),
            _ => self.refusal(&mut body, held.code.as_deref()),
        }
        json!({
            "route": route.map(|route| route.label()),
            "status": held.status,
            "code": held.code,
            "people": held.people,
            "answer": body,
        })
    }

    /// A refusal's body: its code, and the fields and rules of what the
    /// runtime itself found wrong, are names the app declares.
    fn refusal(&self, body: &mut Json, code: Option<&str>) {
        if code != Some(super::INVALID_INPUT.1) {
            if let Some(error) = body.get_mut("error").and_then(Json::as_object_mut) {
                let code = error.remove("code");
                error.values_mut().for_each(|held| self.texts(held));
                error.extend(code.map(|code| ("code".to_string(), code)));
            } else {
                self.texts(body);
            }
        }
    }

    /// Every text in `json`, whatever it is.
    fn texts(&self, json: &mut Json) {
        match json {
            Json::String(text) if !reports::is_uuid(text) => *text = self.text(text),
            Json::Array(items) => items.iter_mut().for_each(|item| self.texts(item)),
            Json::Object(fields) => fields.values_mut().for_each(|held| self.texts(held)),
            _ => {}
        }
    }

    fn text(&self, text: &str) -> String {
        self.standins.text(text).unwrap_or_default()
    }

    /// Hides `json`, written by `codec`, in the field `field`, which may be
    /// `personal`.
    fn hide(&self, json: &mut Json, codec: CodecId, field: Option<&str>, personal: bool) {
        let table = self.app.table;
        let Some(codec) = table.codecs.get(codec.0 as usize) else {
            self.texts(json);
            return;
        };
        match codec {
            Codec::Scalar { builtin, .. } => self.scalar(json, *builtin, field, personal),
            Codec::Object { shape, fields, .. } => {
                self.fields(json, shape.0, fields, personal);
            }
            Codec::Enum { variants, .. } => {
                if personal {
                    // Which of them it was is theirs.
                    if let Some(first) = variants.iter().find(|held| held.fields.is_none()) {
                        *json = first.wire.as_str().into();
                    } else {
                        self.texts(json);
                    }
                    return;
                }
                let tag = json.get("tag").and_then(Json::as_str);
                let held = variants.iter().find(|held| Some(held.wire.as_str()) == tag);
                if let Some((shape, fields)) = held.and_then(|held| held.fields.as_ref()) {
                    self.fields(json, shape.0, fields, personal);
                }
            }
            Codec::List { item, .. } | Codec::Set { item, .. } => {
                for held in json.as_array_mut().into_iter().flatten() {
                    self.hide(held, *item, field, personal);
                }
            }
            Codec::Page { item } => {
                let items = json.get_mut("items").and_then(Json::as_array_mut);
                for held in items.into_iter().flatten() {
                    self.hide(held, *item, None, personal);
                }
                if let Some(next) = json.get_mut("next") {
                    self.texts(next);
                }
            }
            Codec::Map { value, .. } => {
                if let Some(held) = json.as_object_mut() {
                    let was = std::mem::take(held);
                    for (name, mut item) in was {
                        self.hide(&mut item, *value, None, personal);
                        let name = match reports::is_uuid(&name) {
                            true => name,
                            false => self.text(&name),
                        };
                        held.insert(name, item);
                    }
                }
            }
            Codec::Nullable(inner) => {
                if !json.is_null() {
                    self.hide(json, *inner, field, personal);
                }
            }
            Codec::Wired { contract, .. } => self.hide(json, *contract, field, personal),
            // A time of day is the app's, unless it is marked.
            Codec::Standard { ty } if !personal && ty == "LocalTime" => {}
            Codec::Float if !personal => {}
            _ => self.blank(json),
        }
    }

    fn fields(&self, json: &mut Json, shape: u32, fields: &[CodecId], personal: bool) {
        let Some(shape) = self.app.codecs.shapes.get(shape as usize) else {
            self.texts(json);
            return;
        };
        for (slot, codec) in fields.iter().enumerate() {
            let Some(name) = shape.json_name(slot) else {
                continue;
            };
            let marked = personal || self.app.table.personal.field(shape.ty(), name);
            if let Some(held) = json.get_mut(name) {
                self.hide(held, *codec, Some(name), marked);
            }
        }
    }

    /// Every text and number in `json`, of a kind with no other way.
    fn blank(&self, json: &mut Json) {
        match json {
            Json::Number(_) => *json = 0.into(),
            Json::Bool(held) => *held = false,
            Json::Array(items) => items.iter_mut().for_each(|item| self.blank(item)),
            Json::Object(fields) => fields.values_mut().for_each(|held| self.blank(held)),
            _ => self.texts(json),
        }
    }

    fn scalar(&self, json: &mut Json, builtin: Builtin, field: Option<&str>, personal: bool) {
        let held = field.and_then(|field| self.asked.get(field));
        let typed = personal || held.is_some();
        let limits = held.map_or(&[][..], Vec::as_slice);
        match builtin {
            Builtin::Bool => {
                if personal {
                    *json = false.into();
                }
            }
            Builtin::Int | Builtin::Decimal => {
                let text = match &*json {
                    Json::String(text) => text.clone(),
                    held => held.to_string(),
                };
                if typed {
                    self.standins.number_met(&text, limits);
                }
                let Some(number) = Num::parse(&text) else {
                    return;
                };
                let stand = self.standins.decimal(Decimal {
                    mantissa: number.mantissa,
                    scale: number.scale,
                });
                *json = match (&*json, stand.parse::<i64>()) {
                    (Json::Number(_), Ok(stand)) => stand.into(),
                    _ => stand.into(),
                };
            }
            Builtin::CalendarDate => {
                let Some(days) = json.as_str().and_then(jadpo_std::date_number) else {
                    return;
                };
                if typed {
                    self.standins.met(&jadpo_value::Value::Date(days), &[]);
                }
                if let Some(days) = self.standins.date(days) {
                    *json = jadpo_std::format_date(days).into();
                }
            }
            Builtin::Uuid => {
                if personal && let Some(id) = json.as_str() {
                    *json = self.standins.id(id).into();
                }
            }
            Builtin::Instant | Builtin::Duration if !personal => {}
            // When it was is moved by up to a year, so what is drawn of it
            // is still a time.
            Builtin::Instant => {
                if let Some(text) = json.as_str() {
                    let day = text.get(..10).and_then(jadpo_std::date_number);
                    if let Some(day) = day {
                        self.standins.met(&jadpo_value::Value::Date(day), &[]);
                        let day = self.standins.date(day).unwrap_or(day);
                        let rest = text.get(10..).unwrap_or("");
                        *json = format!("{}{rest}", jadpo_std::format_date(day)).into();
                    }
                }
            }
            Builtin::Money
            | Builtin::Quantity(_)
            | Builtin::Percentage
            | Builtin::ZonedTime
            | Builtin::Unit
            | Builtin::PageSize
            | Builtin::PluralCount
            | Builtin::RecordVersion
                if !personal => {}
            Builtin::Money | Builtin::Quantity(_) => {
                // Its amount is theirs, and its currency or unit is not.
                if let Some(amount) = json.get_mut("amount") {
                    self.amount(amount);
                } else {
                    self.blank(json);
                }
            }
            _ => self.blank(json),
        }
    }

    fn amount(&self, json: &mut Json) {
        let text = match &*json {
            Json::String(text) => text.clone(),
            held => held.to_string(),
        };
        self.standins.number_met(&text, &[]);
        let stand = self.text(&text);
        *json = match (&*json, stand.parse::<i64>()) {
            (Json::Number(_), Ok(stand)) => stand.into(),
            (Json::Number(_), Err(_)) => 0.into(),
            _ => stand.into(),
        };
    }

    /// The name of something an address holds, when the app gave it.
    fn name<'n>(&self, name: &'n str) -> &'n str {
        let known = reports::every(self.app).any(|field| field.name == name)
            || ["sort", "after", "saved", "at"].contains(&name);
        if known { name } else { "?" }
    }

    /// `text`, sent for `name`: as it was when it is an id or one of the
    /// choices the app wrote, and otherwise its stand-in.
    fn sent(&self, name: &str, text: &str) -> String {
        if reports::is_uuid(text) || matches!(text, "yes" | "no" | "") {
            return text.to_string();
        }
        let written = reports::every(self.app)
            .filter(|field| field.name == name)
            .any(|field| {
                let asks = match &field.asks {
                    Asks::Several(of) => of,
                    asks => asks,
                };
                match asks {
                    Asks::Value { values, .. } => values.iter().any(|value| value == text),
                    // The id of one a counting column numbers.
                    Asks::Record(_) | Asks::Basket(_) => reports::is_id(text),
                    _ => false,
                }
            });
        match written {
            true => text.to_string(),
            false => self.text(text),
        }
    }

    /// `path`, whose placeholders are `segments`': an id stays.
    fn path(&self, path: &str, segments: &[PageSegment]) -> String {
        path.split('/')
            .skip(1)
            .enumerate()
            .fold(String::new(), |mut out, (at, part)| {
                out.push('/');
                match segments.get(at) {
                    Some(PageSegment::Param(_)) if !reports::is_id(part) => {
                        let text = super::percent_decode(part, false).unwrap_or_default();
                        out.push_str(&super::percent_encode(&self.text(&text)));
                    }
                    _ => out.push_str(part),
                }
                out
            })
    }
}

/// Answers a page's half of a report: 202 whatever becomes of it, or why it
/// can't be read.
#[cold]
#[inline(never)]
pub(super) async fn answer(
    app: &App<'_>,
    own: Option<&str>,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
) -> Response {
    let refused = |why| runtime_failure(why, request_id, None);
    let key = format!("page report {}", client_address(ctx));
    if let Some(limited) = counted(ctx, &key, LIMIT, request_id).await {
        return limited;
    }
    if !identity::sent_from_here(request, ctx.started().auth()) {
        return refused(super::pages::ELSEWHERE);
    }
    if request.too_large || request.body.len() > MOST_REPORT {
        return refused(super::REQUEST_TOO_LARGE);
    }
    let taken = Response {
        status: 202,
        headers: vec![("cache-control".into(), "no-store".into())],
        ..Response::default()
    };
    if crate::recording::refused(ctx.host()) {
        return taken;
    }
    let Ok(sent) = serde_json::from_slice::<Json>(&request.body) else {
        return refused(super::INVALID_REQUEST);
    };
    // One that can't be placed is no fault of the page's that sent it, and
    // its reader's console says nothing of it.
    if let Some(report) = Report::read(app, &sent) {
        report.log(ctx, app, own, request_id).await;
    }
    taken
}

/// Whether `request` is a page's half of a report.
pub(super) fn is_report(request: &Request, app: &App<'_>) -> bool {
    request.path == PATH && request.method == "POST" && app.table.script.is_some()
}

/// What went wrong, as a page may say it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum What {
    /// Jadpo's script or a component's stopped with an error.
    Script,
    /// An answer made before the one the page had was put in its place.
    Order,
    /// Nothing failed, but a component still says what it did before its
    /// page was drawn anew (chunk PG18).
    Old,
    /// A box no longer holds what was saved from it.
    Lost,
    /// What the page was sent was out of date, and it heard of no change.
    Stale,
}

/// Where an error was, in a script Jadpo served.
struct Place<'r> {
    /// The component's name; `None` for Jadpo's own.
    component: Option<&'r str>,
    line: u64,
    column: u64,
}

/// A page's half, read against the plan.
struct Report<'r> {
    page: [u8; 16],
    name: &'r str,
    segments: &'r [PageSegment],
    path: &'r str,
    what: What,
    error: &'r str,
    message: &'r str,
    places: Vec<Place<'r>>,
    /// The element that is wrong, and the component or the field it is.
    on: Option<(&'r str, &'r str)>,
    sent: &'r Json,
}

impl<'r> Report<'r> {
    fn read(app: &App<'r>, sent: &'r Json) -> Option<Report<'r>> {
        let text = |name: &str| sent.get(name).and_then(Json::as_str);
        let path = text("path").filter(|path| path.len() <= 2048)?;
        let (name, segments) = match app.routes.find("GET", path) {
            Found::Page(at) => {
                let page = app.table.pages.get(at as usize)?;
                (page.name.as_str(), page.segments.as_slice())
            }
            Found::Form(at) => (app.table.forms.get(at as usize)?.name.as_str(), &[][..]),
            _ => return None,
        };
        let script = app.table.script.as_ref()?;
        if !script.journeys.iter().any(|held| held == name) {
            return None;
        }
        let what = match text("what")? {
            "script" => What::Script,
            "order" => What::Order,
            "old" => What::Old,
            "lost" => What::Lost,
            "stale" => What::Stale,
            _ => return None,
        };
        let places: Vec<Place<'r>> = sent
            .get("at")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
            .take(MOST_PLACES)
            .filter_map(|at| {
                let path = at.get(0)?.as_str()?;
                let (line, column) = (at.get(1)?.as_u64()?, at.get(2)?.as_u64()?);
                if path == SCRIPT_PATH {
                    return Some(Place {
                        component: None,
                        line,
                        column,
                    });
                }
                let mut components = app.table.components.iter();
                let held = components.find(|held| held.path == path)?;
                Some(Place {
                    component: Some(&held.name),
                    // Its file begins on the second line of what is served.
                    line: line.saturating_sub(1),
                    column,
                })
            })
            .collect();
        let on = sent.get("on").and_then(|on| {
            let (held, name) = (element(on.get(0)?)?, on.get(1)?.as_str()?);
            let known = match what {
                What::Old => app.table.components.iter().any(|held| held.name == name),
                What::Lost => reports::asked(app).contains_key(name),
                _ => false,
            };
            known.then_some((held, name))
        });
        if matches!(what, What::Old | What::Lost) && on.is_none() {
            return None;
        }
        // One of no script of the app's is somebody else's, as an
        // extension's is, or a page's from another release.
        if what == What::Script && places.is_empty() {
            return None;
        }
        Some(Report {
            page: text("page").and_then(super::magic_links::parse_uuid)?,
            name,
            segments,
            path,
            what,
            error: text("name")
                .filter(|name| {
                    (1..=40).contains(&name.len())
                        && name.bytes().all(|byte| byte.is_ascii_alphanumeric())
                })
                .unwrap_or("Error"),
            message: text("message").unwrap_or(""),
            places,
            on,
            sent,
        })
    }

    /// The same for the same fault whoever met it.
    fn fingerprint(&self) -> String {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"browser\n");
        let own = self.places.iter().find(|place| place.component.is_some());
        let place = own.or(self.places.first()).map(|place| {
            let (name, line) = (place.component.unwrap_or("jadpo"), place.line);
            format!("{name}:{line}")
        });
        for part in [
            self.name,
            self.did(),
            self.error,
            match (&place, self.on) {
                (Some(place), _) => place.as_str(),
                (None, Some((_, name))) => name,
                (None, None) => "-",
            },
        ] {
            hasher.update(part.as_bytes());
            hasher.update(b"\n");
        }
        let hash = hasher.finalize().to_hex();
        format!("fp_{}", hash.as_str().get(..16).unwrap_or_default())
    }

    fn did(&self) -> &'static str {
        match self.what {
            What::Script => "script_failed",
            What::Order => "answer_out_of_order",
            What::Old => "component_not_updated",
            What::Lost => "saved_value_lost",
            What::Stale => "answer_out_of_date",
        }
    }

    async fn log(&self, ctx: &Ctx<'_>, app: &App<'_>, own: Option<&str>, request_id: &str) {
        let host = ctx.host();
        let fingerprint = self.fingerprint();
        let times = host.reported().times(&fingerprint);
        if times != 1 {
            // Each is counted, and said at 10, 100, 1,000 and so on.
            if times
                .checked_ilog10()
                .is_some_and(|zeros| 10u64.pow(zeros) == times)
            {
                let mut fields = Map::new();
                fields.insert("fingerprint".into(), fingerprint.into());
                fields.insert(
                    "page".into(),
                    json!({ "name": self.name, "did": self.did() }),
                );
                fields.insert("times".into(), times.into());
                host.log(crate::recording::AGAIN, fields);
            }
            return;
        }
        let standins = StandIns::new(host, ctx.now());
        let asked = reports::asked(app);
        let walk = Walk {
            app,
            standins: &standins,
            asked: &asked,
        };
        let (steps, answers) = self.steps(&walk);
        let (sent, missing) = self.answers(ctx, app, &answers).await;
        let error = (self.what == What::Script).then(|| {
            let at: Vec<Json> = self
                .places
                .iter()
                .map(|place| {
                    json!({
                        "script": place.component.unwrap_or("jadpo"),
                        "line": place.line,
                        "column": place.column,
                    })
                })
                .collect();
            json!({ "name": self.error, "message": self.message(app, own, &walk), "at": at })
        });
        let size = |name: &str| {
            let held = self.sent.get(name);
            let side = |at: usize| held?.get(at)?.as_u64().filter(|side| *side <= 100_000);
            Some(json!([side(0)?, side(1)?]))
        };
        let plain = |name: &str| {
            let held = self.sent.get(name)?.as_str()?;
            let fits = held.len() <= 64
                && held
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"/_+-".contains(&byte));
            fits.then_some(held)
        };
        let mut fields = Map::new();
        fields.insert("request_id".into(), request_id.into());
        fields.insert("fingerprint".into(), fingerprint.into());
        fields.insert("times".into(), 1.into());
        fields.insert(
            "page".into(),
            json!({
                "name": self.name,
                "did": self.did(),
                "path": walk.path(self.path, self.segments),
                "error": error,
                "element": self.on.map(|(element, _)| element),
                "component": self.on.filter(|_| self.what == What::Old).map(|(_, name)| name),
                "field": self.on.filter(|_| self.what == What::Lost).map(|(_, name)| name),
            }),
        );
        fields.insert(
            "browser".into(),
            json!({
                "time_zone": plain("zone"),
                "language": plain("language"),
                "screen": size("screen"),
                "window": size("window"),
                "steps": steps,
                "steps_dropped": self.sent.get("dropped").and_then(Json::as_u64).unwrap_or(0),
            }),
        );
        fields.insert("sent".into(), sent.into());
        fields.insert("sent_missing".into(), missing.into());
        host.log(crate::recording::EVENT, fields);
    }

    /// The error's message with every word hidden but those the scripts
    /// themselves or a browser's own errors are written with.
    ///
    /// `own` is Jadpo's script, which only a program with such a page holds.
    fn message(&self, app: &App<'_>, own: Option<&str>, walk: &Walk<'_>) -> String {
        let of = |name: &str| {
            let mut components = app.table.components.iter();
            components.find(|held| held.name == name)
        };
        let sources: Vec<&str> = own
            .into_iter()
            .chain(
                self.places
                    .iter()
                    .filter_map(|place| Some(of(place.component?)?.text.as_str())),
            )
            .collect();
        let known = |word: &str| {
            words(BROWSERS).any(|held| held.eq_ignore_ascii_case(word))
                || sources
                    .iter()
                    .any(|text| words(text).any(|held| held == word))
        };
        let message: String = self.message.chars().take(MOST_MESSAGE).collect();
        let mut out = String::new();
        let mut rest = message.as_str();
        while let Some(first) = rest.chars().next() {
            let end = rest.find(|c| !is_word(c)).unwrap_or(rest.len());
            if end == 0 {
                out.push(first);
                rest = rest.get(first.len_utf8()..).unwrap_or("");
                continue;
            }
            let (word, after) = rest.split_at(end);
            match known(word) {
                true => out.push_str(word),
                false => out.push_str(&walk.text(word)),
            }
            rest = after;
        }
        out
    }

    /// What was done on the page, in order, and the id of each answer it had.
    fn steps(&self, walk: &Walk<'_>) -> (Vec<Json>, Vec<[u8; 16]>) {
        let mut answers = vec![self.page];
        let steps = self
            .sent
            .get("steps")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
            .take(MOST_STEPS)
            .filter_map(|step| {
                let at = step.get(0)?.as_u64()?;
                let text = |at: usize| step.get(at).and_then(Json::as_str);
                let mut said = match text(1)? {
                    did @ ("click" | "dragstart" | "drop") => {
                        json!({ "did": did, "element": element(step.get(2)?)? })
                    }
                    "key" => json!({
                        "did": "key",
                        "key": KEYS.iter().find(|key| Some(**key) == text(3))?,
                        "element": element(step.get(2)?)?,
                    }),
                    "typed" => {
                        let value = step.get(3)?;
                        let name = text(4).unwrap_or("");
                        json!({
                            "did": "typed",
                            "element": element(step.get(2)?)?,
                            "field": walk.name(name),
                            "value": match value {
                                Json::Bool(_) => value.clone(),
                                _ => typed(walk, name, value.as_str()?).into(),
                            },
                        })
                    }
                    "ask" => {
                        let how = text(3)?;
                        let mut said = json!({ "did": "asked", "ask": step.get(2)?.as_u64()? });
                        let how = match how {
                            "refresh" | "check" => how.into(),
                            "press" => {
                                put(&mut said, "button", self.button(walk.app, text(4)).into());
                                how.into()
                            }
                            "call" => {
                                let (name, values) = self.call(walk, text(4)?, step.get(5)?)?;
                                put(&mut said, "call", name.into());
                                put(&mut said, "values", values);
                                how.into()
                            }
                            _ => return None,
                        };
                        put(&mut said, "for", how);
                        said
                    }
                    "got" => {
                        let ask = step.get(2)?.as_u64()?;
                        let id = text(3).and_then(super::magic_links::parse_uuid);
                        let number = id.map(|id| {
                            answers
                                .iter()
                                .position(|held| *held == id)
                                .unwrap_or_else(|| {
                                    answers.push(id);
                                    answers.len() - 1
                                })
                        });
                        json!({ "did": "arrived", "ask": ask, "answer": number })
                    }
                    "lost" => json!({ "did": "lost", "ask": step.get(2)?.as_u64()? }),
                    _ => return None,
                };
                put(&mut said, "at", at.into());
                Some(said)
            })
            .collect();
        (steps, answers)
    }

    /// The button pressed, in the plan's names.
    fn button(&self, app: &App<'_>, at: Option<&str>) -> Option<String> {
        let mut pages = app.table.pages.iter();
        let page = pages.find(|page| page.name == self.name)?;
        let (stage, button) = reports::pressed(page, at?)?;
        Some(format!("{}.{}", stage.name, button.name))
    }

    /// The call a component made, in the plan's names, and what it sent.
    fn call(&self, walk: &Walk<'_>, name: &str, values: &Json) -> Option<(String, Json)> {
        let pages = walk.app.table.pages.iter();
        let mut calls = pages
            .filter(|page| page.name == self.name)
            .flat_map(|page| &page.component)
            .flat_map(|component| &component.calls);
        let call = calls.find(|call| call.name == name)?;
        let mut values = values.as_object()?.clone();
        values.retain(|name, _| call.path.contains(name) || call.fields.contains(name));
        for (name, value) in &mut values {
            hidden(walk, name, value, 0);
        }
        Some((call.name.clone(), Json::Object(values)))
    }

    /// What the page was sent, in the order of `ids`, and whether any of it
    /// is missing.
    async fn answers(&self, ctx: &Ctx<'_>, app: &App<'_>, ids: &[[u8; 16]]) -> (Vec<Json>, bool) {
        let store = app
            .table
            .script
            .as_ref()
            .and_then(|held| held.store.as_ref());
        let database = store.and_then(|store| ctx.beside(store));
        let mut rows = Vec::new();
        if let Some(database) = database {
            let since = micros(ctx.now().saturating_sub(KEPT_MS));
            let params = [SqlValue::Uuid(self.page), since];
            for turn in 0..WAITS {
                rows = database.query_once(READ, &params).await.unwrap_or_default();
                let there = |id: &[u8; 16]| {
                    rows.iter()
                        .any(|row| matches!(row.first(), Some(SqlValue::Uuid(held)) if held == id))
                };
                // The last may still be being written: a script may stop as
                // soon as its page is there.
                if ids.iter().all(there) || turn + 1 == WAITS {
                    break;
                }
                ctx.host().sleep(WAIT_MS).await;
            }
        }
        let mut whole: Vec<(&str, Json)> = Vec::new();
        for row in &rows {
            if let [_, _, SqlValue::Text(digest), SqlValue::Text(body)] = row.as_slice()
                && let Ok(body) = serde_json::from_str(body)
            {
                whole.push((digest, body));
            }
        }
        let mut missing = false;
        let mut said: Vec<&str> = Vec::new();
        let mut places: Vec<(&str, usize)> = Vec::new();
        let out = ids
            .iter()
            .enumerate()
            .map(|(number, id)| {
                let row = rows.iter().find_map(|row| match row.as_slice() {
                    [
                        SqlValue::Uuid(held),
                        SqlValue::Timestamp(at),
                        SqlValue::Text(digest),
                        _,
                    ] if held == id => Some((*at / 1000, digest.as_str())),
                    _ => None,
                });
                let held = row.and_then(|(at, digest)| {
                    let (_, body) = whole.iter().find(|(held, _)| *held == digest)?;
                    Some((at, digest, body))
                });
                let Some((at, digest, body)) = held else {
                    missing = true;
                    return Json::Null;
                };
                // The same as one before is said once.
                if said.contains(&digest) {
                    let same = places.iter().find(|(held, _)| *held == digest);
                    return json!({ "at": at, "same_as": same.map(|(_, at)| at) });
                }
                said.push(digest);
                places.push((digest, number));
                let mut body = body.clone();
                put(&mut body, "at", at.into());
                body
            })
            .collect();
        (out, missing)
    }
}

/// `text`, typed in the field `name`.
fn typed(walk: &Walk<'_>, name: &str, text: &str) -> String {
    let kind = match jadpo_std::date_number(text) {
        Some(_) => Kind::Date,
        None => Kind::Text,
    };
    let held = walk.sent(name, text);
    if held == text {
        return held;
    }
    let typed = walk.standins.typed(kind, text, std::iter::empty());
    typed.value.unwrap_or_default()
}

/// What a call sent for `name`, hidden.
fn hidden(walk: &Walk<'_>, name: &str, json: &mut Json, deep: usize) {
    if deep > MOST_DEEP {
        *json = Json::Null;
        return;
    }
    match json {
        Json::String(text) => *text = typed(walk, name, text),
        Json::Number(number) => {
            let text = number.to_string();
            walk.standins.number_met(&text, &[]);
            *json = walk.text(&text).parse::<i64>().map_or(0.into(), Json::from);
        }
        Json::Array(items) => {
            for item in items {
                hidden(walk, name, item, deep + 1);
            }
        }
        Json::Object(fields) => {
            let was = std::mem::take(fields);
            for (name, mut item) in was {
                hidden(walk, &name, &mut item, deep + 1);
                let known = walk.asked.contains_key(name.as_str())
                    || reports::every(walk.app).any(|field| field.name == name);
                let name = if known { name } else { walk.text(&name) };
                fields.insert(name, item);
            }
        }
        _ => {}
    }
}

/// An element, as its place among its parent's from the page's body down,
/// and what it is: `"2/0/1 button"`.
fn element(json: &Json) -> Option<&str> {
    let text = json.as_str().filter(|text| text.len() <= 240)?;
    let (path, kind) = text.split_once(' ')?;
    let numbers = path.is_empty()
        || (path.split('/').count() <= MOST_DEEP
            && path.split('/').all(|at| {
                !at.is_empty() && at.len() <= 5 && at.bytes().all(|b| b.is_ascii_digit())
            }));
    let named = kind.len() <= 30
        && kind
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    (numbers && named).then_some(text)
}

/// The keys a page says were pressed: none that types anything.
const KEYS: [&str; 12] = [
    "Enter",
    "Escape",
    "Tab",
    " ",
    "ArrowLeft",
    "ArrowRight",
    "ArrowUp",
    "ArrowDown",
    "Home",
    "End",
    "PageUp",
    "PageDown",
];

/// The words browsers write their own errors with.
const BROWSERS: &str = "cannot can't read set property properties of undefined null reading setting is not a an function the to on in at or and be was with for from no as by it that has have must \
 defined constructor iterable object value invalid expected unexpected token end input json parse valid is not assignment constant variable maximum call stack size exceeded failed execute \
 selector node element document window parameter type argument arguments required but only present before initialization access lexical declaration cannot convert symbol string number \
 bigint array length date time zone range out regular expression unterminated missing after list identifier strict mode private field class extends super already been declared \
 uncaught promise evaluating undefined's result such key does exist child this method interface incorrect";

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$')
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !is_word(c) && c != '\'')
        .flat_map(|word| std::iter::once(word).chain(word.split('\'')))
        .filter(|word| !word.is_empty())
}
