//! Drawing a page (area 22, "Drawing pages"; chunk PG6). A `GET` of a
//! page's address becomes a `GET` of the route it reads, answered with the
//! same credentials, checks and limits as any caller's, and what that
//! answered is drawn as finished HTML. The page never sees anything its
//! route wouldn't send this caller.

use jadpo_std::components::PageComponent;
use jadpo_std::http::{CSRF_HEADER, RouteTable, Segment};
use jadpo_std::pages::{
    AppPicture, BESIDE, ButtonLook, PageAtOnce, PageBecomes, PageButton, PageCard, PageField,
    PageLayout, PageLeave, PageLink, PageNeed, PagePlan, PageSegment, PageSite, PageStage,
    SITE_ICONS, page_class,
};
use jadpo_std::translation::TranslationEntry;
use jadpo_std::{HttpMethod, LocalePlan, email::escape_html};
use jadpo_value::json::Path;
use jadpo_value::{Fault, Value};

use super::cards::{Cards, Pieces};
use super::component;
use super::counts::{self, around};
use super::done;
use super::forms::{self, Answers, GO, Listed, REMOVE, Reader, Wrong};
use super::front;
use super::kept::{self, Reads};
use super::language;
use super::leaving::{self, Leaving};
use super::listing::{self, Searched};
use super::look::{FONT_PATH, Sites, look, policy};
use super::script::{Added, added};
use super::sent_files;
use super::trie::{Found, Methods, segments};
use super::{
    App, BODY_LIMIT, INTERNAL_FAULT, INVALID_REQUEST, REQUEST_TOO_LARGE, ROUTE_NOT_FOUND, Reading,
    Request, Response, UNAVAILABLE, identity, limited_request, once_by_address, percent_decode,
    percent_encode, placeholders, runtime_failure,
};
use super::{chart, map, photo, price, timeline};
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
    let Some(load) = page.load else {
        let sites = Sites {
            around: around(app, executor, ctx, request, request_id, locale).await,
            ..Sites::new(ctx, app.table)
        };
        // Nothing here is sent anywhere.
        let mut listed = match sent {
            true => None,
            false => {
                Some(front::listed(app, executor, ctx, request, request_id, (page, reader)).await)
            }
        };
        let mut response = plain(app, reader, page, (listed.as_ref(), &sites), request_id);
        if response.fault.is_none() {
            response.fault = listed.as_mut().and_then(|listed| listed.fault.take());
        }
        response.route = label;
        return response;
    };
    let searched = Searched::of(page, request);
    let mut refused = None;
    let mut sites = Sites {
        forms: leaving::sites(ctx, page),
        ..Sites::new(ctx, app.table)
    };
    if sent && page.component.is_some() && component::is_call(request, &form(request)) {
        let mut answered =
            component::call(app, executor, ctx, request, request_id, page, locale).await;
        answered.route = label;
        return answered;
    }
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
    // After the press, which may have changed how many there are, or who is
    // signed in.
    sites.around = around(app, executor, ctx, request, request_id, locale).await;
    let given = match kept::reads(app.table, &page.segments, load, request) {
        Reads::With(given) => given,
        Reads::Nothing => {
            let mut response = nothing(
                app,
                locales,
                page,
                locale,
                (refused.as_deref(), &sites),
                request_id,
            );
            response.route = label;
            return response;
        }
    };
    let Some((mut asked, route)) = asked(app.table, &page.segments, load, request, &given) else {
        return runtime_failure(ROUTE_NOT_FOUND, request_id, None);
    };
    asked.query = searched.query(page);
    ctx.set_page(Some(Box::new(PageReader {
        page: number,
        people: Vec::new(),
        user: None,
    })));
    let mut response =
        crate::boxed(|| limited_request(app, executor, ctx, &asked, request_id, route)).await;
    let PageReader { people, user, .. } = ctx.take_page().map_or_else(Default::default, |b| *b);
    if let Some(over) = kept::over(app.table, &page.segments, load, &[], &response) {
        let mut response = nothing(
            app,
            locales,
            page,
            locale,
            (refused.as_deref(), &sites),
            request_id,
        );
        response.headers.extend(over);
        response.route = label;
        return response;
    }
    if response.status == 200
        && let Some(sorted) = listing::ordered(app, page, &searched, &response.body)
    {
        response.body = sorted;
    }
    // What the buttons it draws are chosen from, and for the one pressed,
    // what depends on what was answered.
    let mut listed = Vec::new();
    let mut offered = None;
    if let Some(reader) = reader.filter(|_| response.status == 200 || searches(page, &response)) {
        let stage = stage(app, page, &response.body);
        let now = stage.as_ref().map(|(_, stage)| *stage);
        let found = page.find.iter().flat_map(|find| &find.fields);
        let board = page.board.iter();
        let lists = board
            .clone()
            .filter_map(|board| board.rows.as_ref())
            .chain(&page.list);
        let rows = lists
            .flat_map(|list| &list.buttons)
            .chain(board.flat_map(|board| &board.buttons));
        let found = found.chain(rows.flat_map(|button| &button.fields));
        let fields = stage.into_iter().flat_map(|(_, stage)| {
            stage
                .buttons
                .iter()
                .filter(|button| button.shown_to(&people))
                .flat_map(|button| &button.fields)
        });
        let fields = found.chain(fields);
        let on = forms::On {
            request,
            request_id,
            reader,
            address: &page.segments,
            api: &page.api,
        };
        match forms::listed(app, executor, ctx, on, fields).await {
            Ok(found) => listed = found,
            Err(why) => response = *why,
        }
        offered = refused.as_mut().and_then(|refused| refused.offered.take());
        // What a link has chosen is as if it had been, and pressed on from.
        let chosen = refused.is_none() && response.status == 200;
        if chosen && let Some(now) = now {
            refused = opened_with(request, page, now, &people, &response.body, &listed);
        }
        let mut undone = false;
        let pressed = refused.as_mut().and_then(|refused| {
            let button = refused.button.as_ref()?.of(page)?;
            forms::depends(&button.fields).then_some((button, refused))
        });
        if response.status == 200
            && offered.is_none()
            && let Some((button, refused)) = pressed
        {
            let answers = &refused.answers;
            match on.offer(app, executor, ctx, &button.fields, answers).await {
                Ok(offer) => {
                    for (name, words) in offer.wrong {
                        if !refused.wrong.iter().any(|(held, _)| *held == name) {
                            refused.wrong.push((name, words));
                        }
                    }
                    offered = Some(offer.listed);
                }
                // An address may say anything, and the page is there without.
                Err(_) if chosen => undone = true,
                Err(why) => response = *why,
            }
        }
        if undone {
            refused = None;
        }
    }
    if let Some(mut asking) = super::sign_in_page::instead(app, locales, request, &response) {
        asking.route = label;
        return asking;
    }
    let csrf = identity::csrf_token(app.table, request);
    let mut element = None;
    if let Some(reader) = reader.filter(|_| {
        let component = page.component.as_ref();
        response.status == 200
            && component.is_some_and(|held| empty(held, &response.body).is_none())
    }) {
        let body = &response.body;
        match component::element(app, executor, ctx, page, body, reader, csrf).await {
            Ok(drawn) => element = Some(drawn),
            Err(fault) => response.fault = fault,
        }
    }
    let mut found = None;
    if response.status == 200
        && let Some(counts) = &page.found
    {
        let query = searched.counted(page);
        let mut counted = listing::counted(
            app,
            executor,
            ctx,
            request,
            request_id,
            (page, counts),
            query,
        )
        .await;
        found = listing::count(app, counts, &counted);
        // The list is there without it, so only whoever runs the app is told.
        response.fault = response.fault.take().or_else(|| counted.fault.take());
    }
    let cards = match reader.filter(|_| response.status == 200) {
        Some(reader) => Cards::of(executor, ctx, reader, page, &response.body).await,
        None => Cards::default(),
    };
    let shown = Shown {
        page,
        cards: &cards,
        found: found.as_ref(),
        shared: shared(app, page, request),
        refresh_on: page.refresh_on.as_ref().map(|to| filled(to, page, request)),
        element,
        searched: &searched,
        listed: &listed,
        sites: &sites,
        offered: offered.as_ref(),
        foretold: false,
        people: &people,
        user: user.as_ref(),
        key: ctx.new_id().map(|id| crate::uuid_text(&id)),
        csrf,
        refused: refused.as_deref(),
    };
    let mut response = drawn(app, locales, &shown, locale, response);
    response.fault = response.fault.take().or(cards.fault);
    // What was made to press it is kept, whatever the press came to.
    let set = refused.iter().flat_map(|refused| &refused.response.headers);
    response.headers.extend(
        set.filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
            .cloned(),
    );
    response.route = label;
    if response.fault.is_none() {
        response.fault = fault;
    }
    response
}

/// Before a page's own address, where the picture of its record is for a
/// card of it.
const PHOTO: &str = "/_jadpo/photo";

/// Where the picture of `page`'s record is for a card of it. Whoever draws
/// one isn't signed in and keeps nothing, so only a page they could open
/// has one, and a journey, which is its reader's own, has none.
fn shared(app: &App<'_>, page: &PagePlan, request: &Request) -> Option<String> {
    page.photo.as_ref()?;
    let load = page.load?;
    let route = app.table.routes.get(load as usize)?;
    if page.stage.is_some() || route.authentication.needs_caller() {
        return None;
    }
    asked(app.table, &page.segments, load, request, &[])?;
    Some(format!("{PHOTO}{}", request.path))
}

