//! Drawing a page (area 22, "Drawing pages"; chunk PG6). A `GET` of a
//! page's address becomes a `GET` of the route it reads, answered with the
//! same credentials, checks and limits as any caller's, and what that
//! answered is drawn as finished HTML. The page never sees anything its
//! route wouldn't send this caller.

use jadpo_std::http::{CSRF_HEADER, RouteTable, Segment};
use jadpo_std::pages::{
    PageButton, PageField, PageLeave, PageNeed, PagePlan, PageSegment, PageStage, page_class,
};
use jadpo_std::translation::TranslationEntry;
use jadpo_std::{HttpMethod, LocalePlan, email::escape_html};
use jadpo_value::json::Path;
use jadpo_value::{Fault, Value};

use super::forms::{self, Answers, Listed, Reader, Wrong};
use super::leaving::{self, Leaving};
use super::look::{FONT_PATH, LOOK, policy};
use super::trie::{Found, Methods, segments};
use super::{
    App, BODY_LIMIT, INTERNAL_FAULT, INVALID_REQUEST, REQUEST_TOO_LARGE, ROUTE_NOT_FOUND, Reading,
    Request, Response, UNAVAILABLE, identity, limited_request, percent_decode, placeholders,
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
    let locales = executor.plan().locales;
    let locale = locale(locales, request);
    let reader = locales.map(|plan| Reader { app, locale, plan });
    let mut refused = None;
    let mut fault = None;
    if sent {
        match pressed(
            app,
            executor,
            ctx,
            request,
            request_id,
            (number, page),
            reader,
        )
        .await
        {
            Ok(mut answered) => {
                answered.route = label;
                return answered;
            }
            Err(mut why) => {
                fault = why.response.fault.take();
                refused = Some(why);
            }
        }
    }
    let Some((asked, route)) = asked(app.table, &page.segments, page.load, request) else {
        return runtime_failure(ROUTE_NOT_FOUND, request_id, None);
    };
    ctx.set_page(Some(Box::new(PageReader {
        page: number,
        people: Vec::new(),
    })));
    let mut response =
        crate::boxed(|| limited_request(app, executor, ctx, &asked, request_id, route)).await;
    let people = ctx
        .take_page()
        .map_or_else(Vec::new, |reader| reader.people);
    // What the buttons it draws are chosen from.
    let mut listed = Vec::new();
    // The sites they leave for.
    let mut sites = Vec::new();
    if let Some(reader) = reader.filter(|_| response.status == 200) {
        let stage = stage(app, page, &response.body);
        let buttons = stage.into_iter().flat_map(|(_, stage)| {
            stage
                .buttons
                .iter()
                .filter(|button| button.shown_to(&people))
        });
        sites = leaving::sites(ctx, buttons.clone());
        let fields = buttons.flat_map(|button| &button.fields);
        match forms::listed(app, executor, ctx, request, request_id, fields, reader).await {
            Ok(found) => listed = found,
            Err(why) => response = *why,
        }
    }
    if let Some(mut asking) = super::sign_in_page::instead(app, request, &response) {
        asking.route = label;
        return asking;
    }
    let shown = Shown {
        page,
        listed: &listed,
        people: &people,
        key: ctx.new_id().map(|id| crate::uuid_text(&id)),
        csrf: identity::csrf_token(app.table, request),
        refused: refused.as_deref(),
    };
    let mut response = drawn(app, locales, &shown, locale, response);
    leaving::let_leave(app.table, &mut response, &sites);
    response.route = label;
    if response.fault.is_none() {
        response.fault = fault;
    }
    response
}

/// What a page's button sends: which one, `<stage>.<name>`, the key that
/// makes pressing it twice do it once, and the session's CSRF token.
const PRESS: &str = "_press";
pub(super) const KEY: &str = "_key";
pub(super) const CSRF: &str = "_csrf";

