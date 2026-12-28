//! Drawing a page (area 22, "Drawing pages"; chunk PG6). A `GET` of a
//! page's address becomes a `GET` of the route it reads, answered with the
//! same credentials, checks and limits as any caller's, and what that
//! answered is drawn as finished HTML. The page never sees anything its
//! route wouldn't send this caller.

use jadpo_std::http::{CSRF_HEADER, RouteTable, Segment};
use jadpo_std::pages::{PageButton, PageNeed, PagePlan, PageSegment, PageStage};
use jadpo_std::translation::TranslationEntry;
use jadpo_std::{HttpMethod, LocalePlan, email::escape_html};
use jadpo_value::json::Path;
use jadpo_value::{Fault, Value};

use super::trie::{Found, Methods, segments};
use super::{
    App, BODY_LIMIT, INVALID_REQUEST, REQUEST_TOO_LARGE, ROUTE_NOT_FOUND, Reading, Request,
    Response, UNAVAILABLE, identity, limited_request, percent_decode, placeholders,
    runtime_failure,
};
use crate::ctx::PageReader;
use crate::{Ctx, Executor};

/// Answers a request for page `number`: drawn for a `GET`; for a `POST`,
/// its button's route called, then the page opened afresh, or drawn again
/// saying why it was refused.
pub(super) async fn answer(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    number: u32,
) -> Response {
    let sent = request.method == "POST";
    let label = app.routes.page_label(number, sent);
    let Some(page) = app.table.pages.get(number as usize) else {
        return runtime_failure(ROUTE_NOT_FOUND, request_id, None);
    };
    let mut refused = None;
    if sent {
        let mut answered = pressed(app, executor, ctx, request, request_id, page).await;
        if answered.status < 400 {
            answered.route = label;
            return answered;
        }
        refused = Some(answered);
    }
    let Some((asked, route)) = asked(app.table, page, page.load, request) else {
        return runtime_failure(ROUTE_NOT_FOUND, request_id, None);
    };
    ctx.set_page(Some(Box::new(PageReader {
        page: number,
        people: Vec::new(),
    })));
    let response =
        crate::boxed(|| limited_request(app, executor, ctx, &asked, request_id, route)).await;
    let people = ctx
        .take_page()
        .map_or_else(Vec::new, |reader| reader.people);
    let shown = Shown {
        page,
        people: &people,
        key: ctx.new_id().map(|id| crate::uuid_text(&id)),
        csrf: identity::csrf_token(app.table, request),
        refused: refused.as_ref(),
    };
    let mut response = drawn(app, executor.plan().locales, &shown, request, response);
    response.route = label;
    response
}

/// What a page's button sends: which one, `<stage>.<name>`, the key that
/// makes pressing it twice do it once, and the session's CSRF token.
const PRESS: &str = "_press";
const KEY: &str = "_key";
const CSRF: &str = "_csrf";

/// The route of the button a `POST` pressed, called as any caller calls
/// it; a redirect back to the page once it is done, so reloading the page
/// never presses it again.
async fn pressed(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    page: &PagePlan,
) -> Response {
    if request.too_large || request.body.len() > BODY_LIMIT {
        return runtime_failure(REQUEST_TOO_LARGE, request_id, None);
    }
    // A form needs no script to be posted from anywhere, so where it came
    // from is checked whoever is signed in.
    if !identity::sent_from_here(request, ctx.started().auth()) {
        return runtime_failure(ELSEWHERE, request_id, None);
    }
    let form = form(request);
    let field = |name: &str| {
        form.iter()
            .find(|(sent, _)| sent == name)
            .map(|(_, value)| value.as_str())
    };
    let button = field(PRESS)
        .and_then(|press| press.split_once('.'))
        .and_then(|(stage, name)| {
            page.stages
                .iter()
                .find(|held| held.name == stage)?
                .buttons
                .iter()
                .find(|held| held.name == name)
        });
    let Some((mut call, found)) = button.and_then(|b| asked(app.table, page, b.route, request))
    else {
        return runtime_failure(INVALID_REQUEST, request_id, None);
    };
    let takes = button
        .and_then(|button| app.table.routes.get(button.route as usize))
        .is_some_and(|route| route.input.is_some() && route.method != HttpMethod::Delete);
    if takes {
        call.headers
            .push(("content-type".into(), "application/json".into()));
        call.body = b"{}".to_vec();
    }
    for (name, field) in [
        (super::idempotency::HEADER, field(KEY)),
        (CSRF_HEADER, field(CSRF)),
    ] {
        call.headers
            .extend(field.map(|value| (name.to_string(), value.to_string())));
    }
    let answered =
        crate::boxed(|| limited_request(app, executor, ctx, &call, request_id, found)).await;
    if answered.status >= 400 {
        return answered;
    }
    let mut headers = vec![
        ("location".to_string(), own_path(&request.path)),
        ("cache-control".to_string(), "no-store".to_string()),
    ];
    headers.extend(
        answered
            .headers
            .into_iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie")),
    );
    Response {
        status: 303,
        headers,
        ..Response::default()
    }
}