/// The address of the page whose picture `request` asks for.
pub(super) fn is_photo(request: &Request) -> Option<&str> {
    if !matches!(request.method.as_str(), "GET" | "HEAD") {
        return None;
    }
    let path = request.path.strip_prefix(PHOTO)?;
    path.starts_with('/').then_some(path)
}

/// The picture of the record of the page at `path`, by a link made now,
/// since each lasts a few minutes and a card is drawn whenever someone
/// shares the page. The page's route is asked as it is for the page, by
/// nobody: whoever is signed in sees no more here than a card does.
pub(super) async fn shared_photo(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    path: &str,
) -> Response {
    let none = || runtime_failure(ROUTE_NOT_FOUND, request_id, None);
    let Found::Page(number) = app.routes.find("GET", path) else {
        return none();
    };
    let Some(page) = app.table.pages.get(number as usize) else {
        return none();
    };
    let nobody = Request {
        method: "GET".to_string(),
        path: path.to_string(),
        headers: Vec::new(),
        body: Vec::new(),
        stream: None,
        too_large: false,
        ..request.clone()
    };
    let call = shared(app, page, &nobody)
        .and_then(|_| asked(app.table, &page.segments, page.load?, &nobody, &[]));
    let Some((call, route)) = call else {
        return none();
    };
    let answered =
        crate::boxed(|| limited_request(app, executor, ctx, &call, request_id, route)).await;
    // Why it may not be read is nobody's here; that it can't be just now is.
    let mut response = match answered.status {
        200 => {
            let held = page.photo.as_ref().zip(stage(app, page, &answered.body));
            let link = held
                .and_then(|(photo, (record, _))| photo::link(photo, &record).map(str::to_string));
            match link {
                Some(link) => Response {
                    status: 302,
                    ..redirect(link)
                },
                None => none(),
            }
        }
        429 | 500.. => answered,
        _ => none(),
    };
    response.route = app.routes.page_label(number, false);
    response
}

/// What a page's button sends: which one, `<stage>.<name>`, the key that
/// makes pressing it twice do it once, and the session's CSRF token.
pub(super) const PRESS: &str = "_press";
/// Where a button of a list's row says it is, in place of a stage.
pub(super) const EACH: &str = "each";
/// Where a button of a board's card says it is.
pub(super) const CARD: &str = "card";
/// What a row's button is about: each placeholder the row fills, after its
/// name.
const ROW: &str = "_row.";
pub(super) const KEY: &str = "_key";
pub(super) const CSRF: &str = "_csrf";

/// What the address of `request` has chosen for one of the buttons of `stage`,
/// or what one starts with that decides what else it asks, as if its reader
/// had chosen it and there were more to ask.
fn opened_with(
    request: &Request,
    page: &PagePlan,
    stage: &PageStage,
    people: &[u32],
    answered: &[u8],
    listed: &forms::Listed,
) -> Option<Box<Refusal>> {
    let first = |button: &PageButton| button.fields.iter().any(forms::starts_first);
    let buttons = || stage.buttons.iter().filter(|held| held.shown_to(people));
    if page.chosen.is_empty() && !buttons().any(first) {
        return None;
    }
    let by_address = buttons().find_map(|button| {
        let own = button
            .fields
            .iter()
            .filter(|asked| forms::starts_first(asked));
        let may: Vec<String> = own
            .map(|asked| asked.name.clone())
            .chain(page.chosen.iter().cloned())
            .collect();
        let answers = Answers::chosen(request, &may, button.fields.iter());
        (answers.given(&button.fields) > 0).then_some((button, answers))
    });
    let (button, answers) = by_address.or_else(|| {
        let mut buttons = buttons();
        let button = buttons.find(|held| first(held) && forms::depends(&held.fields))?;
        Some((button, Answers::default()))
    })?;
    let sent = serde_json::from_slice(answered).ok()?;
    let mut out = Refusal::of(Response {
        status: 200,
        ..Response::default()
    });
    out.button = Some(Pressed {
        stage: stage.name.clone(),
        name: button.name.clone(),
        row: Vec::new(),
    });
    out.answers = answers.over(Answers::starting(&button.fields, &sent, listed));
    (out.answers.given(&button.fields) > 0).then_some(out)
}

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
    // A file in it is kept as it comes, so whoever sends one is counted
    // before it does.
    if sent_files::in_parts(request)
        && let Some(limited) = once_by_address(ctx, request_id).await
    {
        return Err(Refusal::of(limited));
    }
    let now = |fields: &[(String, String)]| {
        let press = fields.iter().find(|(name, _)| name == PRESS);
        press
            .and_then(|(_, press)| press.split_once('.'))
            .and_then(|(stage, name)| button_at(page, stage, name))
            .map_or_else(Vec::new, |button| button.fields.iter().collect())
    };
    let from = sent_files::From {
        address: &page.segments,
        every: page.buttons().flat_map(|button| &button.fields).collect(),
        own: &now,
        now: &now,
    };
    let posted = crate::boxed(|| sent_files::posted(app, executor, ctx, request, request_id, from))
        .await
        .map_err(|refused| Refusal::of(*refused))?;
    let form = &posted.fields;
    let field = |name: &str| {
        form.iter()
            .find(|(sent, _)| sent == name)
            .map(|(_, value)| value.as_str())
    };
    let pressed = field(PRESS)
        .and_then(|press| press.split_once('.'))
        .and_then(|(stage, name)| {
            let button = button_at(page, stage, name)?;
            let row = button
                .from
                .iter()
                .chain(&button.above)
                .map(|(param, _)| Some((param.clone(), field(&format!("{ROW}{param}"))?.into())))
                .collect::<Option<Vec<(String, String)>>>()?;
            Some((Pressed::new(stage, name, row), button))
        });
    if let Some((press, button)) = &pressed
        && button.route.is_none()
        && let Some(leave) = &button.leaves_for
    {
        let from = (press.stage.as_str(), *button, leave);
        let asked = (request, request_id);
        return left(app, executor, ctx, asked, (number, page), reader, from).await;
    }
    let pressed = pressed.and_then(|(press, button)| Some((press, button, button.route?)));
    let Some((press, button, route)) = pressed else {
        return Err(Refusal::of(runtime_failure(
            INVALID_REQUEST,
            request_id,
            None,
        )));
    };
    let mut answers = Answers::posted(&posted, button.fields.iter());
    // Taking away a file that waits presses nothing.
    if field(GO).is_some_and(|go| go.starts_with(REMOVE) && answers.change(go)) {
        return Err(Box::new(Refusal {
            response: Response {
                status: 200,
                headers: posted.headers,
                ..Response::default()
            },
            button: Some(press),
            answers,
            wrong: Vec::new(),
            offered: None,
            says: None,
        }));
    }
    let input = app
        .table
        .routes
        .get(route as usize)
        .filter(|route| route.method != HttpMethod::Delete)
        .and_then(|route| route.input.as_ref());
    let mut body = Vec::new();
    if let Some(input) = input {
        let mut offered = None;
        let mut wrong = reader
            .and_then(|reader| reader.problems(input.codec, &button.fields, &answers))
            .unwrap_or_default();
        // One that depends on another answer is asked for once that is
        // given, and until then nothing is sent.
        let later = forms::not_asked(&button.fields, form, &answers);
        wrong.retain(|(name, _)| !later.contains(&name.as_str()));
        if wrong.is_empty()
            && let Some(reader) = reader.filter(|_| forms::depends(&button.fields))
        {
            let on = forms::On {
                request,
                request_id,
                reader,
                address: &page.segments,
                api: &page.api,
            };
            let offer = on
                .offer(app, executor, ctx, &button.fields, &answers)
                .await
                .map_err(|refused| Refusal::of(*refused))?;
            wrong = offer.wrong;
            offered = Some(offer.listed);
        }
        if !wrong.is_empty() || !later.is_empty() {
            return Err(Box::new(Refusal {
                response: Response {
                    status: if wrong.is_empty() { 200 } else { 422 },
                    headers: posted.headers,
                    ..Response::default()
                },
                button: Some(press),
                answers,
                wrong,
                offered,
                says: None,
            }));
        }
        body = serde_json::Value::Object(forms::body(app, button.fields.iter(), &answers))
            .to_string()
            .into_bytes();
    }
    let calling = Calling {
        address: &page.segments,
        number: route,
        row: &press.row,
        body: input.map(|_| body),
        key: field(KEY),
        csrf: field(CSRF),
        late: button.keep_offline,
    };
    let (mut answered, cookies) =
        match called_with_kept(app, executor, ctx, request, request_id, &calling).await {
            Ok(answered) => answered,
            Err(refused) => return Err(Refusal::of(*refused)),
        };
    answered.headers.extend(cookies);
    answered.headers.extend(posted.headers);
    if answered.status >= 400 {
        let json = serde_json::from_slice(&answered.body).ok();
        let fields: Vec<&PageField> = button.fields.iter().collect();
        let wrong = reader.map_or_else(Vec::new, |reader| {
            forms::about(reader, &fields, &button.refused, &page.api, json.as_ref())
        });
        return Err(Box::new(Refusal {
            response: answered,
            button: Some(press),
            answers,
            wrong,
            offered: None,
            says: None,
        }));
    }
    let stay = || own_path(&request.path) + &Searched::of(page, request).address(page);
    let to = match (&button.leaves_for, &button.goes_to) {
        (Some(leave), _) => match leaving::leaving(app, ctx, leave, route, &answered) {
            Leaving::To(address) => address,
            Leaving::Stay => stay(),
            Leaving::Refused(why) => {
                let mut refusal = cant_leave(reader, request_id, why);
                refusal.response.headers.extend(answered.headers);
                return Err(refusal);
            }
        },
        (None, Some(to)) => filled(to, page, request),
        (None, None) => stay(),
    };
    let mut response = redirect(to);
    done::tell(&mut response, &page.name, &press.stage, button);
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
    (at, button, leave): (&str, &PageButton, &PageLeave),
) -> Result<Response, Box<Refusal>> {
    let searched = Searched::of(page, request);
    let stay = || redirect(own_path(&request.path) + &searched.address(page));
    let Some(load) = page.load else {
        return Ok(stay());
    };
    let Reads::With(given) = kept::reads(app.table, &page.segments, load, request) else {
        return Ok(stay());
    };
    let Some((mut call, found)) = asked(app.table, &page.segments, load, request, &given) else {
        return Ok(stay());
    };
    call.query = searched.query(page);
    // Whoever `only:` leaves out is refused here as they are the page.
    ctx.set_page(Some(Box::new(PageReader {
        page: number,
        people: Vec::new(),
        user: None,
    })));
    let answered =
        crate::boxed(|| limited_request(app, executor, ctx, &call, request_id, found)).await;
    ctx.take_page();
    // What refused it, the page says when it is opened again.
    let still = answered.status == 200
        && stage(app, page, &answered.body).is_some_and(|(record, stage)| {
            stage.name == at
                && button
                    .needs
                    .as_ref()
                    .is_none_or(|needs| met(needs, &record) == Some(true))
        });
    if !still {
        return Ok(stay());
    }
    match leaving::leaving(app, ctx, leave, load, &answered) {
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
pub(super) fn redirect(to: String) -> Response {
    Response {
        status: 303,
        headers: vec![
            ("location".to_string(), to),
            ("cache-control".to_string(), "no-store".to_string()),
        ],
        ..Response::default()
    }
}

/// The button `name` of `page` where it says it is, at `stage`.
pub(super) fn button_at<'p>(page: &'p PagePlan, stage: &str, name: &str) -> Option<&'p PageButton> {
    let board = page.board.as_ref();
    let rows = board.map_or(&page.list, |board| &board.rows);
    let buttons = match (rows, board) {
        (Some(list), _) if stage == EACH => &list.buttons,
        (_, Some(board)) if stage == CARD => &board.buttons,
        _ => {
            let held = page.stages.iter().find(|held| held.name == stage)?;
            &held.buttons
        }
    };
    buttons.iter().find(|held| held.name == name)
}

