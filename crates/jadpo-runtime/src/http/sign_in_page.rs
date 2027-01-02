//! Signing in from a page (area 22, "Signing in from a page"; chunk PG6b).
//! A page or a form that needs someone signed in sends them here, and this
//! brings them back. It needs no script: what is typed is posted to the page,
//! which calls the routes sign-in generates as an app's own page would, so
//! every limit and check is theirs.

use std::sync::Arc;

use jadpo_std::LocalePlan;
use jadpo_std::email::escape_html;
use jadpo_std::http::{RouteTable, site_path};
use jadpo_std::pages::{AppLinks, SIGN_IN, SignInPage};
use serde_json::{Value as Json, json};

use super::data;
use super::forms::{BUTTONS, Reader, call, hidden};
use super::look::Sites;
use super::pages::{
    Body, Cache, ELSEWHERE, alert, finish, form as sent_form, locale, message, why,
};
use super::parts::{Asked, Kind, Question};
use super::{
    App, BODY_LIMIT, INVALID_REQUEST, REQUEST_TOO_LARGE, ROUTE_NOT_FOUND, Request, Response,
    identity, limited_request, percent_decode, percent_encode, runtime_failure,
};
use crate::{Ctx, Executor};

/// What the page is called.
pub(super) const NAME: &str = "SignIn";

/// Where to go once signed in.
const RETURN_TO: &str = "return_to";
const ADDRESS: &str = "address";
const CODE: &str = "code";
const TOKEN: &str = "token";
/// The provider pressed, by its place.
const WITH: &str = "with";
/// Why a provider's sign-in came back with nobody signed in.
const ERROR: &str = "error";

/// The codes a provider's callback gives (area 8, "Providers"). An address
/// can say anything, so no other is shown.
const ERRORS: [&str; 5] = [
    jadpo_std::http::PROVIDER_FAILED,
    "sign_in_refused",
    "user_disabled",
    "authentication_unavailable",
    "authentication_misconfigured",
];

/// What a page answers in place of `refused`, its route's 401: a redirect
/// here.
pub(super) fn instead(
    app: &App<'_>,
    locales: Option<&LocalePlan>,
    request: &Request,
    refused: &Response,
) -> Option<Response> {
    app.table.sign_in.as_ref()?;
    if refused.status != 401 {
        return None;
    }
    let (query, error) = without_error(request.query.as_deref().unwrap_or_default());
    let mut back = super::pages::own_path(&request.path);
    if !query.is_empty() {
        back = format!("{back}?{query}");
    }
    // An app opens it itself.
    if by_app(request) {
        return Some(data::sign_in(refused, &for_app(app.table, &back)?));
    }
    // The session's cookie is `SameSite=Strict`, so a browser leaves it out
    // when a link on another site, or a provider, opens the page. Opened
    // again from here, the page is sent it.
    if request
        .header("sec-fetch-site")
        .is_some_and(|from| from == "cross-site" || from == "same-site")
    {
        let mut again = back;
        if let Some(error) = error {
            again.push(if again.contains('?') { '&' } else { '?' });
            again.push_str(&format!("{ERROR}={error}"));
        }
        // Chrome shows a page of its own in place of an error with nothing
        // in it, and never opens this one again, so there is a link too.
        let locale = locale(locales, request);
        let on = locales
            .and_then(|plan| Reader { app, locale, plan }.own("page_continue", &[]))
            .unwrap_or_else(|| again.clone());
        let mut response = finish(
            app.table,
            NAME,
            Response {
                status: 401,
                code: refused.code.clone(),
                ..Response::default()
            },
            &leading(&again, &on),
            locale,
            Cache::Never,
            &Sites::default(),
        );
        let more = [
            ("refresh", format!("0;url={again}")),
            ("vary", "sec-fetch-site".to_string()),
        ];
        let more = more.map(|(name, value)| (name.to_string(), value));
        response.headers.extend(more);
        return Some(response);
    }
    let to = address(&back, error);
    let headers = [
        ("cache-control", "no-store".to_string()),
        ("referrer-policy", "same-origin".to_string()),
        ("location", to),
    ];
    Some(Response {
        status: 303,
        headers: headers
            .map(|(name, value)| (name.to_string(), value))
            .into(),
        ..Response::default()
    })
}

