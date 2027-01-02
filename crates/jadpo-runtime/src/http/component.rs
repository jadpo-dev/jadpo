//! An app's own component on its page (area 22, "An app's own components";
//! chunk PG8): its template drawn with what the page's route answered, what
//! its script is given beside that, and a call the script makes.
//!
//! A call is a `POST` to the page's own address, as a press is. It names
//! one of the calls the page lists, never a route, and that route is then
//! called as any caller calls it, so its sign-in, checks and limits are its
//! own. It is answered with what the route answered rather than a page.

use jadpo_std::HttpMethod;
use jadpo_std::LocalePlan;
use jadpo_std::components::{PageCall, PageComponent, Setting};
use jadpo_std::email::escape_html;
use jadpo_std::http::CSRF_HEADER;
use jadpo_std::pages::{PagePlan, PageSegment};
use jadpo_std::translation::TranslationEntry;
use jadpo_value::json::Path;
use jadpo_value::{Fault, Value};
use serde_json::{Map, Value as Json, json};

use super::forms::Reader;
use super::inside;
use super::look::{Sites, policy};
use super::pages::{CSRF, ELSEWHERE, KEY, asked, field, form, translated, why};
use super::parts::Element;
use super::script::added;
use super::trie::segments;
use super::{
    App, BODY_LIMIT, INVALID_REQUEST, REQUEST_TOO_LARGE, Request, Response, identity,
    limited_request, percent_encode, runtime_failure,
};
use crate::{Ctx, Executor, Outcome};

/// What a call sends: its name, and the values as one JSON object. Its key
/// and the session's token go as a press's do.
pub(super) const CALL: &str = "_call";
const SENT: &str = "_sent";

/// What `page`'s component is made for.
pub(super) enum Given<'a> {
    /// A page, with what keeps its calls to whoever opened that.
    Page(Option<&'a str>),
    /// An app, which is told what the component is given and has it as a
    /// document of its own.
    App,
}

/// The element `page`'s component is drawn in, with what its script is
/// given; `Err` holds the answer when it can't be drawn, which the compiler
/// proves it always can.
pub(super) async fn element(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    page: &PagePlan,
    answered: &[u8],
    reader: Reader<'_>,
    given: Given<'_>,
) -> Result<Element, Option<Box<crate::Fault>>> {
    let component = page.component.as_ref().ok_or(None)?;
    let mut data: Json = serde_json::from_slice(answered).map_err(|_| None)?;
    let output = app
        .table
        .routes
        .get(page.load.ok_or(None)? as usize)
        .and_then(|route| route.output)
        .ok_or(None)?;
    let mut value = app
        .codecs
        .read(output, &data, &Path::default(), &mut Vec::new())
        .ok_or(None)?;
    // It is given the items of a `Page`, and the page links to the rest.
    if component.more.is_some() {
        value = field(&value, "items").ok_or(None)?.clone();
        data = data.get_mut("items").ok_or(None)?.take();
    }
    let Given::Page(csrf) = given else {
        let place = Place::Page(None);
        let read = (value, data.clone());
        let html = drawn(app, executor, ctx, component, read, reader, place).await?;
        let sites = Sites::new(ctx, app.table);
        let locale = reader.locale;
        return Ok(Element {
            given: Some(data),
            document: Some(inside::document(
                app.table, &sites, component, &html, locale,
            )),
            ..of(component, String::new())
        });
    };
    drawn(
        app,
        executor,
        ctx,
        component,
        (value, data),
        reader,
        Place::Page(csrf),
    )
    .await
    .map(|html| of(component, html))
}

/// The element of the component a form's question is drawn with (area 22,
/// "Drawing a question yourself"), given its choices: `None` when there is
/// nothing to choose. It is hidden until its script has begun, so what
/// Jadpo draws is there for whoever has none.
pub(super) async fn question(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    component: &PageComponent,
    choices: (Vec<Value>, Vec<Json>),
    reader: Reader<'_>,
    as_data: bool,
) -> Result<Element, Option<Box<crate::Fault>>> {
    if as_data {
        return Ok(of(component, String::new()));
    }
    let given = (Value::list(choices.0), Json::Array(choices.1));
    drawn(
        app,
        executor,
        ctx,
        component,
        given,
        reader,
        Place::Question,
    )
    .await
    .map(|html| of(component, html))
}

fn of(component: &PageComponent, html: String) -> Element {
    Element {
        class: component.class.clone(),
        html,
        given: None,
        document: None,
    }
}

/// Where a component is drawn.
enum Place<'a> {
    /// On its page, with what keeps its calls to whoever opened that.
    Page(Option<&'a str>),
    /// Beside the choices of a form's question.
    Question,
}

