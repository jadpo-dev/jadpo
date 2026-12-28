//! Leaving a page for another site (area 22, "Leaving for another site";
//! chunk PG11), such as one that takes payments. The address comes from
//! what a route answered, so it could name anywhere: a page only ever sends
//! someone to the one site its journey names, by a setting, and only over
//! HTTPS.

use jadpo_std::http::RouteTable;
use jadpo_std::pages::{PageButton, PageLeave};
use jadpo_value::Value;
use jadpo_value::json::Path;

use super::pages::field;
use super::signed::origin_of;
use super::{App, Response};
use crate::{Ctx, Fault, FaultKind};

/// Where a button leads, once its route has answered.
pub(super) enum Leaving {
    /// To this address, on the site the page names.
    To(String),
    /// Nowhere: the answer holds no address, such as for an order paid
    /// already, which its page says.
    Stay,
    /// The answer isn't one the page may follow, or can't be read.
    Refused(Box<Fault>),
}

/// Where `leave` leads, from what route `route` answered with.
pub(super) fn leaving(
    app: &App<'_>,
    ctx: &Ctx<'_>,
    leave: &PageLeave,
    route: u32,
    answered: &Response,
) -> Leaving {
    let address = (|| {
        let output = app.table.routes.get(route as usize)?.output?;
        let json = serde_json::from_slice(&answered.body).ok()?;
        let answer = app
            .codecs
            .read(output, &json, &Path::default(), &mut Vec::new())?;
        match field(&answer, &leave.field)? {
            Value::Text(address) => Some(Some(address.to_string())),
            Value::None => Some(None),
            _ => None,
        }
    })();
    let refused = |why: String| {
        Leaving::Refused(Box::new(Fault {
            kind: FaultKind::Provider(why),
            frames: Vec::new(),
        }))
    };
    let PageLeave {
        field: name,
        setting,
        ..
    } = leave;
    let address = match address {
        Some(Some(address)) => address,
        Some(None) => return Leaving::Stay,
        None => return refused(format!("`{name}` holds no address the page can read")),
    };
    let Some(site) = site(ctx, leave) else {
        return refused(format!("`config.{setting}` isn't an https:// address"));
    };
    if !is_on(&address, &site) {
        return refused(format!(
            "`{name}` isn't an address on the site `config.{setting}` names"
        ));
    }
    Leaving::To(address)
}

/// The origin `leave` may lead to; `None` when its setting names none a
/// page may send people to.
fn site(ctx: &Ctx<'_>, leave: &PageLeave) -> Option<String> {
    let Some(Value::Text(setting)) = ctx.setting(leave.only) else {
        return None;
    };
    // Only a program with the test parts in it, `jadpo dev`'s or a test's,
    // sends anyone to a stand-in on this machine: never a deployable.
    allowed(setting, cfg!(feature = "testing"))
}

/// The origin of `address` when people may be sent there: over HTTPS, or
/// `local` and on this machine.
fn allowed(address: &str, local: bool) -> Option<String> {
    let origin = origin_of(address)?;
    let (scheme, authority) = origin.split_once("://")?;
    let plain = !authority.is_empty()
        && authority
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-:[]".contains(&byte));
    let host = match authority.strip_prefix('[') {
        Some(rest) => rest.split_once(']')?.0,
        None => authority.split(':').next()?,
    };
    let here = matches!(host, "localhost" | "127.0.0.1" | "::1");
    (plain && (scheme == "https" || (local && scheme == "http" && here))).then_some(origin)
}

/// Whether `address` is on `site`, an origin, however a browser reads it:
/// one that holds a space, a control character or a backslash, which
/// browsers drop or turn into a slash, is on none.
fn is_on(address: &str, site: &str) -> bool {
    address
        .bytes()
        .all(|byte| byte.is_ascii_graphic() && byte != b'\\')
        && origin_of(address).as_deref() == Some(site)
}

/// The sites `buttons` leave for, each once: what the page they are drawn
/// on may send a form on to.
pub(super) fn sites<'b>(
    ctx: &Ctx<'_>,
    buttons: impl Iterator<Item = &'b PageButton>,
) -> Vec<String> {
    let mut sites: Vec<String> = Vec::new();
    for site in buttons
        .filter_map(|button| button.leaves_for.as_ref())
        .filter_map(|leave| site(ctx, leave))
    {
        if !sites.contains(&site) {
            sites.push(site);
        }
    }
    sites
}

/// Lets the page `response` holds send a form on to `sites`: a browser
/// holds the redirect a form leads to by the page's `form-action`, as it
/// does the form's own address.
pub(super) fn let_leave(table: &RouteTable, response: &mut Response, sites: &[String]) {
    if sites.is_empty() {
        return;
    }
    let policy = super::look::policy(table.theme.as_deref(), sites);
    for (_, value) in response
        .headers
        .iter_mut()
        .filter(|(name, _)| name == "content-security-policy")
    {
        value.clone_from(&policy);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_is_https_or_a_stand_in_on_this_machine() {
        let named = |address: &str, local| allowed(address, local);
        assert_eq!(
            named("https://Pay.example/v1", false).as_deref(),
            Some("https://pay.example")
        );
        assert_eq!(
            named("https://pay.example:8443", false).as_deref(),
            Some("https://pay.example:8443")
        );
        assert_eq!(named("http://pay.example", true), None);
        for here in [
            "http://127.0.0.1:3720",
            "http://localhost:3720",
            "http://[::1]:3720",
        ] {
            assert_eq!(named(here, true).as_deref(), Some(here));
            assert_eq!(named(here, false), None);
        }
        assert_eq!(named("http://localhost.example", true), None);
        // Nothing that would end the header it is written in.
        assert_eq!(named("https://pay.example;script-src *", false), None);
        assert_eq!(named("https://", false), None);
    }

    #[test]
    fn an_address_is_on_the_site_only_when_every_browser_goes_there() {
        let site = "https://pay.example";
        for address in [
            "https://pay.example/pay/1?a=b#c",
            "https://pay.example",
            "https://PAY.example:443/pay",
        ] {
            assert!(is_on(address, site), "{address}");
        }
        for address in [
            "http://pay.example/pay",
            "https://pay.example.evil.example/pay",
            "https://sub.pay.example/pay",
            "https://pay.example:8443/pay",
            "https://pay.example@evil.example/pay",
            "https://evil.example\\@pay.example/pay",
            "https://pay.example\t/pay",
            " https://pay.example/pay",
            "https://pay.exam\u{440}le/pay",
            "//pay.example/pay",
            "/pay",
            "javascript://pay.example/%0aalert(1)",
        ] {
            assert!(!is_on(address, site), "{address}");
        }
    }
}
