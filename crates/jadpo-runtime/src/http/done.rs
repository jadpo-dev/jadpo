//! What a button says once it has worked, such as "Added to your basket", on
//! whichever page comes next (area 22, "Saying that it worked"). A press is
//! answered with a redirect, so a cookie says which button it was.
//!
//! It holds the button's name and none of its words: whoever writes one of
//! their own is told something the app says anyway.

use super::forms::Reader;
use super::pages::{button_at, translated};
use super::{Request, Response};
use jadpo_std::pages::PageButton;

/// `__Host-` has browsers take it from this site alone. A page's script can
/// read it, to let go of it once the page has said so.
const COOKIE: &str = "__Host-jadpo_done";

/// How long the next page may take to arrive, in seconds.
const SECONDS: u32 = 30;

fn cookie(value: &str, seconds: u32) -> (String, String) {
    (
        "set-cookie".to_string(),
        format!("{COOKIE}={value}; Path=/; Max-Age={seconds}; Secure; SameSite=Lax"),
    )
}

/// Has the page after `response` say that `button` worked, when it has words
/// for that.
pub(super) fn tell(response: &mut Response, page: &str, stage: &str, button: &PageButton) {
    if button.done.is_some() {
        let which = format!("{page}.{stage}.{}", button.name);
        response.headers.push(cookie(&which, SECONDS));
    }
}

/// What the button whose press led to `request` says.
pub(super) fn said(reader: Reader<'_>, request: &Request) -> Option<String> {
    says(reader, super::magic_links::cookie_value(request, COOKIE)?)
}

/// What the button whose press `response` answers says, for an app, which is
/// told there and then and keeps nothing.
pub(super) fn now(reader: Option<Reader<'_>>, response: &mut Response) -> Option<String> {
    let at = response.headers.iter().position(|(name, value)| {
        name == "set-cookie"
            && value
                .split_once('=')
                .is_some_and(|(held, _)| held == COOKIE)
    })?;
    let (_, held) = response.headers.remove(at);
    let (_, which) = held.split_once('=')?;
    says(reader?, which.split(';').next()?)
}

fn says(reader: Reader<'_>, which: &str) -> Option<String> {
    let mut parts = which.splitn(3, '.');
    let (page, stage, name) = (parts.next()?, parts.next()?, parts.next()?);
    let mut pages = reader.app.table.pages.iter();
    let page = pages.find(|held| held.name == page)?;
    let words = button_at(page, stage, name)?.done.as_ref()?;
    translated(words, &[], reader.locale, reader.plan).ok()
}

/// Lets go of the cookie, once a page that says it was opened. A script that
/// asked for the page does that itself: it may yet open the page anew.
pub(super) fn over(request: &Request) -> Option<(String, String)> {
    let by_script = request.header("sec-fetch-dest") == Some("empty");
    (!by_script).then(|| cookie("", 0))
}