/// The route of the button a `POST` pressed, called as any caller calls
/// it; a redirect back to the page once it is done, so reloading the page
/// never presses it again.
async fn pressed(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    (number, page): (u32, &PagePlan),
    reader: Option<Reader<'_>>,
) -> Result<Response, Box<Refusal>> {
    if request.too_large || request.body.len() > BODY_LIMIT {
        return Err(Refusal::of(runtime_failure(
            REQUEST_TOO_LARGE,
            request_id,
            None,
        )));
    }
    // A form needs no script to be posted from anywhere, so where it came
    // from is checked whoever is signed in.
    if !identity::sent_from_here(request, ctx.started().auth()) {
        return Err(Refusal::of(runtime_failure(ELSEWHERE, request_id, None)));
    }
    let form = form(request);
    let field = |name: &str| {
        form.iter()
            .find(|(sent, _)| sent == name)
            .map(|(_, value)| value.as_str())
    };
    let pressed = field(PRESS)
        .and_then(|press| press.split_once('.'))
        .and_then(|(stage, name)| {
            let stage = page.stages.iter().find(|held| held.name == stage)?;
            let button = stage.buttons.iter().find(|held| held.name == name)?;
            Some((stage, button))
        });
    if let Some((stage, button)) = pressed
        && button.route.is_none()
        && let Some(leave) = &button.leaves_for
    {
        let from = (stage, button, leave);
        return left(
            app,
            executor,
            ctx,
            (request, request_id),
            (number, page),
            reader,
            from,
        )
        .await;
    }
    let pressed = pressed.and_then(|(stage, button)| {
        let route = button.route?;
        let call = asked(app.table, &page.segments, route, request)?;
        Some((stage, button, route, call))
    });
    let Some((stage, button, route, (mut call, found))) = pressed else {
        return Err(Refusal::of(runtime_failure(
            INVALID_REQUEST,
            request_id,
            None,
        )));
    };
    let answers = Answers::of(&form, button.fields.iter());
    let input = app
        .table
        .routes
        .get(route as usize)
        .filter(|route| route.method != HttpMethod::Delete)
        .and_then(|route| route.input.as_ref());
    if let Some(input) = input {
        let wrong = reader
            .and_then(|reader| reader.problems(input.codec, &button.fields, &answers))
            .unwrap_or_default();
        if !wrong.is_empty() {
            return Err(Box::new(Refusal {
                response: Response {
                    status: 422,
                    ..Response::default()
                },
                button: Some((stage.name.clone(), button.name.clone())),
                answers,
                wrong,
                says: None,
            }));
        }
        call.headers
            .push(("content-type".into(), "application/json".into()));
        let body = forms::body(app, button.fields.iter(), &answers);
        call.body = serde_json::Value::Object(body).to_string().into_bytes();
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
        let json = serde_json::from_slice(&answered.body).ok();
        let fields: Vec<&PageField> = button.fields.iter().collect();
        let wrong = reader.map_or_else(Vec::new, |reader| {
            forms::about(reader, &fields, &button.refused, &page.api, json.as_ref())
        });
        return Err(Box::new(Refusal {
            response: answered,
            button: Some((stage.name.clone(), button.name.clone())),
            answers,
            wrong,
            says: None,
        }));
    }
    let to = match &button.leaves_for {
        Some(leave) => match leaving::leaving(app, ctx, leave, route, &answered) {
            Leaving::To(address) => address,
            Leaving::Stay => own_path(&request.path),
            Leaving::Refused(why) => return Err(cant_leave(reader, request_id, why)),
        },
        None => own_path(&request.path),
    };
    let mut response = redirect(to);
    response.headers.extend(
        answered
            .headers
            .into_iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie")),
    );
    Ok(response)
}

/// A button that calls no route, pressed: the page's own route is read
/// again for the address, so none is ever in the page, and one the record
/// has moved on from is never followed: its reader sees where it is now.
async fn left(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    (request, request_id): (&Request, &str),
    (number, page): (u32, &PagePlan),
    reader: Option<Reader<'_>>,
    (at, button, leave): (&PageStage, &PageButton, &PageLeave),
) -> Result<Response, Box<Refusal>> {
    let stay = || redirect(own_path(&request.path));
    let Some((call, found)) = asked(app.table, &page.segments, page.load, request) else {
        return Ok(stay());
    };
    // Whoever `only:` leaves out is refused here as they are the page.
    ctx.set_page(Some(Box::new(PageReader {
        page: number,
        people: Vec::new(),
    })));
    let answered =
        crate::boxed(|| limited_request(app, executor, ctx, &call, request_id, found)).await;
    ctx.take_page();
    // What refused it, the page says when it is opened again.
    let still = answered.status == 200
        && stage(app, page, &answered.body).is_some_and(|(record, stage)| {
            stage.name == at.name
                && button
                    .needs
                    .as_ref()
                    .is_none_or(|needs| met(needs, &record) == Some(true))
        });
    if !still {
        return Ok(stay());
    }
    match leaving::leaving(app, ctx, leave, page.load, &answered) {
        Leaving::To(address) => Ok(redirect(address)),
        Leaving::Stay => Ok(stay()),
        Leaving::Refused(why) => Err(cant_leave(reader, request_id, why)),
    }
}

