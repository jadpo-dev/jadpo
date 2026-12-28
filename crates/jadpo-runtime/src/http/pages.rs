//! Drawing a page (area 22, "Drawing pages"; chunk PG6). A `GET` of a
//! page's address becomes a `GET` of the route it reads, answered with the
//! same credentials, checks and limits as any caller's, and what that
//! answered is drawn as finished HTML. The page never sees anything its
//! route wouldn't send this caller.

use jadpo_std::http::{RouteTable, Segment};
use jadpo_std::pages::{PagePlan, PageSegment, PageStage};
use jadpo_std::translation::TranslationEntry;
use jadpo_std::{HttpMethod, LocalePlan, email::escape_html};
use jadpo_value::json::Path;
use jadpo_value::{Fault, Value};

use super::trie::{Found, Methods, segments};
use super::{App, Reading, Request, Response, UNAVAILABLE, placeholders, runtime_failure};
use crate::Ctx;
use crate::ctx::PageReader;

/// What page `number` asks its route: the request with the route's path,
/// each placeholder as the page's address was sent it, and what finding
/// that route gives.
pub(super) fn asked(
    table: &RouteTable,
    number: u32,
    request: &Request,
) -> Option<(Request, Found)> {
    let page = table.pages.get(number as usize)?;
    let route = table.routes.get(page.load as usize)?;
    let sent: Vec<&str> = segments(&request.path).collect();
    let mut path = String::new();
    for segment in &route.segments {
        path.push('/');
        match segment {
            Segment::Fixed(text) => path.push_str(text),
            Segment::Param { name, .. } => {
                let at = page
                    .segments
                    .iter()
                    .position(|own| matches!(own, PageSegment::Param(own) if own == name))?;
                path.push_str(sent.get(at)?);
            }
        }
    }
    if path.is_empty() {
        path.push('/');
    }
    let asked = Request {
        path,
        // The route answers its own query fields, which the page has none
        // of; what the address carries is the page's.
        query: None,
        ..request.clone()
    };
    let found = Found::Route {
        route: Some(page.load),
        allow: Methods::of(HttpMethod::Get),
    };
    Some((asked, found))
}

/// `response`, the route's answer to page `reader.page`, with who its
/// caller is of the people the page tells apart left on `ctx`: each found
/// by reading the record under the grants that name them. A page `only:`
/// keeps to others is refused, whatever the route answered.
pub(super) async fn read_by(
    app: &App<'_>,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    mut reader: Box<PageReader>,
    response: Response,
) -> Response {
    let Some(page) = app.table.pages.get(reader.page as usize) else {
        return response;
    };
    if response.status != 200 || page.people.is_empty() {
        ctx.set_page(Some(reader));
        return response;
    }
    let mut reading = Reading::new(app.codecs, Vec::new());
    let key = placeholders(app, page.load, request, &mut reading)
        .into_iter()
        .nth(page.record as usize)
        .flatten();
    let Some(key) = key else {
        return runtime_failure(UNAVAILABLE, request_id, None);
    };
    for (place, person) in (0u32..).zip(&page.people) {
        let found =
            crate::read::read_detached(ctx, &person.read, app.json, std::slice::from_ref(&key), 0)
                .await;
        match found {
            Ok(crate::read::Found::Value(_)) => reader.people.push(place),
            Ok(_) | Err(crate::read::Interrupt::Failed(_)) => {}
            // Not known is never taken for no: the page would say
            // something that isn't true for them.
            Err(_) => return runtime_failure(UNAVAILABLE, request_id, None),
        }
    }
    if !page.only.is_empty() && !page.only.iter().any(|kept| reader.people.contains(kept)) {
        return runtime_failure(NOT_FOR_YOU, request_id, None);
    }
    ctx.set_page(Some(reader));
    response
}

/// What someone `only:` leaves out is told.
const NOT_FOR_YOU: (u16, &str, &str) = (403, "not_permitted", "This page isn't for your account.");

/// `response`, page `number`'s route's answer, drawn. The headers the
/// route set are kept but for those about its body.
pub(super) fn drawn(
    app: &App<'_>,
    locales: Option<&LocalePlan>,
    (number, people): (u32, &[u32]),
    request: &Request,
    mut response: Response,
) -> Response {
    let Some(page) = app.table.pages.get(number as usize) else {
        return response;
    };
    let locale = locales.map_or(0, |plan| {
        jadpo_value::locale::from_accept_language(request.header("accept-language"), plan)
    });
    let answered = serde_json::from_slice::<serde_json::Value>(&response.body).ok();
    let body = if response.status == 200 {
        let shown = locales
            .and_then(|plan| Some((plan, answered.as_ref()?)))
            .and_then(|(plan, json)| body(app, (page, people), json, locale, plan));
        match shown {
            Some(shown) => shown,
            None => {
                // The compiler proves the words and the answer agree, so
                // this is a defect in Jadpo, and says nothing of the record.
                response.status = 500;
                message("This page can't be shown.")
            }
        }
    } else {
        // The language files' wording, as a client app would show it, and
        // the failure's own `message` for an app with none.
        let error = answered.as_ref().and_then(|json| json.get("error"));
        let worded = locales
            .and_then(|plan| Some((plan, error?)))
            .and_then(|(plan, error)| refusal(app, &page.api, error, locale, plan));
        match (
            worded,
            error.and_then(|error| error.get("message")?.as_str()),
        ) {
            (Some(worded), _) => message(&worded),
            (None, Some(own)) => message(own),
            (None, None) => message("This page can't be shown."),
        }
    };
    response
        .headers
        .retain(|(name, _)| !OWN.contains(&name.to_ascii_lowercase().as_str()));
    response.headers.extend(
        [
            ("content-type", "text/html; charset=utf-8"),
            // A page can show one person's record: no cache keeps it.
            ("cache-control", "no-store"),
            ("vary", "accept-language"),
            ("referrer-policy", "same-origin"),
            ("x-content-type-options", "nosniff"),
            ("content-security-policy", POLICY),
        ]
        .map(|(name, value)| (name.to_string(), value.to_string())),
    );
    response.body = document(&body, locale).into_bytes();
    response
}