/// What someone whose form didn't come from the page is told.
const ELSEWHERE: (u16, &str, &str) = (
    403,
    "not_permitted",
    "That wasn't sent from this page. Nothing was changed.",
);

/// `path` as a redirect on this site only: an address that starts with two
/// slashes, or a backslash a browser reads as one, names another site.
fn own_path(path: &str) -> String {
    let path: String = path.replace('\\', "%5C");
    format!("/{}", path.trim_start_matches('/'))
}

/// What a form was sent with, `application/x-www-form-urlencoded`; nothing
/// when it was sent as anything else, or can't be read.
fn form(request: &Request) -> Vec<(String, String)> {
    let typed = request.header("content-type").is_some_and(|value| {
        value
            .split(';')
            .next()
            .is_some_and(|kind| kind.trim().eq_ignore_ascii_case(FORM))
    });
    let Some(body) = typed
        .then(|| std::str::from_utf8(&request.body).ok())
        .flatten()
    else {
        return Vec::new();
    };
    body.split('&')
        .filter_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            Some((percent_decode(name, true)?, percent_decode(value, true)?))
        })
        .collect()
}

const FORM: &str = "application/x-www-form-urlencoded";

/// `request` as a caller of route `number` would send it: the route's own
/// method and path, each placeholder as the page's address was sent it, no
/// body and nothing that spoke of one; and what finding that route gives.
fn asked(
    table: &RouteTable,
    page: &PagePlan,
    number: u32,
    request: &Request,
) -> Option<(Request, Found)> {
    let route = table.routes.get(number as usize)?;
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
    let method = match (route.method, request.method.as_str()) {
        (HttpMethod::Get, "HEAD") => "HEAD",
        (method, _) => method.name(),
    };
    let asked = Request {
        method: method.to_string(),
        path,
        // The route answers its own query fields, which the page has none
        // of; what the address carries is the page's.
        query: None,
        headers: request
            .headers
            .iter()
            .filter(|(name, _)| {
                !NOT_THE_ROUTES
                    .iter()
                    .any(|own| name.eq_ignore_ascii_case(own))
            })
            .cloned()
            .collect(),
        body: Vec::new(),
        stream: None,
        too_large: false,
        ..request.clone()
    };
    let found = Found::Route {
        route: Some(number),
        allow: Methods::of(route.method),
    };
    Some((asked, found))
}

/// The headers of a page's request that aren't passed to its routes: those
/// about its body, and those only the page's own form fields give.
const NOT_THE_ROUTES: [&str; 4] = [
    "content-type",
    "content-length",
    super::idempotency::HEADER,
    CSRF_HEADER,
];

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

/// What a page is drawn with besides its route's answer.
struct Shown<'a> {
    page: &'a PagePlan,
    /// Who its reader is of the people it tells apart, by place.
    people: &'a [u32],
    /// What this drawing's buttons are pressed with once.
    key: Option<String>,
    csrf: Option<&'a str>,
    /// Why what was just sent was refused.
    refused: Option<&'a Response>,
}

