//! What the links and buttons on every page say to whoever opened this one
//! (area 22, "A header and footer"): how many there are of what a link leads
//! to, such as the things in someone's basket, whether they are signed in,
//! and what one of the buttons does.

use jadpo_std::HttpMethod;
use jadpo_std::http::{Authentication, RoutePlan, RouteTable};
use jadpo_std::pages::{PageLink, PageSite};
use jadpo_value::Value;
use jadpo_value::json::Path;

use super::cards::Cards;
use super::data::{self, Platform};
use super::forms::{Reader, call};
use super::identity::{self, Admitted};
use super::kept::{Reads, reads};
use super::look::Sites;
use super::pages::{
    CSRF, Cache, Calling, ELSEWHERE, KEY, PRESS, called_with_kept, field, finish, form, locale,
    message, redirect, why,
};
use super::{
    App, BODY_LIMIT, INVALID_REQUEST, REQUEST_TOO_LARGE, Request, Response, limited_request,
    runtime_failure,
};
use crate::ctx::Ctx;
use crate::executor::Executor;

/// Where the buttons on every page are sent.
pub(super) const PRESSED: &str = "/_jadpo/press";

/// What is on every page, as whoever opened this one sees it.
#[derive(Default)]
pub(super) struct Around {
    /// What each link of the header and then of the footer says in place of
    /// its own words, when it counts something.
    pub counts: Vec<Option<String>>,
    pub signed_in: bool,
    /// What the buttons send: a key, so that pressing one twice does it once,
    /// and the session's CSRF token.
    pub key: Option<String>,
    pub csrf: Option<String>,
    /// The session's cookies, when telling who this is renewed them.
    pub renewed: Vec<(String, String)>,
    /// The address this is, which picking a language comes back to.
    pub here: String,
    /// What the button whose press led here says, and the header that keeps
    /// the page after from saying it too.
    pub done: Option<String>,
    pub told: Option<(String, String)>,
    /// The header and the footer, when the app draws them itself.
    pub drawn: Cards,
    /// The app that asks for the page as data, when one does.
    pub data: Option<Platform>,
}

impl Around {
    /// Whether whoever opened the page sees `link`.
    pub fn shows(&self, link: &PageLink) -> bool {
        link.signed_in.is_none_or(|wanted| wanted == self.signed_in)
    }
}

/// Whether what is on every page can differ from one opening to the next, so
/// that no browser may keep it.
pub(super) fn differs(site: Option<&PageSite>) -> bool {
    site.is_some_and(|site| {
        let mut links = site.links();
        links.any(|link| link.count.is_some() || link.press.is_some() || link.signed_in.is_some())
    })
}

/// What is on every page for whoever sent `request`.
pub(super) async fn around(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    locale: u32,
) -> Around {
    let done = executor
        .plan()
        .locales
        .and_then(|plan| super::done::said(Reader { app, locale, plan }, request));
    let told = done.as_ref().and_then(|_| super::done::over(request));
    let here = match &request.query {
        Some(query) => format!("{}?{query}", request.path),
        None => request.path.clone(),
    };
    let data = data::asked(request).unwrap_or_default();
    let mut drawn = Cards::default();
    if let Some(site) = &app.table.site
        && let Some(plan) = executor.plan().locales
    {
        for part in [&site.header_drawn, &site.footer_drawn]
            .into_iter()
            .flatten()
        {
            let reader = Reader { app, locale, plan };
            drawn.alone(executor, ctx, reader, part).await;
        }
    }
    if !differs(app.table.site.as_ref()) {
        return Around {
            drawn,
            data,
            here,
            done,
            told,
            ..Around::default()
        };
    }
    let admitted = session(app, executor, ctx, request).await;
    let renewed = admitted.as_ref().and_then(|admitted| {
        let plan = app.table.identity.as_ref()?;
        Some(identity::renewal(plan, admitted.reissued.as_ref()?))
    });
    Around {
        drawn,
        data,
        counts: counted(app, executor, ctx, request, request_id, locale).await,
        signed_in: admitted.is_some(),
        key: ctx.new_id().map(|id| crate::uuid_text(&id)),
        csrf: identity::csrf_token(app.table, request).map(str::to_string),
        renewed: renewed.unwrap_or_default(),
        here,
        done,
        told,
    }
}

/// Whoever is signed in with the browser session or the API token `request`
/// carries, told as a route that only reads would tell. No page is lost for want of it: when
/// it can't be told, they are shown what someone signed out is, and what the
/// page itself holds is its route's to refuse.
async fn session(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
) -> Option<Admitted> {
    let number = app.table.site.as_ref()?.session?;
    if !holds_session(app.table, request) {
        return None;
    }
    let route = RoutePlan {
        method: HttpMethod::Get,
        socket: false,
        authentication: Authentication::Required,
        ..app.table.routes.get(number as usize)?.clone()
    };
    let told = crate::boxed(|| identity::authenticate(app, executor, ctx, request, &route)).await;
    told.ok()
        .filter(|admitted| admitted.browser || admitted.caller.key.starts_with("user "))
}