fn by_app(request: &Request) -> bool {
    data::asked(request).is_ok_and(|asks| asks.is_some())
}

/// Where an app signs someone in, and is then taken `back`; none when nothing
/// gives it a token to keep.
pub(super) fn for_app(table: &RouteTable, back: &str) -> Option<String> {
    table.sign_in.as_ref()?.email.as_ref()?.redeem?;
    Some(address(back, None))
}

/// Where to sign in, and then be taken `back`.
fn address(back: &str, error: Option<&str>) -> String {
    let mut to = format!("/{SIGN_IN}");
    if site_path(back) {
        to.push_str(&format!("?{RETURN_TO}={}", percent_encode(back)));
    }
    if let Some(error) = error {
        to.push(if to.contains('?') { '&' } else { '?' });
        to.push_str(&format!("{ERROR}={error}"));
    }
    to
}

/// A page that only leads to `address`, for a browser that doesn't go there
/// by itself.
fn leading(address: &str, words: &str) -> Body {
    let words = escape_html(words);
    Body {
        about: String::new(),
        card: None,
        main: String::new(),
        data: None,
        above: String::new(),
        inside: format!(
            "<p><a class=\"link\" href=\"{}\">{words}</a></p>",
            escape_html(address)
        ),
        title: words,
    }
}

/// `query` without what a provider's callback added, and that.
fn without_error(query: &str) -> (String, Option<&'static str>) {
    let mut error = None;
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            let said = pair
                .strip_prefix(ERROR)
                .and_then(|rest| rest.strip_prefix('='))
                .and_then(|code| ERRORS.iter().find(|known| **known == code));
            error = said.copied().or(error);
            said.is_none() && !pair.is_empty()
        })
        .collect();
    (kept.join("&"), error)
}

pub(super) async fn answer(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    link: bool,
) -> Response {
    let locales = executor.plan().locales;
    let locale = locale(locales, request);
    let (Some(plan), Some(page)) = (locales, app.table.sign_in.as_ref()) else {
        return runtime_failure(ROUTE_NOT_FOUND, request_id, None);
    };
    let path = match &page.email {
        Some(email) if link => email.link.join("/"),
        _ => SIGN_IN.to_string(),
    };
    let method = if request.method == "POST" {
        "POST"
    } else {
        "GET"
    };
    let label = format!("{method} /{path}");
    let to_app = by_app(request);
    if to_app && (link || for_app(app.table, "/").is_none()) {
        return runtime_failure(ROUTE_NOT_FOUND, request_id, None);
    }
    let at = At {
        app,
        page,
        reader: Reader { app, locale, plan },
        link,
        to_app,
        phone: phone(app.table, ctx, request),
        request_id,
    };
    let (response, body) = if request.method == "POST" {
        match crate::boxed(|| at.sent(executor, ctx, request)).await {
            Sent::Done(mut response) => {
                response.route = Some(Arc::from(label));
                return *response;
            }
            Sent::Draw(drawn) => *drawn,
        }
    } else {
        (
            Response {
                status: 200,
                ..Response::default()
            },
            at.opened(request),
        )
    };
    let body = body.unwrap_or_else(|| message("This page can't be shown."));
    let sites = Sites {
        around: super::counts::around(app, executor, ctx, request, request_id, locale).await,
        ..Sites::default()
    };
    let mut response = finish(
        app.table,
        NAME,
        response,
        &body,
        locale,
        Cache::Never,
        &sites,
    );
    response.route = Some(Arc::from(label));
    response
}

enum Sent {
    /// Someone is on their way.
    Done(Box<Response>),
    /// A page to draw, with the status and headers given.
    Draw(Box<(Response, Option<Body>)>),
}