async fn drawn(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    component: &PageComponent,
    (value, data): (Value, Json),
    reader: Reader<'_>,
    place: Place<'_>,
) -> Result<String, Option<Box<crate::Fault>>> {
    let (csrf, more) = match place {
        Place::Page(csrf) => (csrf, ""),
        Place::Question => (None, " role=\"group\" data-asks hidden"),
    };
    let Reader { locale, plan, .. } = reader;
    let (name, _) = jadpo_std::LOCALES.get(locale as usize).ok_or(None)?;
    let mut args = vec![
        value,
        Value::variant(jadpo_std::LOCALE, locale, name, Vec::new()),
    ];
    for entry in &component.written {
        let text = translated(entry, &[], locale, plan).map_err(|_| None)?;
        args.push(Value::text(&text));
    }
    let html = match executor.run(ctx, component.template, args).await {
        Outcome::Value(Value::Text(html)) => super::moves::finished(html.to_string()),
        Outcome::Fault(fault) => return Err(Some(fault)),
        _ => return Err(None),
    };
    let Some(script) = component.script else {
        return Ok(format!("<div class=\"{}\">{html}</div>", component.class));
    };
    let given = given(component, data, locale, plan, csrf).map_err(|_| None)?;
    let start = app.table.components.get(script as usize).ok_or(None)?;
    Ok(format!(
        "<div class=\"{}\" data-start=\"{}\" data-given=\"{}\"{more}>{html}</div>",
        component.class,
        start.name,
        escape_html(&given.to_string()),
    ))
}

/// What the script is given, as JSON: only what it reads.
fn given(
    component: &PageComponent,
    data: Json,
    locale: u32,
    plan: &LocalePlan,
    csrf: Option<&str>,
) -> Result<Json, Fault> {
    let mut words = Map::new();
    for (name, entry) in &component.words {
        words.insert(name.clone(), word(entry, locale, plan)?);
    }
    let settings: Map<String, Json> = component
        .settings
        .iter()
        .map(|(name, value)| {
            let value = match value {
                Setting::Int(value) => json!(value),
                Setting::Text(text) => json!(text),
                Setting::Bool(held) => json!(held),
            };
            (name.clone(), value)
        })
        .collect();
    let calls: Vec<&str> = component
        .calls
        .iter()
        .map(|call| call.name.as_str())
        .collect();
    let mut out = json!({ "words": words, "settings": settings, "calls": calls });
    if let Some(out) = out.as_object_mut() {
        if component.data {
            out.insert("data".into(), data);
        }
        if let Some(csrf) = csrf.filter(|_| !calls.is_empty()) {
            out.insert("csrf".into(), json!(csrf));
        }
    }
    Ok(out)
}

/// Around what fills in a word, where the script puts it. Neither is a
/// character of any language's.
const HOLE: (char, char) = ('\u{e000}', '\u{e001}');

/// A word as the script is given it: its text, or, with something to fill
/// in, its pieces, every second one the name of what goes there.
fn word(entry: &TranslationEntry, locale: u32, plan: &LocalePlan) -> Result<Json, Fault> {
    let holes: Vec<Value> = (0..entry.params.len())
        .map(|at| Value::text(&format!("{}{at}{}", HOLE.0, HOLE.1)))
        .collect();
    let text = translated(entry, &holes, locale, plan)?;
    if holes.is_empty() {
        return Ok(json!(text));
    }
    let mut pieces = Vec::new();
    let mut rest = text.as_str();
    while let Some((before, after)) = rest.split_once(HOLE.0) {
        let (at, after) = after.split_once(HOLE.1).ok_or(Fault::Shape)?;
        let param = at
            .parse::<usize>()
            .ok()
            .and_then(|at| entry.params.get(at))
            .ok_or(Fault::Shape)?;
        pieces.push(before);
        pieces.push(&param.name);
        rest = after;
    }
    pieces.push(rest);
    Ok(json!(pieces))
}

/// Whether `request`, sent to a page with a component, is a call its script
/// makes. One too large to read is taken for what it asks to be answered
/// with.
pub(super) fn is_call(request: &Request, form: &[(String, String)]) -> bool {
    form.iter().any(|(name, _)| name == CALL)
        || (too_large(request)
            && request
                .header("accept")
                .is_some_and(|accept| accept.trim() == "application/json"))
}

fn too_large(request: &Request) -> bool {
    request.too_large || request.body.len() > BODY_LIMIT
}