fn holds_session(table: &RouteTable, request: &Request) -> bool {
    let plan = table.identity.as_ref();
    if request.header("authorization").is_some() {
        return plan.is_some_and(|plan| plan.api_tokens);
    }
    plan.and_then(|plan| plan.cookie.as_deref())
        .is_some_and(|cookie| !identity::cookie_values(request, cookie).is_empty())
}

/// Whether `request` presses a button that is on every page.
pub(super) fn is_press(request: &Request, table: &RouteTable) -> bool {
    request.path == PRESSED
        && request.method == "POST"
        && table.site.as_ref().is_some_and(|site| {
            let mut links = site.links();
            links.any(|link| link.press.is_some())
        })
}

/// What a button on every page says it is: `header.sign_out`.
pub(super) fn pressed_as(link: &PageLink) -> &str {
    let key = link.words.key.as_str();
    key.strip_prefix("site.").unwrap_or(key)
}

/// A button on every page, pressed: its route is called as any caller calls
/// it, and whoever pressed it is taken where it `goes_to:`. When the route
/// refuses, a page says why.
pub(super) async fn press(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
) -> Response {
    let sent = form(request);
    let given = |name: &str| {
        let found = sent.iter().find(|(held, _)| held == name);
        found.map(|(_, value)| value.as_str())
    };
    let link = app.table.site.as_ref().and_then(|site| {
        let mut links = site.links();
        links.find(|link| link.press.is_some() && given(PRESS) == Some(pressed_as(link)))
    });
    let mut api = String::new();
    let answered = if request.too_large || request.body.len() > BODY_LIMIT {
        runtime_failure(REQUEST_TOO_LARGE, request_id, None)
    } else if !identity::sent_from_here(request, ctx.started().auth()) {
        runtime_failure(ELSEWHERE, request_id, None)
    } else if let Some((link, number)) = link.and_then(|link| Some((link, link.press?))) {
        let route = app.table.routes.get(number as usize);
        if let Some(held) = route.and_then(|route| app.table.apis.get(route.api as usize)) {
            api.clone_from(&held.name);
        }
        let calling = Calling {
            address: &[],
            number,
            row: &[],
            body: None,
            key: given(KEY),
            csrf: given(CSRF),
            late: false,
        };
        match called_with_kept(app, executor, ctx, request, request_id, &calling).await {
            Ok((answered, cookies)) if answered.status < 400 => {
                let mut response = redirect(link.to.clone());
                let set = answered.headers.into_iter();
                response.headers.extend(
                    set.filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
                        .chain(cookies),
                );
                response.fault = answered.fault;
                return response;
            }
            Ok((answered, _)) => answered,
            Err(refused) => *refused,
        }
    } else {
        runtime_failure(INVALID_REQUEST, request_id, None)
    };
    let locales = executor.plan().locales;
    let locale = locale(locales, request);
    let sites = Sites {
        around: around(app, executor, ctx, request, request_id, locale).await,
        ..Sites::default()
    };
    let json = serde_json::from_slice(&answered.body).ok();
    let body = message(&why(app, &api, json.as_ref(), locale, locales));
    finish(
        app.table,
        "Press",
        answered,
        &body,
        locale,
        Cache::Never,
        &sites,
    )
}

/// What each link of the header and then of the footer says in place of its
/// own words; `None` for one that counts nothing, when there are none, and
/// when its route refuses: no page is lost for want of a number.
async fn counted(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    locale: u32,
) -> Vec<Option<String>> {
    let Some(site) = &app.table.site else {
        return Vec::new();
    };
    let plan = &site.locales;
    let reader = Reader { app, locale, plan };
    let mut out = Vec::new();
    // Two links may count what one route answers.
    let mut answers: Vec<(u32, Option<Value>)> = Vec::new();
    for link in site.links() {
        let Some(count) = &link.count else {
            out.push(None);
            continue;
        };
        if !answers.iter().any(|(route, _)| *route == count.route) {
            let mut answer = None;
            if let Reads::With(given) = reads(app.table, &[], count.route, request)
                && let Some((call, found)) = call(app, &[], count.route, request, &given)
            {
                let answered =
                    crate::boxed(|| limited_request(app, executor, ctx, &call, request_id, found))
                        .await;
                answer = (answered.status == 200)
                    .then(|| serde_json::from_slice(&answered.body).ok())
                    .flatten()
                    .and_then(|json: serde_json::Value| {
                        app.codecs
                            .read(count.output, &json, &Path::default(), &mut Vec::new())
                    });
            }
            answers.push((count.route, answer));
        }
        let answer = answers.iter().find(|(route, _)| *route == count.route);
        out.push(
            answer
                .and_then(|(_, answer)| answer.as_ref())
                .filter(|answer| matches!(field(answer, &count.shows), Some(Value::Int(many)) if *many > 0))
                .and_then(|answer| reader.said(&count.words, answer)),
        );
    }
    out
}