/// The address `to`, whose placeholders are those of `page`'s own.
fn filled(to: &[PageSegment], page: &PagePlan, request: &Request) -> String {
    let sent: Vec<&str> = segments(&request.path).collect();
    let parts: Vec<&str> = to
        .iter()
        .filter_map(|segment| match segment {
            PageSegment::Fixed(text) => Some(text.as_str()),
            PageSegment::Param(_) => {
                let at = page.segments.iter().position(|own| own == segment)?;
                sent.get(at).copied()
            }
        })
        .collect();
    own_path(&parts.join("/"))
}

/// A call of a route by a press, with nothing yet of what the browser
/// keeps.
pub(super) struct Calling<'a> {
    pub address: &'a [PageSegment],
    pub number: u32,
    pub row: &'a [(String, String)],
    /// Its input as JSON, when it takes one.
    pub body: Option<Vec<u8>>,
    pub key: Option<&'a str>,
    pub csrf: Option<&'a str>,
    /// Whether it is of a press the page may have kept, to send later.
    pub late: bool,
}

/// What the route answers, given what the browser keeps, and the cookies
/// that keep it. One that is of no more use is made anew, once.
pub(super) async fn called_with_kept(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    calling: &Calling<'_>,
) -> Result<(Response, Vec<(String, String)>), Box<Response>> {
    let mut anew = false;
    loop {
        // A second try is another request, so it has a key of its own.
        let key = calling.key.map(|key| match anew {
            true => format!("{key}-anew"),
            false => key.to_string(),
        });
        let press = kept::Press {
            address: calling.address,
            number: calling.number,
            row: calling.row,
            key: key.as_deref(),
            csrf: calling.csrf,
        };
        let given = kept::filled(app, executor, ctx, request, request_id, press, anew).await?;
        let values = [calling.row, &given.values].concat();
        let Some((mut call, found)) =
            asked(app.table, calling.address, calling.number, request, &values)
        else {
            return Err(Box::new(runtime_failure(INVALID_REQUEST, request_id, None)));
        };
        call.query = sought(app.table, calling.number, calling.row);
        if let Some(body) = &calling.body {
            call.headers
                .push(("content-type".into(), "application/json".into()));
            call.body.clone_from(body);
        }
        for (name, value) in [
            (super::idempotency::HEADER, key.as_deref()),
            (CSRF_HEADER, calling.csrf),
        ] {
            call.headers
                .extend(value.map(|value| (name.to_string(), value.to_string())));
        }
        ctx.set_late_press(calling.late);
        let answered =
            crate::boxed(|| limited_request(app, executor, ctx, &call, request_id, found)).await;
        ctx.set_late_press(false);
        let over = kept::over(
            app.table,
            calling.address,
            calling.number,
            calling.row,
            &answered,
        );
        if over.is_none() || anew {
            return Ok((answered, given.headers));
        }
        anew = true;
    }
}

/// A page whose browser keeps nothing for it to show: its `none` words,
/// under why a press was refused when one was, and its links.
fn nothing(
    app: &App<'_>,
    locales: Option<&LocalePlan>,
    page: &PagePlan,
    locale: u32,
    (refused, sites): (Option<&Refusal>, &Sites),
    request_id: &str,
) -> Response {
    let drawn = locales
        .zip(page.nothing.as_ref())
        .and_then(|(plan, words)| {
            let title = Reader { app, locale, plan }.says(words)?;
            Some(Body {
                about: String::new(),
                card: None,
                main: String::new(),
                above: String::new(),
                title: escape_html(&title),
                inside: listing::links(Reader { app, locale, plan }, page, None)?,
            })
        });
    let Some(mut drawn) = drawn else {
        return runtime_failure(ROUTE_NOT_FOUND, request_id, None);
    };
    let mut response = Response {
        status: 200,
        ..Response::default()
    };
    if let Some(refused) = refused.filter(|refused| refused.sent()) {
        let sent = &refused.response;
        response.status = sent.status;
        response.code.clone_from(&sent.code);
        let json = serde_json::from_slice(&sent.body).ok();
        drawn.above = alert(&why(app, &page.api, json.as_ref(), locale, locales));
    }
    finish(
        app.table,
        &page.name,
        response,
        &drawn,
        locale,
        Cache::Never,
        sites,
    )
}

/// A page of words alone (area 22, "Pages of words"): nothing on it is
/// pressed.
fn plain(
    app: &App<'_>,
    reader: Option<Reader<'_>>,
    page: &PagePlan,
    (listed, sites): (Option<&front::Listed>, &Sites),
    request_id: &str,
) -> Response {
    let drawn = reader.zip(listed).and_then(|(reader, listed)| {
        front::body(reader, page, listed, &|say| {
            about(reader, page, &Value::None, say)
        })
    });
    let Some(drawn) = drawn else {
        return runtime_failure(ROUTE_NOT_FOUND, request_id, None);
    };
    let locale = reader.map_or(0, |reader| reader.locale);
    let response = Response {
        status: 200,
        ..Response::default()
    };
    // It says the same to everyone, so Back shows it without asking again,
    // but for what its routes answer, which may have changed since, or a
    // link for whoever is signed in.
    let reads = page.sections.iter().any(|section| section.list.is_some());
    finish(
        app.table,
        &page.name,
        response,
        &drawn,
        locale,
        match reads || counts::differs(app.table.site.as_ref()) {
            true => Cache::Never,
            false => Cache::Back,
        },
        sites,
    )
}

/// What a general page is about, escaped: its `description:`, and without one
/// the text under its title. A journey is its reader's own, so it says
/// nothing of itself.
fn about(reader: Reader<'_>, page: &PagePlan, record: &Value, say: &str) -> Option<String> {
    let text = match &page.description {
        Some(entry) => reader.said(entry, record)?,
        None if page.stage.is_some() => String::new(),
        None => say.to_string(),
    };
    let lines: Vec<&str> = text.split_whitespace().collect();
    Some(escape_html(&lines.join(" ")))
}