struct At<'a> {
    app: &'a App<'a>,
    page: &'a SignInPage,
    reader: Reader<'a>,
    link: bool,
    /// Whether an app asks, which is given a token and no cookie.
    to_app: bool,
    phone: Option<Phone<'a>>,
    request_id: &'a str,
}

/// An Android phone's browser, on a site whose links open in an app.
struct Phone<'a> {
    links: &'a AppLinks,
    /// Where the site is, as `https` and a host.
    site: (&'static str, String),
}

/// The phone `request` comes from, if it is one that may have the app.
fn phone<'a>(table: &'a RouteTable, ctx: &Ctx<'_>, request: &Request) -> Option<Phone<'a>> {
    let links = table.android.as_ref()?;
    request
        .header("user-agent")
        .filter(|agent| agent.contains("Android"))?;
    let started = ctx.started();
    let host = request.header("host");
    let (scheme, host) = match started.address().and_then(|own| own.split_once("://")) {
        Some(("https", host)) => ("https", host),
        Some((_, host)) => ("http", host),
        None => ("https", host?),
    };
    Some(Phone {
        links,
        site: (scheme, host.trim_end_matches('/').to_string()),
    })
}

impl Phone<'_> {
    /// What opens `back` in the app, for a page the app has. A browser often
    /// keeps where another site sends it, such as back from paying, and opens
    /// the app only for what someone presses. With no app on the phone, this
    /// opens the store.
    fn opens(&self, back: &str) -> Option<String> {
        let (scheme, host) = &self.site;
        let back = back.split('#').next().unwrap_or_default();
        self.links.opens(back).then(|| {
            format!(
                "intent://{host}{back}#Intent;scheme={scheme};package={};end",
                self.links.application_id
            )
        })
    }
}