/// Why a button led nowhere: its address isn't one the page may follow.
fn cant_leave(
    reader: Option<Reader<'_>>,
    request_id: &str,
    fault: Box<crate::Fault>,
) -> Box<Refusal> {
    let mut refusal = Refusal::of(Response {
        fault: Some(fault),
        ..runtime_failure(INTERNAL_FAULT, request_id, None)
    });
    refusal.says = reader.and_then(|reader| reader.own("page_cant_leave", &[]));
    refusal
}

/// A redirect a browser follows with a `GET`, and never keeps.
fn redirect(to: String) -> Response {
    Response {
        status: 303,
        headers: vec![
            ("location".to_string(), to),
            ("cache-control".to_string(), "no-store".to_string()),
        ],
        ..Response::default()
    }
}

/// Why pressing a button changed nothing, and what was filled in to press
/// it, so nobody types it twice.
struct Refusal {
    response: Response,
    /// Its stage and its name.
    button: Option<(String, String)>,
    answers: Answers,
    wrong: Vec<Wrong>,
    /// What Jadpo itself says of it, ahead of the failure's own words.
    says: Option<String>,
}

impl Refusal {
    fn of(response: Response) -> Box<Refusal> {
        Box::new(Refusal {
            response,
            button: None,
            answers: Answers::default(),
            wrong: Vec::new(),
            says: None,
        })
    }
}

/// What someone whose form didn't come from the page is told.
pub(super) const ELSEWHERE: (u16, &str, &str) = (
    403,
    "not_permitted",
    "That wasn't sent from this page. Nothing was changed.",
);

/// `path` as a redirect on this site only: an address that starts with two
/// slashes, or a backslash a browser reads as one, names another site.
pub(super) fn own_path(path: &str) -> String {
    let path: String = path.replace('\\', "%5C");
    format!("/{}", path.trim_start_matches('/'))
}