/// `parts`, each a heading and what is under it, as HTML. Each is a
/// `details`, so it opens with no script and from a keyboard, and finding a
/// word on the page opens the part that has it. Of tabs one is open, and on a
/// narrow screen, or in a browser that can't put them side by side, they are
/// one above the other.
pub(super) fn laid_out(layout: PageLayout, parts: &[(String, String)]) -> String {
    if parts.is_empty() {
        return String::new();
    }
    let (class, name) = match layout {
        PageLayout::Columns => {
            let parts = parts
                .iter()
                .map(|(title, text)| format!("<section>{title}{text}</section>"));
            return format!("<div class=\"columns\">{}</div>", parts.collect::<String>());
        }
        PageLayout::Accordion => ("accordion", ""),
        PageLayout::Tabs => ("tabs", " name=\"tabs\""),
    };
    let mut out = format!("<div class=\"{class}\">");
    for (at, (title, text)) in parts.iter().enumerate() {
        let open = match layout {
            PageLayout::Tabs if at == 0 => " open",
            _ => "",
        };
        out.push_str(&format!(
            "<details{name}{open}><summary>{title}</summary><div>{text}</div></details>"
        ));
    }
    out + "</div>"
}

/// `text`, a paragraph for each of its lines.
pub(super) fn paragraphs(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| format!("<p>{}</p>", escape_html(line)))
        .collect()
}

/// One button of a page: its stage, its name, and what its row filled in.
#[derive(PartialEq, Eq)]
struct Pressed {
    stage: String,
    name: String,
    row: Vec<(String, String)>,
}

impl Pressed {
    fn new(stage: &str, name: &str, row: Vec<(String, String)>) -> Pressed {
        Pressed {
            stage: stage.to_string(),
            name: name.to_string(),
            row,
        }
    }

    fn of<'p>(&self, page: &'p PagePlan) -> Option<&'p PageButton> {
        button_at(page, &self.stage, &self.name)
    }
}

/// Why pressing a button changed nothing, and what was filled in to press
/// it, so nobody types it twice.
struct Refusal {
    response: Response,
    button: Option<Pressed>,
    answers: Answers,
    wrong: Vec<Wrong>,
    /// What its choices may be, when that was asked before refusing it.
    offered: Option<Listed>,
    /// What Jadpo itself says of it, ahead of the failure's own words.
    says: Option<String>,
}

impl Refusal {
    /// Whether it says why something wasn't done, not that a button has more
    /// to ask first.
    fn sent(&self) -> bool {
        self.response.status != 200
    }

    fn of(response: Response) -> Box<Refusal> {
        Box::new(Refusal {
            response,
            button: None,
            answers: Answers::default(),
            wrong: Vec::new(),
            offered: None,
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
    pairs(body)
}

/// The names and values of an address's query, or of a form that was sent.
pub(super) fn pairs(text: &str) -> Vec<(String, String)> {
    text.split('&')
        .filter_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            Some((percent_decode(name, true)?, percent_decode(value, true)?))
        })
        .collect()
}

const FORM: &str = "application/x-www-form-urlencoded";

/// Whether `name` is a placeholder of `route`'s path.
pub(super) fn in_path(route: &jadpo_std::http::RoutePlan, name: &str) -> bool {
    route
        .segments
        .iter()
        .any(|segment| matches!(segment, Segment::Param { name: own, .. } if own == name))
}

/// What a `GET` route is asked of `row` beside its path, as a query string:
/// each value its placeholders don't take and that was given.
pub(super) fn sought(table: &RouteTable, number: u32, row: &[(String, String)]) -> Option<String> {
    let route = table.routes.get(number as usize)?;
    if route.method != HttpMethod::Get {
        return None;
    }
    let parts: Vec<String> = row
        .iter()
        .filter(|(name, value)| !value.is_empty() && !in_path(route, name))
        .map(|(name, value)| format!("{name}={}", percent_encode(value)))
        .collect();
    (!parts.is_empty()).then(|| parts.join("&"))
}

/// `request` as a caller of route `number` would send it: the route's own
/// method and path, each placeholder as the page's address was sent it, no
/// body and nothing that spoke of one; and what finding that route gives.
pub(super) fn asked(
    table: &RouteTable,
    address: &[PageSegment],
    number: u32,
    request: &Request,
    row: &[(String, String)],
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
                    .position(|own| matches!(own, PageSegment::Param(own) if own == name));
                match at {
                    Some(at) => path.push_str(sent.get(at)?),
                    None => {
                        let (_, value) = row.iter().find(|(param, _)| param == name)?;
                        // A part left empty, or `..`, would be another route.
                        if value.is_empty() || value.chars().all(|c| c == '.') {
                            return None;
                        }
                        path.push_str(&percent_encode(value));
                    }
                }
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
    reader.user = ctx
        .caller()
        .filter(|by| by.key.starts_with("user "))
        .and_then(|by| field(&by.value, "id").cloned());
    let Some(load) = page
        .load
        .filter(|_| response.status == 200 && !page.people.is_empty())
    else {
        ctx.set_page(Some(reader));
        return response;
    };
    let mut reading = Reading::new(app.codecs, Vec::new());
    let key = placeholders(app, load, request, &mut reading)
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
#[derive(Clone)]
pub(super) struct Shown<'a> {
    pub page: &'a PagePlan,
    /// The records the app draws itself.
    pub cards: &'a Cards,
    /// Its `refresh_on:`, with what its address gives it.
    refresh_on: Option<String>,
    /// How many its list has, as what counts them answered.
    found: Option<&'a Value>,
    /// Where its record's picture is for whoever isn't signed in, when they
    /// may open the page.
    shared: Option<String>,
    /// Its component, drawn.
    element: Option<String>,
    /// What its address says it is searched by.
    pub searched: &'a Searched,
    /// Who its reader is of the people it tells apart, by place.
    people: &'a [u32],
    /// Their own `id`, when they are signed in.
    pub user: Option<&'a Value>,
    /// What this drawing's buttons are pressed with once.
    key: Option<String>,
    csrf: Option<&'a str>,
    /// Why what was just sent was refused.
    refused: Option<&'a Refusal>,
    /// What its buttons' answers are chosen from.
    listed: &'a Listed,
    sites: &'a Sites,
    /// The same for the button just pressed, when some of its answers depend
    /// on others.
    offered: Option<&'a Listed>,
    /// Whether this is what a press will do, drawn before anyone presses it.
    foretold: bool,
}

impl Shown<'_> {
    /// The same page, drawn as a press will leave it.
    fn ahead(&self) -> Self {
        Shown {
            foretold: true,
            refused: None,
            offered: None,
            ..self.clone()
        }
    }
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
                let after =
                    locales.and_then(|plan| record_after(app, shown, &response.body, locale, plan));
                drawn.inside.push_str(&after.unwrap_or_default());
                // Nothing was refused when there is only more to ask.
                if let Some(refused) = shown.refused.filter(|refused| refused.sent()) {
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
                    let alert = alert(&why);
                    // Beside what it is about, when that is a dialog.
                    if drawn.inside.contains(REFUSED_HERE) {
                        drawn.inside = drawn.inside.replacen(REFUSED_HERE, &alert, 1);
                    } else {
                        drawn.above.insert_str(0, &alert);
                    }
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
    } else if let Some(again) = locales
        .filter(|_| searches(shown.page, &response))
        .and_then(|plan| search_again(Reader { app, locale, plan }, shown, &response))
    {
        again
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
        shown.sites,
    )
}

/// Whether `response` refuses what `page` was searched by, which whoever
/// searched can put right.
fn searches(page: &PagePlan, response: &Response) -> bool {
    page.find.is_some() && response.status == 422
}

/// The page with nothing found yet, what was wrong beside each answer.
fn search_again(reader: Reader<'_>, shown: &Shown<'_>, response: &Response) -> Option<Body> {
    let page = shown.page;
    let find = page.find.as_ref()?;
    let answered = serde_json::from_slice(&response.body).ok();
    let fields: Vec<&PageField> = find.fields.iter().collect();
    let wrong = forms::about(reader, &fields, &[], &page.api, answered.as_ref());
    let title = reader.says(&page.stages.first()?.words.title)?;
    let above = match wrong.is_empty() {
        true => why(
            reader.app,
            &page.api,
            answered.as_ref(),
            reader.locale,
            Some(reader.plan),
        ),
        false => reader.own("page_check_answers", &[])?,
    };
    Some(Body {
        about: String::new(),
        card: None,
        main: String::new(),
        above: alert(&above),
        title: escape_html(&title),
        inside: listing::find(reader, find, shown.searched, &wrong, shown.listed)?,
    })
}

/// The language a request is answered in.
pub(super) fn locale(locales: Option<&LocalePlan>, request: &Request) -> u32 {
    locales.map_or(0, |plan| {
        jadpo_value::locale::from_accept_language(language::wanted(request).as_deref(), plan)
    })
}

/// Whether a browser may keep what it was sent.
#[derive(Clone, Copy)]
pub(super) enum Cache {
    Never,
    /// Only the browser's own, for its Back button: a form's step.
    Back,
}