/// Nothing runs and nothing loads from elsewhere: a page is its HTML.
const POLICY: &str = "default-src 'none'; style-src 'self'; img-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

/// The headers a page sets itself, in place of its route's.
const OWN: [&str; 7] = [
    "content-type",
    "content-length",
    "cache-control",
    "vary",
    "referrer-policy",
    "x-content-type-options",
    "content-security-policy",
];

/// A page's title and what is under it, escaped.
struct Body {
    title: String,
    inside: String,
}

fn message(text: &str) -> Body {
    Body {
        title: escape_html(text),
        inside: String::new(),
    }
}

/// The page at the stage its route answered; `None` when the answer isn't
/// one the page was checked against.
fn body(
    app: &App<'_>,
    (page, people): (&PagePlan, &[u32]),
    json: &serde_json::Value,
    locale: u32,
    plan: &LocalePlan,
) -> Option<Body> {
    let output = app.table.routes.get(page.load as usize)?.output?;
    let record = app
        .codecs
        .read(output, json, &Path::default(), &mut Vec::new())?;
    let Value::Variant(at) = field(&record, &page.stage)? else {
        return None;
    };
    let stage: &PageStage = page.stages.iter().find(|stage| *stage.name == *at.name)?;
    let words = stage.words_for(people, page.made_for);
    let title = said(&words.title, &record, locale, plan).ok()?;
    let say = match &words.say {
        Some(entry) => said(entry, &record, locale, plan).ok()?,
        None => String::new(),
    };
    Some(Body {
        title: escape_html(&title),
        inside: if say.is_empty() {
            String::new()
        } else {
            format!("<p>{}</p>", escape_html(&say))
        },
    })
}

/// What the language files say of `error`, a failure as its route
/// answered it.
fn refusal(
    app: &App<'_>,
    api: &str,
    error: &serde_json::Value,
    locale: u32,
    plan: &LocalePlan,
) -> Option<String> {
    let code = error.get("code")?.as_str()?;
    let refusal = app
        .table
        .refusals
        .iter()
        .find(|refusal| refusal.api == api && refusal.code == code)?;
    let codecs = refusal
        .failure
        .as_ref()
        .and_then(|key| app.table.failure(key));
    let args = refusal
        .words
        .params
        .iter()
        .map(|param| {
            let json = error.get("details")?.get(&param.name)?;
            let codec = codecs?
                .client
                .iter()
                .find(|(name, _)| *name == param.name)?;
            let value = app
                .codecs
                .read(codec.1, json, &Path::default(), &mut Vec::new())?;
            let shown = match jadpo_value::present::client_field(&value, tag(locale)).ok()? {
                Some(shown) => shown,
                None => json.as_str()?.to_string(),
            };
            Some(Value::text(&shown))
        })
        .collect::<Option<Vec<Value>>>()?;
    translated(&refusal.words, &args, locale, plan).ok()
}

fn field<'v>(record: &'v Value, name: &str) -> Option<&'v Value> {
    match record {
        Value::Record(record) => record.get(name),
        _ => None,
    }
}

/// `entry`'s wording, its placeholders written from `record`.
fn said(
    entry: &TranslationEntry,
    record: &Value,
    locale: u32,
    plan: &LocalePlan,
) -> Result<String, Fault> {
    let args = entry
        .params
        .iter()
        .map(|param| field(record, &param.name).cloned().ok_or(Fault::Shape))
        .collect::<Result<Vec<Value>, Fault>>()?;
    translated(entry, &args, locale, plan)
}

fn translated(
    entry: &TranslationEntry,
    args: &[Value],
    locale: u32,
    plan: &LocalePlan,
) -> Result<String, Fault> {
    let (name, _) = jadpo_std::LOCALES
        .get(locale as usize)
        .ok_or(Fault::Shape)?;
    let locale = Value::variant(jadpo_std::LOCALE, locale, name, Vec::new());
    match jadpo_value::present::translate(entry, &locale, args, plan)? {
        Value::Text(text) => Ok(text.to_string()),
        _ => Err(Fault::Shape),
    }
}

fn tag(locale: u32) -> &'static str {
    jadpo_std::LOCALES
        .get(locale as usize)
        .map_or("en", |(_, tag)| *tag)
}

fn document(body: &Body, locale: u32) -> String {
    let lang = tag(locale);
    let dir = match jadpo_value::locale::direction(locale) {
        Value::Variant(direction) if direction.ordinal == 1 => " dir=\"rtl\"",
        _ => "",
    };
    let Body { title, inside } = body;
    format!(
        "<!doctype html>\n<html lang=\"{lang}\"{dir}><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title}</title></head><body><main><h1>{title}</h1>{inside}</main></body></html>\n"
    )
}