/// What a form was sent with, `application/x-www-form-urlencoded`; nothing
/// when it was sent as anything else, or can't be read.
pub(super) fn form(request: &Request) -> Vec<(String, String)> {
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
pub(super) fn asked(
    table: &RouteTable,
    address: &[PageSegment],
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
                let at = address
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
    refused: Option<&'a Refusal>,
    /// What its buttons' answers are chosen from.
    listed: &'a Listed,
}

/// `response`, the page's route's answer, drawn. The headers the
/// route set are kept but for those about its body.
fn drawn(
    app: &App<'_>,
    locales: Option<&LocalePlan>,
    shown: &Shown<'_>,
    locale: u32,
    mut response: Response,
) -> Response {
    let api = &shown.page.api;
    let body = if response.status == 200 {
        let drawn = locales.and_then(|plan| body(app, shown, &response.body, locale, plan));
        match drawn {
            Some(mut drawn) => {
                if let Some(refused) = shown.refused {
                    let sent = &refused.response;
                    response.status = sent.status;
                    response.code.clone_from(&sent.code);
                    response.headers.extend(
                        sent.headers
                            .iter()
                            .filter(|(name, _)| name.eq_ignore_ascii_case("retry-after"))
                            .cloned(),
                    );
                    let reader = locales.map(|plan| Reader { app, locale, plan });
                    let beside = reader
                        .filter(|_| !refused.wrong.is_empty())
                        .and_then(|reader| reader.own("page_check_answers", &[]));
                    let why = refused.says.clone().or(beside).unwrap_or_else(|| {
                        let json = serde_json::from_slice(&sent.body).ok();
                        why(app, api, json.as_ref(), locale, locales)
                    });
                    drawn.above = alert(&why);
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
        let answered = serde_json::from_slice(&response.body).ok();
        message(&why(app, api, answered.as_ref(), locale, locales))
    };
    // A page can show one person's record: no cache keeps it.
    finish(
        app.table,
        &shown.page.name,
        response,
        &body,
        locale,
        Cache::Never,
    )
}

/// The language a request is answered in.
pub(super) fn locale(locales: Option<&LocalePlan>, request: &Request) -> u32 {
    locales.map_or(0, |plan| {
        jadpo_value::locale::from_accept_language(request.header("accept-language"), plan)
    })
}

/// Whether a browser may keep what it was sent.
#[derive(Clone, Copy)]
pub(super) enum Cache {
    Never,
    /// Only the browser's own, for its Back button: a form's step.
    Back,
}

/// `response` with `body` drawn as a page of the journey `name`.
pub(super) fn finish(
    table: &RouteTable,
    name: &str,
    mut response: Response,
    body: &Body,
    locale: u32,
    cache: Cache,
) -> Response {
    let theme = table.theme.as_deref();
    response
        .headers
        .retain(|(name, _)| !OWN.contains(&name.to_ascii_lowercase().as_str()));
    response.headers.extend(
        [
            ("content-type", "text/html; charset=utf-8"),
            (
                "cache-control",
                match cache {
                    Cache::Never => "no-store",
                    Cache::Back => "private, no-cache",
                },
            ),
            ("vary", "accept-language"),
            ("referrer-policy", "same-origin"),
            ("x-content-type-options", "nosniff"),
            ("content-security-policy", &policy(theme, &[])),
        ]
        .map(|(name, value)| (name.to_string(), value.to_string())),
    );
    response.body = document(name, body, locale, theme).into_bytes();
    response
}

/// Why a route refused, as it answered: the language files' wording, as a
/// client app would show it, and the failure's own `message` for an app
/// with none.
pub(super) fn why(
    app: &App<'_>,
    api: &str,
    answered: Option<&serde_json::Value>,
    locale: u32,
    locales: Option<&LocalePlan>,
) -> String {
    let error = answered.and_then(|json| json.get("error"));
    let worded = locales
        .and_then(|plan| Some((plan, error?)))
        .and_then(|(plan, error)| refusal(app, api, error, locale, plan));
    let own = || Some(error?.get("message")?.as_str()?.to_string());
    worded
        .or_else(own)
        .unwrap_or_else(|| "This page can't be shown.".to_string())
}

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

/// A page's title and what is above and under it, escaped.
pub(super) struct Body {
    pub above: String,
    pub title: String,
    pub inside: String,
}

/// Why what was just sent was refused, over everything else on the page.
pub(super) fn alert(why: &str) -> String {
    format!(
        "<p class=\"refused\" role=\"alert\">{}</p>",
        escape_html(why)
    )
}

pub(super) fn message(text: &str) -> Body {
    Body {
        above: String::new(),
        title: escape_html(text),
        inside: String::new(),
    }
}

/// The record a page's route answered, and the stage it is at.
fn stage<'p>(app: &App<'_>, page: &'p PagePlan, answered: &[u8]) -> Option<(Value, &'p PageStage)> {
    let json = serde_json::from_slice(answered).ok()?;
    let output = app.table.routes.get(page.load as usize)?.output?;
    let record = app
        .codecs
        .read(output, &json, &Path::default(), &mut Vec::new())?;
    let Value::Variant(at) = field(&record, &page.stage)? else {
        return None;
    };
    let stage = page.stages.iter().find(|stage| *stage.name == *at.name)?;
    Some((record, stage))
}

/// The page at the stage its route answered; `None` when the answer isn't
/// one the page was checked against.
fn body(
    app: &App<'_>,
    shown: &Shown<'_>,
    answered: &[u8],
    locale: u32,
    plan: &LocalePlan,
) -> Option<Body> {
    let Shown { page, people, .. } = *shown;
    let (record, stage) = stage(app, page, answered)?;
    let reader = Reader { app, locale, plan };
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
    let mut buttons = String::new();
    for button in stage.buttons.iter().filter(|b| b.shown_to(people)) {
        buttons.push_str(&press(reader, shown, stage, button, &record)?);
    }
    if !buttons.is_empty() {
        inside.push_str(&format!("<div class=\"buttons\">{buttons}</div>"));
    }
    Some(Body {
        above: String::new(),
        title: escape_html(&title),
        inside,
    })
}

/// One button, a form of its own: it is sent to the page's own address,
/// which an `action` left out means.
fn press(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    stage: &PageStage,
    button: &PageButton,
    record: &Value,
) -> Option<String> {
    let Reader { locale, plan, .. } = reader;
    let name = &button.name;
    let label = escape_html(&said(&button.words, record, locale, plan).ok()?);
    let look = if button.primary {
        "primary"
    } else {
        "secondary"
    };
    let mut out = "<form method=\"post\">".to_string();
    let mut held = String::new();
    let mut waits = String::new();
    if let Some(needs) = &button.needs
        && !met(needs, record)?
    {
        let why = escape_html(&said(&needs.words, record, locale, plan).ok()?);
        waits = format!("<p class=\"needs\" id=\"needs-{name}\">{why}</p>");
        held = format!(" disabled aria-describedby=\"needs-{name}\"");
    } else {
        // What was filled in to press this button is drawn again.
        let nothing = (Answers::default(), Vec::new());
        let (answers, wrong) = shown
            .refused
            .filter(|refused| {
                refused
                    .button
                    .as_ref()
                    .is_some_and(|(at, pressed)| *at == stage.name && pressed == name)
            })
            .map_or((&nothing.0, &nothing.1), |refused| {
                (&refused.answers, &refused.wrong)
            });
        for asked in &button.fields {
            let at = format!("{name}-");
            out.push_str(&reader.control(&at, asked, answers, wrong, shown.listed)?);
        }
    }
    // Each its own key, so trying one button never uses up another's.
    let key = shown.key.as_ref().map(|key| format!("{key}-{name}"));
    for (field, value) in [(KEY, key.as_deref()), (CSRF, shown.csrf)] {
        if let Some(value) = value {
            out.push_str(&forms::hidden(field, value));
        }
    }
    out.push_str(&format!(
        "<button type=\"submit\" class=\"{look}\" name=\"{PRESS}\" value=\"{}.{name}\"{held}>{label}</button>{waits}</form>",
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

pub(super) fn field<'v>(record: &'v Value, name: &str) -> Option<&'v Value> {
    match record {
        Value::Record(record) => record.get(name),
        _ => None,
    }
}

/// `entry`'s wording, its placeholders written from `record`.
pub(super) fn said(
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

pub(super) fn translated(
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

pub(super) fn tag(locale: u32) -> &'static str {
    jadpo_std::LOCALES
        .get(locale as usize)
        .map_or("en", |(_, tag)| *tag)
}

/// What the language files call `value`, one of an enum's.
pub(super) fn called(
    words: &TranslationEntry,
    value: &str,
    locale: u32,
    plan: &LocalePlan,
) -> Option<String> {
    let value = Value::variant("", 0, value, Vec::new());
    translated(words, std::slice::from_ref(&value), locale, plan).ok()
}

fn document(name: &str, body: &Body, locale: u32, theme: Option<&str>) -> String {
    let lang = tag(locale);
    let dir = match jadpo_value::locale::direction(locale) {
        Value::Variant(direction) if direction.ordinal == 1 => " dir=\"rtl\"",
        _ => "",
    };
    let theme = theme.map_or_else(String::new, |theme| format!("<style>{theme}</style>"));
    // What an app's own CSS calls the page (area 22, "Your own CSS").
    let class = page_class(name);
    let Body {
        above,
        title,
        inside,
    } = body;
    format!(
        "<!doctype html>\n<html lang=\"{lang}\"{dir}><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title}</title><link rel=\"preload\" href=\"{FONT_PATH}\" as=\"font\" type=\"font/woff2\" crossorigin><style>{LOOK}</style>{theme}</head><body class=\"{class}\"><main>{above}<h1>{title}</h1>{inside}</main></body></html>\n"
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