/// `response` with `body` drawn as a page of the journey `name`, which
/// reaches `sites`.
pub(super) fn finish(
    table: &RouteTable,
    name: &str,
    mut response: Response,
    body: &Body,
    locale: u32,
    cache: Cache,
    sites: &Sites,
) -> Response {
    let script = added(
        table,
        name,
        locale,
        policy(table, sites),
        &response,
        sites.sent.as_deref(),
    );
    response
        .headers
        .retain(|(name, _)| !OWN.contains(&name.to_ascii_lowercase().as_str()));
    response.headers.extend(
        [
            ("content-type", "text/html; charset=utf-8"),
            (
                "cache-control",
                match cache {
                    // What it says of a press is said once.
                    _ if sites.around.done.is_some() => "no-store",
                    Cache::Never => "no-store",
                    Cache::Back => "private, no-cache",
                },
            ),
            ("vary", "accept-language"),
            ("referrer-policy", "same-origin"),
            ("x-content-type-options", "nosniff"),
            ("content-security-policy", &script.policy),
        ]
        .map(|(name, value)| (name.to_string(), value.to_string())),
    );
    let around = Around::of(table, name, locale, &sites.around).unwrap_or_default();
    let failed = || sites.around.drawn.fault.clone();
    response.fault = response.fault.take().or_else(failed);
    let done = sites
        .around
        .done
        .as_deref()
        .map_or_else(String::new, |done| {
            format!(
                "<p class=\"done\" role=\"status\">{}</p>",
                escape_html(done)
            )
        });
    let icon = table
        .pictures
        .iter()
        .find(|held| held.path.starts_with(SITE_ICONS));
    let icon = icon.map_or_else(String::new, |AppPicture { path, .. }| {
        format!(
            "<link rel=\"icon\" href=\"{path}\"><link rel=\"apple-touch-icon\" href=\"{path}\">"
        )
    });
    let origin = sites.origin.as_deref();
    let drawn = document(
        name,
        (body, &done),
        locale,
        (look(table), table.theme.as_deref(), &icon, origin),
        &script,
        &around,
    );
    response.body = drawn.into_bytes();
    response.headers.extend(script.headers);
    // Its route has renewed the session already when it read who this is.
    let set = |(name, _): &(String, String)| name.eq_ignore_ascii_case("set-cookie");
    if !response.headers.iter().any(set) {
        response
            .headers
            .extend(sites.around.renewed.iter().cloned());
    }
    response.headers.extend(sites.around.told.clone());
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
    /// What it is about, for search engines and wherever it is shared;
    /// empty for one only its reader can open.
    pub about: String,
    /// The picture shown with it where it is shared.
    pub card: Option<Card>,
    /// What its `main` tells the page's script, as attributes.
    pub main: String,
    pub above: String,
    pub title: String,
    pub inside: String,
}

/// The picture on a card of the page, such as a message shows of a link to
/// it (area 22, "What a page is about").
pub(super) struct Card {
    /// Its path here, escaped.
    pub address: String,
    /// What it shows, escaped.
    pub shows: String,
    pub size: Option<(u32, u32)>,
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
        about: String::new(),
        card: None,
        main: String::new(),
        above: String::new(),
        title: escape_html(text),
        inside: String::new(),
    }
}

/// The record a page's route answered, and the stage it is at.
pub(super) fn stage<'p>(
    app: &App<'_>,
    page: &'p PagePlan,
    answered: &[u8],
) -> Option<(Value, &'p PageStage)> {
    let json = serde_json::from_slice(answered).ok()?;
    // A list has nothing of its own to say.
    let listed = page.list.as_ref().is_some_and(|list| list.field.is_none());
    if listed || page.board.is_some() {
        return Some((Value::None, page.stages.first()?));
    }
    let output = app.table.routes.get(page.load? as usize)?.output?;
    let record = app
        .codecs
        .read(output, &json, &Path::default(), &mut Vec::new())?;
    let Some(held) = &page.stage else {
        return Some((record, page.stages.first()?));
    };
    let Value::Variant(at) = field(&record, held)? else {
        return None;
    };
    let stage = page.stages.iter().find(|stage| *stage.name == *at.name)?;
    Some((record, stage))
}

/// What is said in place of `component` when the list it draws, which its
/// route `answered`, has nothing in it.
fn empty<'p>(component: &'p PageComponent, answered: &[u8]) -> Option<&'p TranslationEntry> {
    let none = component.none.as_ref()?;
    let answered = serde_json::from_slice(answered).ok()?;
    listing::items(&answered)?.is_empty().then_some(none)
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
    let Shown {
        page,
        people,
        ref refresh_on,
        ..
    } = *shown;
    let (record, stage) = stage(app, page, answered)?;
    let reader = Reader { app, locale, plan };
    let words = stage.words_for(people, page.made_for);
    let title = reader.said(&words.title, &record)?;
    let say = match &words.say {
        Some(entry) => reader.said(entry, &record)?,
        None => String::new(),
    };
    let sent: serde_json::Value = serde_json::from_slice(answered).ok()?;
    let mut inside = String::new();
    if let Some(price) = &page.price {
        inside = price::drawn(reader, price, &record, Some(shown.cards))?;
    }
    if !say.is_empty() {
        inside.push_str(&format!("<p>{}</p>", escape_html(&say)));
    }
    let mut above = String::new();
    if let Some(held) = &page.picture {
        above.push_str(front::BESIDE);
        inside.push_str(&front::beside(reader, held)?);
    }
    if let Some(held) = &page.photo {
        let own = photo::drawn(reader, held, &record, false)?;
        let follows = held.follows.as_ref();
        let lead = match follows {
            Some(answer) => followed(shown, stage, answer, &own, &sent),
            None => own,
        };
        inside.push_str(&match &held.more {
            Some(more) => photo::several(reader, more, &record, lead, &escape_html(&title))?,
            None => lead,
        });
    }
    if let Some(held) = &page.map {
        inside.push_str(&map::of_record(reader, held, &record)?);
    }
    if let Some(find) = &page.find {
        inside.push_str(&listing::find(
            reader,
            find,
            shown.searched,
            &[],
            shown.listed,
        )?);
    }
    if page.board.is_none() {
        if let (Some(found), Some(counts)) = (shown.found, &page.found) {
            let words = escape_html(&reader.said(&counts.words, found)?);
            inside.push_str(&format!("<p class=\"found\">{words}</p>"));
        }
        if let (Some(chart), Some(list)) = (&page.chart, &page.list) {
            inside.push_str(&chart::of(reader, chart, list, &sent)?);
        }
        inside.push_str(&listing::sorts(reader, shown)?);
    }
    if let Some(list) = &page.list {
        if let Some(held) = &list.map {
            inside.push_str(&map::of_rows(reader, held, list, &sent)?);
        }
        inside.push_str(&listing::rows(reader, shown, list, &sent, None)?);
    }
    if let Some(board) = &page.board {
        inside.push_str(&super::board::drawn(reader, shown, board, &sent)?);
    }
    if let Some(component) = &page.component {
        match empty(component, answered) {
            Some(none) => inside.push_str(&listing::none(reader, none)?),
            None => inside.push_str(shown.element.as_deref()?),
        }
        let more = component.more.as_ref();
        inside.push_str(&listing::more(reader, shown, more, &sent)?);
    }
    // What is said at length comes after what can be done.
    let mut texts_said = String::new();
    match page.layout {
        Some(layout) => {
            let (texts, facts): (Vec<_>, Vec<_>) =
                page.facts.iter().cloned().partition(|fact| fact.text);
            inside.push_str(&listing::facts(reader, &facts, &record, Some(shown.cards))?);
            let mut parts = Vec::new();
            for fact in &texts {
                let value = field(&record, &fact.field)?;
                if !matches!(value, Value::None) {
                    let hint = match &fact.hint {
                        Some(hint) => paragraphs(&reader.says(hint)?),
                        None => String::new(),
                    };
                    let title = escape_html(&reader.says(&fact.label)?);
                    parts.push((
                        match layout {
                            PageLayout::Columns => format!("<h2>{title}</h2>"),
                            _ => title,
                        },
                        paragraphs(&reader.shows(value)?) + &hint,
                    ));
                }
            }
            texts_said = laid_out(layout, &parts);
        }
        None => inside.push_str(&listing::facts(
            reader,
            &page.facts,
            &record,
            Some(shown.cards),
        )?),
    }
    let mut buttons = String::new();
    for button in stage.buttons.iter().filter(|b| b.shown_to(people)) {
        let drawn = press(reader, shown, &stage.name, button, (&record, &sent), None)?;
        buttons.push_str(&(drawn.press + &drawn.dialog));
    }
    if !buttons.is_empty() {
        inside.push_str(&format!("<div class=\"buttons\">{buttons}</div>"));
    }
    inside.push_str(&texts_said);
    if let Some(timeline) = &page.timeline {
        inside.push_str(&timeline::drawn(reader, timeline, &record)?);
    }
    inside.push_str(&listing::links(reader, page, Some((&record, &sent)))?);
    Some(Body {
        about: about(reader, page, &record, &say)?,
        card: match page.photo.as_ref().zip(shown.shared.as_deref()) {
            Some((held, address)) => photo::card(reader, held, &record, address)?,
            None => match &page.picture {
                Some(held) => Some(front::card(reader, held)?),
                None => None,
            },
        },
        main: scripted(page, refresh_on.as_deref(), shown.csrf),
        above,
        title: escape_html(&title),
        inside,
    })
}

/// The picture of what someone has chosen for `answer`, or the page's `own`
/// while they have chosen nothing or that has none. The page's script puts
/// one in place of the other as they choose, so it has both.
fn followed(
    shown: &Shown<'_>,
    stage: &PageStage,
    answer: &str,
    own: &str,
    sent: &serde_json::Value,
) -> String {
    let asks = |button: &PageButton| {
        button.shown_to(shown.people) && button.fields.iter().any(|field| field.name == answer)
    };
    let Some(first) = stage.buttons.iter().find(|button| asks(button)) else {
        return own.to_string();
    };
    let pressed = shown.refused.filter(|refused| {
        let button = refused.button.as_ref().and_then(|held| held.of(shown.page));
        button.is_some_and(asks)
    });
    let chosen = match pressed {
        Some(refused) => {
            let listed = shown.offered.unwrap_or(shown.listed);
            forms::pictured(listed, answer, refused.answers.get(answer))
        }
        None => {
            let starting = Answers::starting(&first.fields, sent, shown.listed);
            forms::pictured(shown.listed, answer, starting.get(answer))
        }
    };
    format!(
        "<div data-follows=\"{}\">{}<template>{own}</template></div>",
        escape_html(answer),
        chosen.unwrap_or(own)
    )
}