impl At<'_> {
    fn opened(&self, request: &Request) -> Option<Body> {
        let query = request.query.as_deref().unwrap_or_default();
        let field = |name: &str| {
            query
                .split('&')
                .filter_map(|pair| pair.split_once('='))
                .find(|(sent, _)| *sent == name)
                .and_then(|(_, value)| percent_decode(value, true))
        };
        if self.link {
            return self.of_link(&field(TOKEN).unwrap_or_default(), None);
        }
        let error = field(ERROR)
            .filter(|code| ERRORS.contains(&code.as_str()))
            .map(|code| self.why(&json!({ "error": { "code": code } })));
        let back = field(RETURN_TO).unwrap_or_default();
        self.ask(&back, "", error.as_deref(), None)
    }

    async fn sent(&self, executor: &dyn Executor, ctx: &mut Ctx<'_>, request: &Request) -> Sent {
        let refused = |failure: (u16, &str, &str)| {
            let refused = runtime_failure(failure, self.request_id, None);
            let body = message(&self.why(&read(&refused)));
            Sent::Draw(Box::new((refused, Some(body))))
        };
        if request.too_large || request.body.len() > BODY_LIMIT {
            return refused(REQUEST_TOO_LARGE);
        }
        if !identity::sent_from_here(request, ctx.started().auth()) {
            return refused(ELSEWHERE);
        }
        let form = sent_form(request);
        let field = |name: &str| {
            form.iter()
                .find(|(sent, _)| sent == name)
                .map(|(_, value)| value.trim())
        };
        let back = field(RETURN_TO)
            .filter(|path| site_path(path))
            .unwrap_or("/");
        if self.to_app && (field(TOKEN).is_some() || field(WITH).is_some()) {
            return refused(INVALID_REQUEST);
        }
        if let Some(token) = field(TOKEN) {
            let Some(email) = &self.page.email else {
                return refused(INVALID_REQUEST);
            };
            let sent = json!({ TOKEN: token });
            let answered = self.ran(executor, ctx, request, email.confirm, &sent).await;
            if answered.status < 400 {
                return Sent::Done(Box::new(signed_in(answered)));
            }
            let body = self.of_link(token, Some(&self.why(&read(&answered))));
            return Sent::Draw(Box::new((answered, body)));
        }
        if let Some(at) = field(WITH) {
            let provider = at
                .parse()
                .ok()
                .and_then(|at: usize| self.page.providers.get(at));
            let Some((name, start)) = provider else {
                return refused(INVALID_REQUEST);
            };
            let sent = json!({ RETURN_TO: back });
            let mut answered = self.ran(executor, ctx, request, *start, &sent).await;
            let read = read(&answered);
            let Some(address) = read
                .get("address")
                .and_then(Json::as_str)
                .filter(|_| answered.status < 400)
            else {
                let body = self.ask(back, "", Some(&self.why(&read)), None);
                return Sent::Draw(Box::new((answered, body)));
            };
            // The page's policy lets a form lead only to this site, so the
            // browser is sent on from an answer to it, not by a redirect.
            answered
                .headers
                .push(("refresh".to_string(), format!("0;url={address}")));
            let body = self
                .reader
                .own("page_sign_in_with", &[("provider", name)])
                .map(|with| leading(address, &with));
            return Sent::Draw(Box::new((answered, body)));
        }
        let (Some(email), Some(address)) = (&self.page.email, field(ADDRESS)) else {
            // Back to give another address, or nothing was sent.
            let body = self.ask(back, "", None, None);
            return Sent::Draw(Box::new((ok(), body)));
        };
        if let Some(code) = field(CODE) {
            let sent = json!({ ADDRESS: address, CODE: code });
            let trades = email.redeem.filter(|_| self.to_app);
            let number = trades.unwrap_or(email.confirm);
            let answered = self.ran(executor, ctx, request, number, &sent).await;
            if answered.status < 400 && trades.is_some() {
                let read = read(&answered);
                let token = read.get(TOKEN).and_then(Json::as_str).unwrap_or_default();
                return Sent::Done(Box::new(data::signed_in(answered, token, back)));
            }
            if answered.status < 400 {
                return Sent::Done(Box::new(signed_in(answered)));
            }
            let body = self.by_code(back, address, Some(&self.why(&read(&answered))));
            return Sent::Draw(Box::new((answered, body)));
        }
        let sent = json!({ ADDRESS: address, RETURN_TO: back });
        let mut answered = self.ran(executor, ctx, request, email.ask, &sent).await;
        if answered.status < 400 {
            answered.status = 200;
            let body = self.by_code(back, address, None);
            return Sent::Draw(Box::new((answered, body)));
        }
        // Where to go back to was checked above, so what the route can't
        // read is the address.
        let body = if answered.status == 422 {
            let wrong = self.reader.own("page_sign_in_address_wrong", &[]);
            self.ask(back, address, None, wrong.as_deref())
        } else {
            self.ask(back, address, Some(&self.why(&read(&answered))), None)
        };
        Sent::Draw(Box::new((answered, body)))
    }

    /// Route `number`'s answer to `body`, asked as this browser.
    async fn ran(
        &self,
        executor: &dyn Executor,
        ctx: &mut Ctx<'_>,
        request: &Request,
        number: u32,
        body: &Json,
    ) -> Response {
        let Some((mut asked, found)) = call(self.app, &[], number, request, &[]) else {
            return runtime_failure(ROUTE_NOT_FOUND, self.request_id, None);
        };
        asked
            .headers
            .push(("content-type".to_string(), "application/json".to_string()));
        asked.body = body.to_string().into_bytes();
        crate::boxed(|| limited_request(self.app, executor, ctx, &asked, self.request_id, found))
            .await
    }

    fn why(&self, answered: &Json) -> String {
        let Reader { app, locale, plan } = self.reader;
        why(app, &self.page.api, Some(answered), locale, Some(plan))
    }

    fn own(&self, key: &str) -> Option<String> {
        self.reader
            .own(key, &[])
            .map(|words| escape_html(&words).to_string())
    }

    /// The question `name`, for an app to ask.
    fn asks(&self, name: &str, label: &str, wrong: Option<&str>, asks: Asked) -> Option<Question> {
        Some(Question {
            id: name.to_string(),
            name: name.to_string(),
            label: self.reader.own(label, &[])?,
            hint: None,
            wrong: wrong.map(str::to_string),
            low: false,
            high: false,
            asks,
            element: None,
        })
    }

    /// Every way in: each provider, then an email. An app has only the email:
    /// what a provider starts is a browser's session.
    fn ask(
        &self,
        back: &str,
        address: &str,
        refused: Option<&str>,
        wrong: Option<&str>,
    ) -> Option<Body> {
        let back = if site_path(back) { back } else { "/" };
        if self.to_app {
            let asks = self.asks(
                ADDRESS,
                "page_sign_in_address",
                wrong,
                Asked::Line {
                    kind: Kind::Email,
                    value: address.to_string(),
                },
            )?;
            let on = self.reader.own("page_sign_in_send", &[])?;
            let title = self.reader.own("page_sign_in", &[])?;
            let form = (&[(RETURN_TO, back)][..], on.as_str());
            let data = data::signing_in(&title, None, &asks, form, None);
            return Some(told(data, refused));
        }
        let mut inside = String::new();
        let opens = self.phone.as_ref().and_then(|phone| phone.opens(back));
        if let Some((to, words)) = opens.zip(self.own("page_open_app")) {
            inside.push_str(&format!(
                "{BUTTONS}<a class=\"secondary\" href=\"{}\">{words}</a></div>",
                escape_html(&to)
            ));
        }
        let back = hidden(RETURN_TO, back);
        if !self.page.providers.is_empty() {
            inside.push_str(&format!("<form method=\"post\">{back}{BUTTONS}"));
            for (at, (name, _)) in self.page.providers.iter().enumerate() {
                let with = self
                    .reader
                    .own("page_sign_in_with", &[("provider", name)])?;
                inside.push_str(&format!(
                    "<button type=\"submit\" class=\"secondary\" name=\"{WITH}\" value=\"{at}\">{}</button>",
                    escape_html(&with)
                ));
            }
            inside.push_str("</div></form>");
        }
        if self.page.email.is_some() {
            let field = Field {
                name: ADDRESS,
                label: self.own("page_sign_in_address")?,
                value: address,
                kind: "type=\"email\" autocomplete=\"email\"",
                wrong,
            };
            inside.push_str(&format!(
                "<form method=\"post\" novalidate>{back}{field}{BUTTONS}<button type=\"submit\" class=\"primary\">{}</button></div></form>",
                self.own("page_sign_in_send")?
            ));
        }
        Some(Body {
            about: String::new(),
            card: None,
            main: String::new(),
            data: None,
            above: refused.map_or_else(String::new, alert),
            title: self.own("page_sign_in")?,
            inside,
        })
    }

    /// Once an email has been asked for: the code in it.
    fn by_code(&self, back: &str, address: &str, refused: Option<&str>) -> Option<Body> {
        let to = self
            .reader
            .own("page_sign_in_sent_to", &[("address", address)])?;
        if self.to_app {
            let asks = Asked::Code {
                most: 6,
                digits: true,
                value: String::new(),
            };
            let asks = self.asks(CODE, "page_sign_in_code", None, asks)?;
            let words = |key: &str| self.reader.own(key, &[]);
            let (title, on) = (words("page_sign_in_sent")?, words("page_sign_in")?);
            let again = words("page_sign_in_again")?;
            let form = (&[(RETURN_TO, back), (ADDRESS, address)][..], on.as_str());
            let again = (&[(RETURN_TO, back)][..], again.as_str());
            let data = data::signing_in(&title, Some(&to), &asks, form, Some(again));
            return Some(told(data, refused));
        }
        let field = Field {
            name: CODE,
            label: self.own("page_sign_in_code")?,
            value: "",
            kind: "inputmode=\"numeric\" autocomplete=\"one-time-code\"",
            wrong: None,
        };
        let back = hidden(RETURN_TO, back);
        Some(Body {
            about: String::new(),
            card: None,
            main: String::new(),
            data: None,
            above: refused.map_or_else(String::new, alert),
            title: self.own("page_sign_in_sent")?,
            inside: format!(
                "<p>{}</p><form method=\"post\" novalidate>{back}{}{field}{BUTTONS}<button type=\"submit\" class=\"primary\">{}</button></div></form><form method=\"post\">{back}<button type=\"submit\" class=\"link\">{}</button></form>",
                escape_html(&to),
                hidden(ADDRESS, address),
                self.own("page_sign_in")?,
                self.own("page_sign_in_again")?
            ),
        })
    }

    /// What the email's link opens. Opening it signs no one in, since a mail
    /// scanner opens it too: pressing the button does.
    fn of_link(&self, token: &str, refused: Option<&str>) -> Option<Body> {
        let title = self.own("page_sign_in")?;
        Some(Body {
            about: String::new(),
            card: None,
            main: String::new(),
            data: None,
            above: refused.map_or_else(String::new, alert),
            inside: format!(
                "<form method=\"post\">{}{BUTTONS}<button type=\"submit\" class=\"primary\">{title}</button></div></form>",
                hidden(TOKEN, token)
            ),
            title,
        })
    }
}