/// `response`, the page's route's answer, drawn. The headers the
/// route set are kept but for those about its body.
fn drawn(
    app: &App<'_>,
    locales: Option<&LocalePlan>,
    shown: &Shown<'_>,
    request: &Request,
    mut response: Response,
) -> Response {
    let page = shown.page;
    let locale = locales.map_or(0, |plan| {
        jadpo_value::locale::from_accept_language(request.header("accept-language"), plan)
    });
    let answered = serde_json::from_slice::<serde_json::Value>(&response.body).ok();
    let body = if response.status == 200 {
        let drawn = locales
            .and_then(|plan| Some((plan, answered.as_ref()?)))
            .and_then(|(plan, json)| body(app, shown, json, locale, plan));
        match drawn {
            Some(mut drawn) => {
                if let Some(refused) = shown.refused {
                    response.status = refused.status;
                    response.code = refused.code.clone();
                    response.headers.extend(
                        refused
                            .headers
                            .iter()
                            .filter(|(name, _)| name.eq_ignore_ascii_case("retry-after"))
                            .cloned(),
                    );
                    let json = serde_json::from_slice(&refused.body).ok();
                    let why = why(app, page, json.as_ref(), locale, locales);
                    drawn.inside = format!(
                        "<p class=\"refused\" role=\"alert\">{}</p>{}",
                        escape_html(&why),
                        drawn.inside
                    );
                }
                drawn
            }
            None => {
                // The compiler proves the words and the answer agree, so
                // this is a defect in Jadpo, and says nothing of the record.
                response.status = 500;
                message("This page can't be shown.")
            }
        }
    } else {
        message(&why(app, page, answered.as_ref(), locale, locales))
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

/// Why a route refused, as it answered: the language files' wording, as a
/// client app would show it, and the failure's own `message` for an app
/// with none.
fn why(
    app: &App<'_>,
    page: &PagePlan,
    answered: Option<&serde_json::Value>,
    locale: u32,
    locales: Option<&LocalePlan>,
) -> String {
    let error = answered.and_then(|json| json.get("error"));
    let worded = locales
        .and_then(|plan| Some((plan, error?)))
        .and_then(|(plan, error)| refusal(app, &page.api, error, locale, plan));
    let own = || Some(error?.get("message")?.as_str()?.to_string());
    worded
        .or_else(own)
        .unwrap_or_else(|| "This page can't be shown.".to_string())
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
    shown: &Shown<'_>,
    json: &serde_json::Value,
    locale: u32,
    plan: &LocalePlan,
) -> Option<Body> {
    let Shown { page, people, .. } = *shown;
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
    let mut inside = String::new();
    if !say.is_empty() {
        inside = format!("<p>{}</p>", escape_html(&say));
    }
    for button in stage.buttons.iter().filter(|b| b.shown_to(people)) {
        inside.push_str(&press(shown, stage, button, &record, locale, plan)?);
    }
    Some(Body {
        title: escape_html(&title),
        inside,
    })
}

/// One button, a form of its own: it is sent to the page's own address,
/// which an `action` left out means.
fn press(
    shown: &Shown<'_>,
    stage: &PageStage,
    button: &PageButton,
    record: &Value,
    locale: u32,
    plan: &LocalePlan,
) -> Option<String> {
    let name = &button.name;
    let label = escape_html(&said(&button.words, record, locale, plan).ok()?);
    let look = if button.primary {
        "primary"
    } else {
        "secondary"
    };
    let mut out = format!("<form method=\"post\" class=\"{look}\">");
    let mut held = String::new();
    if let Some(needs) = &button.needs
        && !met(needs, record)?
    {
        let why = escape_html(&said(&needs.words, record, locale, plan).ok()?);
        out.push_str(&format!("<p class=\"needs\" id=\"needs-{name}\">{why}</p>"));
        held = format!(" disabled aria-describedby=\"needs-{name}\"");
    }
    // Each its own key, so trying one button never uses up another's.
    let key = shown.key.as_ref().map(|key| format!("{key}-{name}"));
    for (field, value) in [(KEY, key.as_deref()), (CSRF, shown.csrf)] {
        if let Some(value) = value {
            out.push_str(&format!(
                "<input type=\"hidden\" name=\"{field}\" value=\"{}\">",
                escape_html(value)
            ));
        }
    }
    out.push_str(&format!(
        "<button type=\"submit\" name=\"{PRESS}\" value=\"{}.{name}\"{held}>{label}</button></form>",
        stage.name
    ));
    Some(out)
}

/// Whether what a button waits for is so, of the record or of every row of
/// its list.
fn met(needs: &PageNeed, record: &Value) -> Option<bool> {
    let yes = |value: &Value| match field(value, &needs.field)? {
        Value::Bool(yes) => Some(*yes),
        _ => None,
    };
    let Some(list) = &needs.list else {
        return yes(record);
    };
    let Value::List(rows) = field(record, list)? else {
        return None;
    };
    rows.iter()
        .map(yes)
        .try_fold(true, |all, row| Some(all && row?))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn record(fields: &[(&str, Value)]) -> Value {
        Value::record(
            "OrderView",
            fields
                .iter()
                .map(|(name, value)| ((*name).into(), value.clone()))
                .collect(),
        )
    }

    #[test]
    fn a_button_waits_for_every_row_of_a_list() {
        let needs = PageNeed {
            list: Some("lines".into()),
            field: "packed".into(),
            words: TranslationEntry {
                key: String::new(),
                params: Vec::new(),
                wordings: Vec::new(),
            },
        };
        let lines = |packed: &[bool]| {
            let rows = packed
                .iter()
                .map(|yes| record(&[("packed", Value::Bool(*yes))]))
                .collect::<Vec<_>>();
            record(&[("lines", Value::list(rows))])
        };
        assert_eq!(met(&needs, &lines(&[true, true])), Some(true));
        assert_eq!(met(&needs, &lines(&[false, true])), Some(false));
        assert_eq!(met(&needs, &lines(&[])), Some(true));
        assert_eq!(met(&needs, &record(&[])), None);
    }

    #[test]
    fn a_press_goes_back_to_this_site_only() {
        assert_eq!(own_path("/orders/1"), "/orders/1");
        assert_eq!(own_path("//elsewhere.test/x"), "/elsewhere.test/x");
        assert_eq!(own_path("/\\elsewhere.test"), "/%5Celsewhere.test");
    }

    #[test]
    fn only_a_form_is_read_as_one() {
        let request = |kind: &str| Request {
            headers: vec![("content-type".into(), kind.into())],
            body: b"_press=placed.hand_over&name=A+%26+B&bad=%zz".to_vec(),
            ..Request::default()
        };
        let sent = form(&request("application/x-www-form-urlencoded; charset=utf-8"));
        assert_eq!(
            sent,
            [
                ("_press".to_string(), "placed.hand_over".to_string()),
                ("name".to_string(), "A & B".to_string()),
            ]
        );
        assert!(form(&request("text/plain")).is_empty());
    }
}