/// What a page with something for its script to do says on its `main`: its
/// buttons are sent without leaving it, so it goes on listening at `live`
/// and holds the presses it has kept.
fn scripted(page: &PagePlan, live: Option<&str>, csrf: Option<&str>) -> String {
    let mut out = String::new();
    if live.is_some() || page.keeps_presses() {
        out.push_str(" data-press");
        // What tells one session's kept presses from another's.
        if let Some(token) = csrf {
            out.push_str(&format!(" data-csrf=\"{}\"", escape_html(token)));
        }
    }
    if let Some(address) = live {
        out.push_str(&format!(
            " data-start=\"live\" data-live=\"{}\"",
            escape_html(address)
        ));
    }
    out
}

/// A button, drawn.
struct Drawn {
    press: String,
    /// The dialog it opens, which is never inside a menu: that closes as the
    /// dialog opens.
    dialog: String,
    /// Whether it asks something where it is.
    asks: bool,
}

/// Where a dialog that is open again says why its press was refused.
const REFUSED_HERE: &str = "<!--refused-->";

/// One button, a form of its own: it is sent to the page's own address,
/// which an `action` left out means.
fn press(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    stage: &str,
    button: &PageButton,
    (record, sent): (&Value, &serde_json::Value),
    row: Option<(&str, Vec<(String, String)>)>,
) -> Option<Drawn> {
    let name = &button.name;
    // What keeps its ids and its key apart from every other button's.
    let (own, about, row) = match row {
        Some((at, row)) => (format!("{name}-{at}"), format!("row-{at}"), row),
        None => (name.clone(), String::new(), Vec::new()),
    };
    let mut told = match about.is_empty() {
        true => String::new(),
        false => format!(" aria-describedby=\"{about}\""),
    };
    let label = escape_html(&reader.said(&button.words, record)?);
    let look = button.look.class();
    // The page's script leaves the sending of one that leads to another site
    // to the browser: it could read no answer from there.
    let how = match (button.keep_offline, &button.leaves_for) {
        (true, _) => " data-keep",
        (false, Some(_)) => " data-leaves",
        (false, None) => "",
    };
    let now = button.at_once.as_ref().map_or("", |_| " data-now");
    // The answer the page's address holds, once someone chooses another.
    let mut opens = button.fields.iter().filter(|_| about.is_empty());
    let opens = opens.find(|asked| forms::starts_first(asked));
    let opens = opens.map_or(String::new(), |asked| {
        format!(" data-opens=\"{}\"", escape_html(&asked.name))
    });
    let how = format!("{how}{now}{opens}");
    let mut out = String::new();
    let mut again = false;
    let mut held = String::new();
    let mut waits = String::new();
    let mut says = label.clone();
    // The dialog it asks in, open again once a press of it has come back.
    let mut dialog = button.dialog.as_ref();
    if let Some(needs) = &button.needs
        && !met(needs, record)?
    {
        let why = escape_html(&reader.said(&needs.words, record)?);
        waits = format!("<p class=\"needs\" id=\"needs-{own}\">{why}</p>");
        held = " disabled".to_string();
        let which = format!("needs-{own} {about}");
        told = format!(" aria-describedby=\"{}\"", which.trim_end());
        dialog = None;
    } else {
        // What was filled in to press this button is drawn again.
        let nothing = (
            Answers::starting(&button.fields, sent, shown.listed),
            Vec::new(),
        );
        let pressed = shown
            .refused
            .filter(|refused| {
                refused
                    .button
                    .as_ref()
                    .is_some_and(|at| at.stage == stage && at.name == *name && at.row == row)
            })
            .map(|refused| (&refused.answers, &refused.wrong));
        again = pressed.is_some();
        let (answers, wrong) = pressed.unwrap_or((&nothing.0, &nothing.1));
        let listed = shown.offered.filter(|_| pressed.is_some());
        let listed = listed.unwrap_or(shown.listed);
        let at = format!("{own}-");
        // What depends on an answer is asked once that has been given, not
        // for what it starts as, which nothing was listed for.
        let unasked = Answers::default();
        let given = pressed.map_or(&unasked, |(answers, _)| answers);
        let ready = forms::ready(&button.fields, given, wrong, Some(listed));
        for asked in &ready {
            out.push_str(&reader.control(&at, asked, answers, wrong, listed)?);
        }
        if forms::depends(&button.fields) {
            out.push_str(&forms::now_asked(&ready));
            // Until it has asked for everything, a press only asks for more.
            if ready.len() < button.fields.len() {
                let on = escape_html(&reader.own("page_continue", &[])?);
                held = format!(" aria-label=\"{on}: {label}\"");
                says = on;
            }
        }
    }
    // Each its own key, so trying one button never uses up another's.
    let key = shown.key.as_ref().map(|key| format!("{key}-{own}"));
    let controls = std::mem::take(&mut out);
    for (field, value) in [(KEY, key.as_deref()), (CSRF, shown.csrf)] {
        if let Some(value) = value {
            out.push_str(&forms::hidden(field, value));
        }
    }
    for (param, value) in &row {
        out.push_str(&forms::hidden(&format!("{ROW}{param}"), value));
    }
    // What says which button it is, and that it is this page's, comes before
    // any file, which is kept only once that is known. Pressing return
    // presses this button, not one that takes a file away.
    let parts = forms::in_parts(&button.fields);
    if !parts.is_empty() && held.is_empty() {
        let mut first = forms::hidden(PRESS, &format!("{stage}.{name}"));
        first.push_str("<button type=\"submit\" class=\"first\" tabindex=\"-1\" aria-hidden=\"true\"></button>");
        out = first + &out + &controls;
    } else {
        out = controls + &out;
    }
    if let Some(dialog) = dialog {
        let id = format!("dialog-{own}");
        let title = escape_html(&reader.said(&dialog.words.title, record)?);
        let mut top = format!("<h2 id=\"{id}-title\">{title}</h2>");
        if let Some(say) = &dialog.words.say {
            top.push_str(&paragraphs(&reader.said(say, record)?));
        }
        let back = escape_html(&reader.own("page_go_back", &[])?);
        let place = if dialog.side { " side" } else { "" };
        let (open, why) = match (again, shown.refused.is_some_and(Refusal::sent)) {
            (true, true) => (" open", REFUSED_HERE),
            (true, false) => (" open", ""),
            _ => ("", ""),
        };
        // In it, the button is what it was opened for.
        let does = match button.look {
            ButtonLook::Secondary => ButtonLook::Primary,
            look => look,
        }
        .class();
        let press = format!(
            "<button type=\"button\" class=\"{look}\" command=\"show-modal\" commandfor=\"{id}\" aria-haspopup=\"dialog\"{told}>{label}</button>"
        );
        let dialog = format!(
            "<dialog class=\"dialog{place}\" id=\"{id}\" aria-labelledby=\"{id}-title\" closedby=\"any\"{open}>{why}<form method=\"post\"{parts}{how}>{top}{out}<div class=\"buttons\"><button type=\"button\" class=\"secondary\" command=\"close\" commandfor=\"{id}\">{back}</button><button type=\"submit\" class=\"{does}\" name=\"{PRESS}\" value=\"{stage}.{name}\"{held}>{says}</button></div></form></dialog>"
        );
        return Some(Drawn {
            press,
            dialog,
            asks: false,
        });
    }
    let press = format!(
        "<form method=\"post\"{parts}{how}>{out}<button type=\"submit\" class=\"{look}\" name=\"{PRESS}\" value=\"{stage}.{name}\"{held}{told}>{says}</button>{waits}</form>"
    );
    Some(Drawn {
        press,
        dialog: String::new(),
        asks: !button.fields.is_empty(),
    })
}

/// One row of a list, or a board's card: its place in it, what it holds,
/// and that as it was sent.
#[derive(Clone, Copy)]
pub(super) struct Row<'a> {
    pub at: &'a str,
    pub item: &'a Value,
    pub sent: &'a serde_json::Value,
}

