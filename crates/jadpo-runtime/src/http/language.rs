//! Picking the language pages are read in (area 22, "Choosing a language"):
//! the list at the foot of each, and what the browser keeps of the choice.
//! Until something is picked, it is the one the browser asks for.

use std::borrow::Cow;

use jadpo_std::http::RouteTable;

use super::frame::Languages;
use super::html::{Esc, put};
use super::magic_links::{cookie_value, locale_named, site_path};
use super::pages::{ELSEWHERE, form, redirect, tag};
use super::{App, BODY_LIMIT, INVALID_REQUEST, REQUEST_TOO_LARGE, Request, Response};
use super::{identity, runtime_failure};
use crate::ctx::Ctx;

/// Where a choice is sent.
pub(super) const PICKED: &str = "/_jadpo/language";
/// `__Host-` has browsers take it from this site alone.
const COOKIE: &str = "__Host-jadpo_language";
/// A year, in seconds.
const KEPT: u32 = 31_536_000;

pub(super) const TO: &str = "to";
pub(super) const BACK: &str = "back";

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

/// The list, for the foot of the page at `here`.
pub(super) fn list(out: &mut String, held: &Languages<'_>, here: &str) {
    put!(out, "<form method=\"post\" action=\"", PICKED);
    put!(
        out,
        "\" class=\"languages\" aria-label=\"",
        Esc(&held.called)
    );
    put!(out, "\"><input type=\"hidden\" name=\"", BACK);
    put!(out, "\" value=\"", Esc(here), "\">");
    for (tag, name, now) in &held.all {
        put!(out, "<button type=\"submit\" name=\"", TO, "\" value=\"");
        put!(out, *tag, "\" lang=\"", *tag, "\"");
        if *now {
            out.push_str(" aria-current=\"true\"");
        }
        put!(out, ">", Esc(*name), "</button>");
    }
    out.push_str("</form>");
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