/// `data`, which an app is told, and why what it sent was refused.
fn told(mut data: Json, refused: Option<&str>) -> Body {
    if let (Json::Object(page), Some(why)) = (&mut data, refused) {
        page.insert("refused".to_string(), why.into());
    }
    Body {
        data: Some(data),
        ..Body::default()
    }
}

/// One box to type in; its label is escaped already.
struct Field<'f> {
    name: &'static str,
    label: String,
    value: &'f str,
    kind: &'static str,
    wrong: Option<&'f str>,
}

impl std::fmt::Display for Field<'_> {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Field {
            name, label, kind, ..
        } = self;
        write!(
            out,
            "<div class=\"field\"><label for=\"{name}\">{label}</label>"
        )?;
        if let Some(wrong) = self.wrong {
            write!(
                out,
                "<p class=\"wrong\" id=\"{name}-wrong\">{}</p>",
                escape_html(wrong)
            )?;
        }
        write!(
            out,
            "<input id=\"{name}\" name=\"{name}\" {kind} value=\"{}\"{}></div>",
            escape_html(self.value),
            match self.wrong {
                Some(_) => format!(" aria-describedby=\"{name}-wrong\" aria-invalid=\"true\""),
                None => String::new(),
            }
        )
    }
}

fn ok() -> Response {
    Response {
        status: 200,
        ..Response::default()
    }
}

fn read(answered: &Response) -> Json {
    serde_json::from_slice(&answered.body).unwrap_or_default()
}

/// Back to where they were, with the session `answered` started.
fn signed_in(mut answered: Response) -> Response {
    let to = read(&answered)
        .get(RETURN_TO)
        .and_then(Json::as_str)
        .filter(|path| site_path(path))
        .unwrap_or("/")
        .to_string();
    answered
        .headers
        .retain(|(name, _)| name.eq_ignore_ascii_case("set-cookie"));
    answered.headers.extend([
        ("location".to_string(), to),
        ("cache-control".to_string(), "no-store".to_string()),
    ]);
    answered.status = 303;
    answered.body = Vec::new();
    answered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_callbacks_error_is_taken_from_the_address_and_nothing_else_is() {
        assert_eq!(
            without_error("a=1&error=sign_in_refused&b=2"),
            ("a=1&b=2".to_string(), Some("sign_in_refused"))
        );
        assert_eq!(
            without_error("error=anything"),
            ("error=anything".to_string(), None)
        );
        assert_eq!(without_error(""), (String::new(), None));
    }
}