/// The buttons of `row`, which the board's `card` holds when that is
/// another: those offered at the stage the card is at.
pub(super) fn row_buttons(
    reader: Reader<'_>,
    shown: &Shown<'_>,
    buttons: &[PageButton],
    row: Row<'_>,
    card: Option<Row<'_>>,
) -> Option<String> {
    let mut drawn = Vec::new();
    let holds = card.unwrap_or(row);
    let stage = match card.is_none() && shown.page.board.is_some() {
        true => CARD,
        false => EACH,
    };
    for button in buttons {
        if let Some((held, stages)) = &button.at {
            let Value::Variant(at) = field(holds.item, held)? else {
                return None;
            };
            if !stages.iter().any(|stage| **stage == *at.name) {
                continue;
            }
        }
        let own = button.from.iter().map(|from| (from, row.sent));
        let above = button.above.iter().map(|from| (from, holds.sent));
        let filled = own
            .chain(above)
            .map(|((param, held), sent)| Some((param.clone(), listing::text(sent.get(held)?))))
            .collect::<Option<_>>()?;
        let about = Some((row.at, filled));
        let sent = (row.item, row.sent);
        drawn.push(press(reader, shown, stage, button, sent, about)?);
    }
    // More than fit beside each other: those after the first are in a menu,
    // but for one that asks something where it is.
    let folds = drawn.len() > BESIDE;
    let (mut beside, mut others, mut dialogs) = (String::new(), String::new(), String::new());
    for (at, button) in drawn.into_iter().enumerate() {
        match folds && at > 0 && !button.asks {
            true => others.push_str(&button.press),
            false => beside.push_str(&button.press),
        }
        dialogs.push_str(&button.dialog);
    }
    if !others.is_empty() {
        let id = format!("others-{stage}-{}", row.at);
        let more = escape_html(&reader.own("page_others", &[])?);
        beside.push_str(&format!(
            "<button type=\"button\" class=\"secondary\" popovertarget=\"{id}\" aria-describedby=\"row-{}\">{more}</button><div popover class=\"others\" id=\"{id}\">{others}</div>",
            row.at
        ));
    }
    Some(match beside.is_empty() {
        true => beside,
        false => format!("<div class=\"buttons\">{beside}{dialogs}</div>"),
    })
}

