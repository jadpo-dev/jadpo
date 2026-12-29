//! What a browser keeps between visits with nobody signed in (area 22,
//! "Kept between visits"; chunk PG10): the id of a record, such as its
//! basket's, in a cookie no script can read. A page's routes get it as the
//! placeholder of its name, and the first press that needs one makes it.
//!
//! The cookie is no proof of anything: whoever holds an id may use it
//! wherever the app's own routes take one from anybody.

use jadpo_std::HttpMethod;
use jadpo_std::http::{CSRF_HEADER, RouteTable, Segment};
use jadpo_std::pages::{PageKept, PageSegment};

use super::{App, INVALID_REQUEST, Request, Response, limited_request, runtime_failure};
use crate::ctx::Ctx;
use crate::executor::Executor;

/// The start of the cookie's name, before the placeholder's. `__Host-` has
/// browsers take it from this site alone.
const COOKIE: &str = "__Host-jadpo_kept_";

/// The longest id a cookie is believed to hold.
const LONGEST: usize = 200;

/// What fills the placeholders of route `number` that nothing else does:
/// not the page's own address, nor its row.
fn wanted<'t>(
    table: &'t RouteTable,
    address: &[PageSegment],
    number: u32,
    row: &[(String, String)],
) -> impl Iterator<Item = &'t PageKept> {
    let segments = table
        .routes
        .get(number as usize)
        .map_or(&[][..], |route| &route.segments);
    let missing: Vec<&str> = segments
        .iter()
        .filter_map(|segment| match segment {
            Segment::Param { name, .. } => Some(name.as_str()),
            Segment::Fixed(_) => None,
        })
        .filter(|name| {
            !address
                .iter()
                .any(|own| matches!(own, PageSegment::Param(own) if own == name))
                && !row.iter().any(|(held, _)| held == name)
        })
        .collect();
    table
        .keeps
        .iter()
        .filter(move |kept| missing.contains(&kept.name.as_str()))
}

fn held(request: &Request, kept: &PageKept) -> Option<String> {
    let name = format!("{COOKIE}{}", kept.name);
    super::magic_links::cookie_value(request, &name)
        .filter(|id| !id.is_empty() && id.len() <= LONGEST)
        .map(ToString::to_string)
}

/// The header that has the browser keep `id`, or let go of what it kept.
fn cookie(kept: &PageKept, id: Option<&str>) -> (String, String) {
    let (id, age) = id.map_or(("", 0), |id| (id, kept.seconds));
    (
        "set-cookie".to_string(),
        format!(
            "{COOKIE}{}={id}; Path=/; Max-Age={age}; HttpOnly; Secure; SameSite=Lax",
            kept.name
        ),
    )
}

/// What a page's `GET` route is given.
pub(super) enum Reads {
    /// Each placeholder it has.
    With(Vec<(String, String)>),
    /// The browser keeps nothing yet.
    Nothing,
}

/// What the route a page loads is given.
pub(super) fn reads(
    table: &RouteTable,
    address: &[PageSegment],
    number: u32,
    request: &Request,
) -> Reads {
    not_filled(table, address, number, &[], request)
}

/// The same for a route `row` fills some of.
pub(super) fn not_filled(
    table: &RouteTable,
    address: &[PageSegment],
    number: u32,
    row: &[(String, String)],
    request: &Request,
) -> Reads {
    wanted(table, address, number, row)
        .map(|kept| Some((kept.name.clone(), held(request, kept)?)))
        .collect::<Option<_>>()
        .map_or(Reads::Nothing, Reads::With)
}

/// Whether `answered`, from route `number`, says that what was kept is of
/// no more use; and the headers that let go of it.
pub(super) fn over(
    table: &RouteTable,
    address: &[PageSegment],
    number: u32,
    row: &[(String, String)],
    answered: &Response,
) -> Option<Vec<(String, String)>> {
    let code = answered
        .code
        .as_deref()
        .filter(|_| answered.status >= 400)?;
    let gone: Vec<(String, String)> = wanted(table, address, number, row)
        .filter(|kept| kept.renewed_on.iter().any(|over| over == code))
        .map(|kept| cookie(kept, None))
        .collect();
    (!gone.is_empty()).then_some(gone)
}

/// One press, and what a route it calls needs that a browser keeps.
#[derive(Clone, Copy)]
pub(super) struct Press<'a> {
    pub address: &'a [PageSegment],
    pub number: u32,
    pub row: &'a [(String, String)],
    /// What makes pressing twice do it once.
    pub key: Option<&'a str>,
    pub csrf: Option<&'a str>,
}

/// Each placeholder what is kept fills, and the headers that keep it.
pub(super) struct Filled {
    pub values: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
}

/// What the route `press` calls is given: what the browser kept, unless
/// `anew`, or one made now.
pub(super) async fn filled(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    press: Press<'_>,
    anew: bool,
) -> Result<Filled, Box<Response>> {
    let mut out = Filled {
        values: Vec::new(),
        headers: Vec::new(),
    };
    for kept in wanted(app.table, press.address, press.number, press.row) {
        let id = match held(request, kept).filter(|_| !anew) {
            Some(id) => id,
            None => {
                let (id, headers) =
                    made(app, executor, ctx, request, request_id, press, kept).await?;
                out.headers.extend(headers);
                id
            }
        };
        out.headers.push(cookie(kept, Some(&id)));
        out.values.push((kept.name.clone(), id));
    }
    Ok(out)
}

/// The id of one made now, and the cookies its route set.
async fn made(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    press: Press<'_>,
    kept: &PageKept,
) -> Result<(String, Vec<(String, String)>), Box<Response>> {
    let cant = || Box::new(runtime_failure(INVALID_REQUEST, request_id, None));
    let (mut call, found) =
        super::pages::asked(app.table, &[], kept.made_by, request, &[]).ok_or_else(cant)?;
    let route = app.table.routes.get(kept.made_by as usize);
    if route.is_some_and(|route| route.input.is_some() && route.method != HttpMethod::Delete) {
        call.headers
            .push(("content-type".into(), "application/json".into()));
        call.body = b"{}".to_vec();
    }
    // One press makes one, however often it is sent.
    let key = press
        .key
        .map(|key| (super::idempotency::HEADER, format!("{key}-{}", kept.name)));
    let csrf = press.csrf.map(|csrf| (CSRF_HEADER, csrf.to_string()));
    call.headers.extend(
        key.into_iter()
            .chain(csrf)
            .map(|(name, value)| (name.to_string(), value)),
    );
    let answered =
        crate::boxed(|| limited_request(app, executor, ctx, &call, request_id, found)).await;
    if answered.status >= 400 {
        return Err(Box::new(answered));
    }
    let id = serde_json::from_slice::<serde_json::Value>(&answered.body)
        .ok()
        .and_then(|made| Some(super::listing::text(made.get("id")?)))
        .ok_or_else(cant)?;
    let cookies = answered
        .headers
        .into_iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
        .collect();
    Ok((id, cookies))
}
