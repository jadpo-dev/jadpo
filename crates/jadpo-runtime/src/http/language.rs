//! Picking the language pages are read in (area 22, "Choosing a language"):
//! the list at the foot of each, and what the browser keeps of the choice.
//! Until something is picked, it is the one the browser asks for.

use std::borrow::Cow;

use jadpo_std::email::escape_html;
use jadpo_std::http::RouteTable;
use jadpo_std::pages::PageSite;

use super::magic_links::{cookie_value, locale_named, site_path};
use super::pages::{ELSEWHERE, form, redirect, tag};
use super::{App, BODY_LIMIT, INVALID_REQUEST, REQUEST_TOO_LARGE, Request, Response};
use super::{identity, runtime_failure};
use crate::ctx::Ctx;

/// Where a choice is sent.
const PICKED: &str = "/_jadpo/language";
/// `__Host-` has browsers take it from this site alone.
const COOKIE: &str = "__Host-jadpo_language";
/// A year, in seconds.
const KEPT: u32 = 31_536_000;

const TO: &str = "to";
const BACK: &str = "back";

/// The languages `request` asks for: the one that was picked, ahead of those
/// the browser says.
pub(super) fn wanted(request: &Request) -> Option<Cow<'_, str>> {
    let asked = request.header("accept-language");
    let picked = cookie_value(request, COOKIE).filter(|tag| locale_named(tag).is_some());
    let Some(picked) = picked else {
        return asked.map(Cow::Borrowed);
    };
    Some(match asked {
        Some(asked) => Cow::Owned(format!("{picked}, {asked}")),
        None => Cow::Borrowed(picked),
    })
}

/// The list, for the foot of the page at `here`; empty when there is only
/// one language.
pub(super) fn list(site: &PageSite, called: &str, locale: u32, here: &str) -> String {
    if site.languages.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "<form method=\"post\" action=\"{PICKED}\" class=\"languages\" aria-label=\"{called}\"><input type=\"hidden\" name=\"{BACK}\" value=\"{}\">",
        escape_html(here)
    );
    for (each, name) in &site.languages {
        let (tag, name) = (tag(*each), escape_html(name));
        let now = match *each == locale {
            true => " aria-current=\"true\"",
            false => "",
        };
        out.push_str(&format!(
            "<button type=\"submit\" name=\"{TO}\" value=\"{tag}\" lang=\"{tag}\"{now}>{name}</button>"
        ));
    }
    out + "</form>"
}

/// Whether `request` picks a language.
pub(super) fn is_pick(request: &Request, table: &RouteTable) -> bool {
    request.path == PICKED
        && request.method == "POST"
        && table
            .site
            .as_ref()
            .is_some_and(|site| !site.languages.is_empty())
}

/// A language, picked: the browser keeps it, and shows the same page in it.
pub(super) fn pick(app: &App<'_>, ctx: &Ctx<'_>, request: &Request, request_id: &str) -> Response {
    if request.too_large || request.body.len() > BODY_LIMIT {
        return runtime_failure(REQUEST_TOO_LARGE, request_id, None);
    }
    if !identity::sent_from_here(request, ctx.started().auth()) {
        return runtime_failure(ELSEWHERE, request_id, None);
    }
    let sent = form(request);
    let given = |name: &str| {
        let found = sent.iter().find(|(held, _)| held == name);
        found.map(|(_, value)| value.as_str())
    };
    let languages = app.table.site.iter().flat_map(|site| &site.languages);
    let picked = given(TO).and_then(|to| {
        languages
            .map(|(each, _)| tag(*each))
            .find(|held| *held == to)
    });
    let Some(picked) = picked else {
        return runtime_failure(INVALID_REQUEST, request_id, None);
    };
    let back = given(BACK).filter(|path| site_path(path)).unwrap_or("/");
    let mut response = redirect(back.to_string());
    response.headers.push((
        "set-cookie".to_string(),
        format!("{COOKIE}={picked}; Path=/; Max-Age={KEPT}; HttpOnly; Secure; SameSite=Lax"),
    ));
    response
}