/// What each of `buttons` that shows its result straight away will make of
/// the row or the card `row`, `drawn` with what that changes: the page's
/// script puts one in place of the row as its button is pressed, until the
/// server has answered. Nothing in one is drawn ahead again.
pub(super) fn after(
    shown: &Shown<'_>,
    buttons: &[PageButton],
    stage: &str,
    row: Row<'_>,
    holds: Row<'_>,
    drawn: &dyn Fn(&Shown<'_>, &serde_json::Value) -> Option<String>,
) -> Option<String> {
    let mut out = String::new();
    if shown.foretold {
        return Some(out);
    }
    for button in buttons {
        let offered = match &button.at {
            Some((held, stages)) => match field(holds.item, held)? {
                Value::Variant(at) => stages.iter().any(|stage| **stage == *at.name),
                _ => return None,
            },
            None => true,
        };
        let blocked = match &button.needs {
            Some(needs) => !met(needs, row.item)?,
            None => false,
        };
        let Some(at_once) = button.at_once.as_ref().filter(|_| offered && !blocked) else {
            continue;
        };
        let html = match becomes(at_once, row.sent) {
            Some(sent) => drawn(&shown.ahead(), &sent)?,
            None => String::new(),
        };
        out.push_str(&then(stage, button, &html));
    }
    Some(out)
}

/// The same for the page's own record, whose heading may change too.
fn record_after(
    app: &App<'_>,
    shown: &Shown<'_>,
    answered: &[u8],
    locale: u32,
    plan: &LocalePlan,
) -> Option<String> {
    let (_, stage) = stage(app, shown.page, answered)?;
    let mut out = String::new();
    let sent: serde_json::Value = serde_json::from_slice(answered).ok()?;
    for button in &stage.buttons {
        if let Some(sent) = button
            .at_once
            .as_ref()
            .filter(|_| button.shown_to(shown.people))
            .and_then(|at_once| becomes(at_once, &sent))
        {
            let sent = sent.to_string();
            let held = body(app, &shown.ahead(), sent.as_bytes(), locale, plan)?;
            let html = format!("<h1>{}</h1>{}", held.title, held.inside);
            out.push_str(&then(&stage.name, button, &html));
        }
    }
    Some(out)
}

/// What the page's script finds by the button it is for.
fn then(stage: &str, button: &PageButton, html: &str) -> String {
    format!(
        "<template data-then=\"{stage}.{}\">{html}</template>",
        button.name
    )
}

/// `sent` with what `at_once` changes of it; `None` once it is gone.
fn becomes(at_once: &PageAtOnce, sent: &serde_json::Value) -> Option<serde_json::Value> {
    let PageAtOnce::Fields(fields) = at_once else {
        return None;
    };
    let mut sent = sent.clone();
    let held = sent.as_object_mut()?;
    for (field, becomes) in fields {
        let value = match becomes {
            PageBecomes::Nothing => serde_json::Value::Null,
            PageBecomes::Bool(yes) => (*yes).into(),
            PageBecomes::Variant(name) => name.as_str().into(),
        };
        held.insert(field.clone(), value);
    }
    Some(sent)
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

/// The header's links. On a narrow screen those that count nothing are behind
/// a button, when there is more than one: a `details`, which opens with no
/// script and by keyboard. Those that count something come after them, and
/// stay in view.
fn navigation(links: Vec<(String, bool)>, menu: impl FnOnce() -> Option<String>) -> String {
    let list = |links: Vec<(String, bool)>| {
        let links: String = links.into_iter().map(|(link, _)| link).collect();
        format!("<ul class=\"nav\">{links}</ul>")
    };
    if links.is_empty() {
        return String::new();
    }
    let many = links.iter().filter(|(_, counts)| !counts).count() > 1;
    let Some(menu) = many.then(menu).flatten() else {
        return format!("<nav>{}</nav>", list(links));
    };
    let (kept, folded): (Vec<_>, Vec<_>) = links.into_iter().partition(|(_, counts)| *counts);
    let folded = list(folded);
    let kept = match kept.is_empty() {
        true => String::new(),
        false => list(kept),
    };
    format!(
        "<nav>{}{kept}</nav>",
        super::opens::opens("menu", &menu, &folded)
    )
}

/// One of Jadpo's own words for getting around, escaped; `None` when the
/// site has no use for it.
fn own(site: &PageSite, key: &str, locale: u32) -> Option<String> {
    let words = &site.own;
    let mut entries = words.entries.iter();
    let entry = entries.find(|entry| entry.key.strip_prefix("jadpo.") == Some(key))?;
    // It may name the app, as any of Jadpo's words may, and nothing else.
    let args: Vec<Value> = entry
        .params
        .iter()
        .map(|_| Value::text(&words.app_name))
        .collect();
    let said = translated(entry, &args, locale, &site.locales).ok()?;
    Some(escape_html(&said))
}

/// A button on every page, whose words are `words`, escaped.
/// The icon in front of the words of `link`, which the page's styles draw in
/// the colour those have.
fn icon(link: &PageLink) -> String {
    let named = link.icon.as_ref();
    named.map_or_else(String::new, |name| {
        format!("<i class=\"icon\" data-icon=\"{name}\"></i>")
    })
}

fn every_page_button(link: &PageLink, words: &str, now: &counts::Around) -> String {
    let mut out = format!("<li><form method=\"post\" action=\"{}\">", counts::PRESSED);
    for (name, value) in [(KEY, &now.key), (CSRF, &now.csrf)] {
        if let Some(value) = value {
            out.push_str(&format!(
                "<input type=\"hidden\" name=\"{name}\" value=\"{}\">",
                escape_html(value)
            ));
        }
    }
    out.push_str(&format!(
        "<button type=\"submit\" name=\"{PRESS}\" value=\"{}\">{}{words}</button></form></li>",
        escape_html(counts::pressed_as(link)),
        icon(link)
    ));
    out
}

/// What every page of an app has around it, once `application { site: }`
/// says (area 22, "On every page"): outside `main`, so a page brought up to
/// date by its script leaves it be.
#[derive(Default)]
struct Around {
    /// What follows a page's title in the browser's tab.
    named: String,
    /// The site's name.
    called: String,
    top: String,
    foot: String,
    /// The links to the pages above this one, which `main` starts with.
    trail: String,
}

/// What `main` is called, for the link past what every page has.
const MAIN: &str = "main";

/// The links to the pages above `page`, told by its address: those at its
/// start that are pages too, whose names need no record.
fn above(
    table: &RouteTable,
    site: &PageSite,
    page: &PagePlan,
    locale: u32,
    here: &str,
) -> Option<String> {
    let path = here.split('?').next()?;
    let given: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let mut out = String::new();
    for upto in 0..page.segments.len() {
        let start = page.segments.get(..upto)?;
        let Some(held) = table.pages.iter().find(|held| held.segments == start) else {
            continue;
        };
        let to = format!("/{}", given.get(..upto)?.join("/"));
        // What the links on every page call it, or its own title, which on a
        // front page is a line about the app.
        let link = site
            .links()
            .find(|link| link.press.is_none() && link.to == to);
        let words = match (link, held.stages.as_slice()) {
            (Some(link), _) => &link.words,
            (None, _) if start.is_empty() => {
                let home = own(site, "page_home", locale)?;
                out.push_str(&format!("<li><a href=\"/\">{home}</a></li>"));
                continue;
            }
            (None, [only]) => &only.words.title,
            _ => continue,
        };
        if let Ok(words) = translated(words, &[], locale, &site.locales) {
            let (to, words) = (escape_html(&to), escape_html(&words));
            out.push_str(&format!("<li><a href=\"{to}\">{words}</a></li>"));
        }
    }
    if out.is_empty() {
        return None;
    }
    let called = own(site, "page_breadcrumbs", locale)?;
    Some(format!(
        "<nav class=\"breadcrumbs\" aria-label=\"{called}\"><ol>{out}</ol></nav>"
    ))
}

impl Around {
    fn of(table: &RouteTable, name: &str, locale: u32, now: &counts::Around) -> Option<Around> {
        let site = table.site.as_ref()?;
        let says = |words: &TranslationEntry| {
            Some(escape_html(
                &translated(words, &[], locale, &site.locales).ok()?,
            ))
        };
        let page = table.pages.iter().find(|page| page.name == name);
        // The page shown is marked where a link leads to it.
        let here = |to: &str| {
            page.is_some_and(|page| {
                let mut at = String::new();
                for segment in &page.segments {
                    let PageSegment::Fixed(text) = segment else {
                        return false;
                    };
                    at.push('/');
                    at.push_str(text);
                }
                to == if at.is_empty() { "/" } else { &at }
            })
        };
        // Those of `links`, the first of which is number `first` of all, that
        // whoever opened the page sees: each, and whether it counts something.
        let links = |links: &[PageLink], first: usize| {
            let seen = links.iter().zip(first..);
            seen.filter(|(link, _)| now.shows(link))
                .map(|(link, at)| {
                    let to = escape_html(&link.to);
                    let words = match now.counts.get(at) {
                        Some(Some(words)) => escape_html(words),
                        _ => says(&link.words)?,
                    };
                    let mark = if here(&link.to) {
                        " aria-current=\"page\""
                    } else {
                        ""
                    };
                    let drawn = match link.press {
                        Some(_) => every_page_button(link, &words, now),
                        None => {
                            format!("<li><a href=\"{to}\"{mark}>{}{words}</a></li>", icon(link))
                        }
                    };
                    Some((drawn, link.count.is_some()))
                })
                .collect::<Option<Vec<(String, bool)>>>()
        };
        let called = says(&site.name)?;
        // Its name leads home, in an app with a page there.
        let home = match table.pages.iter().any(|page| page.segments.is_empty()) {
            true => format!("<a class=\"home\" href=\"/\">{called}</a>"),
            false => format!("<span class=\"home\">{called}</span>"),
        };
        let before = site.header.len() + site.sidebar.len();
        let notices = links(&site.notices, before + site.footer.len())?;
        let notice = match (&site.notice, notices.len()) {
            (Some(notice), 0) => format!("<p class=\"notice\">{}</p>", says(notice)?),
            (None, 0) => String::new(),
            (_, several) => {
                let all: String = notices.into_iter().map(|(link, _)| link).collect();
                match own(site, "page_notices_stop", locale).filter(|_| several > 1) {
                    Some(stop) => format!(
                        "<section class=\"notice turns\"><input type=\"checkbox\" aria-label=\"{stop}\"><ul>{all}</ul></section>"
                    ),
                    None => format!("<section class=\"notice\"><ul>{all}</ul></section>"),
                }
            }
        };
        let mut search_box = String::new();
        if let Some(search) = &site.search {
            search_box.push_str(&format!(
                "<form method=\"get\" action=\"{}\" role=\"search\" class=\"search\"><input type=\"search\" name=\"{}\" aria-label=\"{words}\" placeholder=\"{words}\"><button type=\"submit\" aria-label=\"{words}\"></button></form>",
                escape_html(&search.to),
                escape_html(&search.answer),
                words = says(&search.words)?,
            ));
        }
        let mut upper = links(&site.header, 0)?;
        let side = links(&site.sidebar, site.header.len())?;
        // A narrow screen has no side, so its menu holds those too.
        upper.extend(
            side.iter()
                .map(|(link, _)| (link.replacen("<li>", "<li class=\"aside\">", 1), false)),
        );
        let menu = match upper.is_empty() {
            true => String::new(),
            false => navigation(upper, || own(site, "page_menu", locale)),
        };
        let part = |part: &Option<PageCard>, pieces: &Pieces<'_>| {
            let html = now.drawn.part(part.as_ref(), "", pieces)?;
            Some((format!(" {}", part.as_ref()?.class), html))
        };
        let pieces = [("name", home), ("search", search_box), ("links", menu)];
        let (class, inside) = part(&site.header_drawn, &pieces).unwrap_or_else(|| {
            let all: String = pieces.iter().map(|(_, piece)| piece.as_str()).collect();
            (String::new(), format!("<div>{all}</div>"))
        });
        let mut top = format!("<header class=\"site{class}\">{notice}{inside}</header>");
        if let Some(skip) = own(site, "page_skip", locale) {
            top.insert_str(0, &format!("<a class=\"skip\" href=\"#{MAIN}\">{skip}</a>"));
        }
        if !side.is_empty() {
            let side: String = side.into_iter().map(|(link, _)| link).collect();
            // The header may have links too, so a screen reader is told which
            // are these.
            let named = own(site, "page_menu", locale)
                .map(|menu| format!(" aria-label=\"{menu}\""))
                .unwrap_or_default();
            top.push_str(&format!(
                "<nav class=\"sidebar\"{named}><ul class=\"nav\">{side}</ul></nav>"
            ));
        }
        let mut foot = String::new();
        let mut groups = vec![String::new(); site.groups.len()];
        let mut last = String::new();
        for (at, link) in site.footer.iter().enumerate() {
            let drawn = links(std::slice::from_ref(link), before + at)?;
            let group = link.group.and_then(|group| groups.get_mut(group as usize));
            let into = group.unwrap_or(&mut last);
            into.extend(drawn.into_iter().map(|(link, _)| link));
        }
        let mut columns = String::new();
        for (words, held) in site.groups.iter().zip(&groups) {
            if !held.is_empty() {
                let words = says(words)?;
                columns.push_str(&format!(
                    "<section><h2>{words}</h2><ul>{held}</ul></section>"
                ));
            }
        }
        if !columns.is_empty() {
            columns = format!("<div class=\"groups\">{columns}</div>");
        }
        let languages = own(site, "page_language", locale).map_or_else(String::new, |called| {
            language::list(site, &called, locale, &now.here)
        });
        if !last.is_empty() {
            last = format!("<ul>{last}</ul>");
        }
        let pieces = [("links", columns + &last), ("languages", languages)];
        if let Some((class, html)) = part(&site.footer_drawn, &pieces) {
            foot = format!("<footer class=\"foot{class}\">{html}</footer>");
        } else if pieces.iter().any(|(_, piece)| !piece.is_empty()) {
            let all: String = pieces.iter().map(|(_, piece)| piece.as_str()).collect();
            foot = format!("<footer class=\"foot\">{all}</footer>");
        }
        let above = match (site.breadcrumbs, page) {
            (true, Some(page)) => above(table, site, page, locale, &now.here).unwrap_or_default(),
            _ => String::new(),
        };
        Some(Around {
            named: format!(" \u{b7} {called}"),
            called,
            top,
            foot,
            trail: above,
        })
    }
}

fn document(
    name: &str,
    (body, done): (&Body, &str),
    locale: u32,
    (look, theme, icon, origin): (&str, Option<&str>, &str, Option<&str>),
    script: &Added,
    around: &Around,
) -> String {
    let Around {
        named,
        called,
        top,
        foot,
        trail,
    } = around;
    let id = match top.is_empty() {
        true => String::new(),
        false => format!(" id=\"{MAIN}\""),
    };
    let lang = tag(locale);
    let dir = match jadpo_value::locale::direction(locale) {
        Value::Variant(direction) if direction.ordinal == 1 => " dir=\"rtl\"",
        _ => "",
    };
    let theme = theme.map_or_else(String::new, |theme| format!("<style>{theme}</style>"));
    // What an app's own CSS calls the page (area 22, "Your own CSS").
    let class = page_class(name);
    let Body {
        about,
        card,
        main,
        above,
        title,
        inside,
    } = body;
    // Who shares it is shown its title too, without the site's name.
    let mut described = String::new();
    // Where it is shared takes a picture by its whole address alone.
    let card = card.as_ref().zip(origin);
    if !about.is_empty() || card.is_some() {
        described.push_str(&format!(
            "<meta property=\"og:type\" content=\"website\"><meta property=\"og:title\" content=\"{title}\">"
        ));
        if !about.is_empty() {
            described.push_str(&format!(
                "<meta name=\"description\" content=\"{about}\"><meta property=\"og:description\" content=\"{about}\">"
            ));
        }
        if let Some((card, origin)) = card {
            let Card {
                address,
                shows,
                size,
            } = card;
            described.push_str(&format!(
                "<meta property=\"og:image\" content=\"{}{address}\"><meta property=\"og:image:alt\" content=\"{shows}\"><meta name=\"twitter:card\" content=\"summary_large_image\">",
                escape_html(origin)
            ));
            if let Some((width, height)) = size {
                described.push_str(&format!(
                    "<meta property=\"og:image:width\" content=\"{width}\"><meta property=\"og:image:height\" content=\"{height}\">"
                ));
            }
        }
        if !called.is_empty() {
            described.push_str(&format!(
                "<meta property=\"og:site_name\" content=\"{called}\">"
            ));
        }
    }
    let Added { style, after, .. } = script;
    format!(
        "<!doctype html>\n<html lang=\"{lang}\"{dir}><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{title}{named}</title>{described}{icon}<link rel=\"preload\" href=\"{FONT_PATH}\" as=\"font\" type=\"font/woff2\" crossorigin><style>{look}</style>{theme}{style}</head><body class=\"{class}\">{top}<main{id}{main}>{done}{trail}{above}<h1>{title}</h1>{inside}</main>{foot}{after}</body></html>\n"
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