/// The answer to a call: what the route it names answered, with a
/// refusal's message in the language files' words.
pub(super) async fn call(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    page: &PagePlan,
    locale: u32,
) -> Response {
    let refused = |why| runtime_failure(why, request_id, None);
    let mut response = if too_large(request) {
        refused(REQUEST_TOO_LARGE)
    } else if !identity::sent_from_here(request, ctx.started().auth()) {
        refused(ELSEWHERE)
    } else {
        match read(app, page, request) {
            Some((call, found)) => {
                crate::boxed(|| limited_request(app, executor, ctx, &call, request_id, found)).await
            }
            None => refused(INVALID_REQUEST),
        }
    };
    if response.status >= 400
        && let Ok(mut json) = serde_json::from_slice::<Json>(&response.body)
    {
        let said = why(app, &page.api, Some(&json), locale, executor.plan().locales);
        if let Some(message) = json.pointer_mut("/error/message") {
            *message = said.into();
            response.body = json.to_string().into_bytes();
        }
    }
    let script = added(
        app.table,
        &page.name,
        locale,
        policy(app.table, &Sites::default()),
        &response,
        super::reports::sent(ctx).as_deref(),
    );
    // A raw answer or a redirect is the route's own, and no script's.
    response.headers.retain(|(name, _)| {
        ["set-cookie", "retry-after"]
            .iter()
            .any(|kept| name.eq_ignore_ascii_case(kept))
    });
    response.headers.extend(
        [
            ("content-type", "application/json"),
            ("cache-control", "no-store"),
            ("vary", "accept-language"),
            ("x-content-type-options", "nosniff"),
        ]
        .map(|(name, value)| (name.to_string(), value.to_string())),
    );
    response.headers.extend(script.headers);
    response
}

/// The route a call names, asked for as any caller would, and what finding
/// it gives; `None` for one the page doesn't list, or that sends what it
/// doesn't.
fn read(
    app: &App<'_>,
    page: &PagePlan,
    request: &Request,
) -> Option<(Request, super::trie::Found)> {
    let form = form(request);
    // One of each, so nothing in front of the app reads another.
    let one = |name: &str| {
        let mut sent = form.iter().filter(|(held, _)| held == name);
        match (sent.next(), sent.next()) {
            (Some((_, value)), None) => Some(value.as_str()),
            _ => None,
        }
    };
    let known = [CALL, SENT, KEY, CSRF];
    if form.iter().any(|(name, _)| !known.contains(&name.as_str())) {
        return None;
    }
    let calls = &page.component.as_ref()?.calls;
    let named = one(CALL)?;
    let call = calls.iter().find(|call| call.name == named)?;
    let (Json::Object(sent), _) = jadpo_value::json::parse(one(SENT)?.as_bytes())? else {
        return None;
    };
    let listed = |name: &String| call.path.contains(name) || call.fields.contains(name);
    if !sent.keys().all(listed) {
        return None;
    }
    let (address, path) = address(page, call, &sent, request)?;
    let (mut out, found) = asked(
        app.table,
        &address,
        call.route,
        &Request {
            path,
            ..request.clone()
        },
        &[],
    )?;
    let route = app.table.routes.get(call.route as usize)?;
    if route.input.is_some() && route.method != HttpMethod::Delete {
        let body: Map<String, Json> = sent
            .into_iter()
            .filter(|(name, _)| call.fields.contains(name))
            .collect();
        out.headers
            .push(("content-type".into(), "application/json".into()));
        out.body = Json::Object(body).to_string().into_bytes();
    }
    for (header, name) in [(super::idempotency::HEADER, KEY), (CSRF_HEADER, CSRF)] {
        if form.iter().any(|(held, _)| held == name) {
            out.headers
                .push((header.to_string(), one(name)?.to_string()));
        }
    }
    Some((out, found))
}

/// What fills the call's route's path: the page's own address, and after it
/// each name the call sends for one, as a segment of its own.
fn address(
    page: &PagePlan,
    call: &PageCall,
    sent: &Map<String, Json>,
    request: &Request,
) -> Option<(Vec<PageSegment>, String)> {
    let mut names = Vec::new();
    let mut path = String::new();
    for name in &call.path {
        let text = match sent.get(name)? {
            Json::String(text) if !text.is_empty() => text.clone(),
            Json::Number(number) => number.to_string(),
            _ => return None,
        };
        names.push(PageSegment::Param(name.clone()));
        path.push('/');
        path.push_str(&percent_encode(&text));
    }
    // The first of a name is the one used, so what is sent comes first.
    names.extend(page.segments.iter().cloned());
    for segment in segments(&request.path) {
        path.push('/');
        path.push_str(segment);
    }
    Some((names, path))
}
