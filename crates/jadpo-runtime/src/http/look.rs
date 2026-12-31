//! How a drawn page looks (area 22, "How pages look"; chunk PG6c): its
//! styles, which are sent inside the page, and its typeface, which the app
//! itself serves, so nobody who opens a page is known to a font service.
//!
//! The typeface is Hanken Grotesk, `fonts/webfonts/HankenGrotesk[wght].woff2`
//! of <https://github.com/marcologous/hanken-grotesk> at eff37d18, unchanged.
//! Its licence, `font/OFL.txt`, goes wherever Jadpo's source does, and is
//! named inside the font itself.

use std::sync::LazyLock;

use jadpo_std::http::RouteTable;

use super::{Request, Response};
use crate::Ctx;

/// How a page looks: each look there has been, the first first. One is sent
/// inside the page, since a file of its own would cost a first visit another
/// trip to the server, and it is all in one CSS layer, so any rule outside it
/// wins.
///
/// An app keeps the look it names, so once a release has one, what changes
/// how pages look goes in a new file here, with
/// [`jadpo_std::pages::NEWEST_LOOK`] one more. A new part of a page, and
/// whatever puts right something nobody could read or use, goes in every one.
const LOOKS: [&str; 1] = [include_str!("look.css")];

/// The one `table`'s pages have.
pub(super) fn look(table: &RouteTable) -> &'static str {
    LOOKS.get(chosen(table)).copied().unwrap_or(LOOKS[0])
}

/// Its place among [`LOOKS`].
fn chosen(table: &RouteTable) -> usize {
    table.look.map_or(0, |look| look.saturating_sub(1) as usize)
}

/// Nothing runs and nothing loads from elsewhere: a page is its HTML, its
/// typeface and `table`'s look, with the app's theme when it has one. Each is
/// named by its hash, so that no other style is let in. A form is sent to
/// this site, and on to those of `sites` its buttons leave for. A page with a
/// script has more ([`super::script`]).
pub(super) fn policy(table: &RouteTable, sites: &Sites) -> String {
    static OWN: LazyLock<[String; LOOKS.len()]> = LazyLock::new(|| LOOKS.map(hash));
    let own = OWN.get(chosen(table)).or_else(|| OWN.first());
    let own = own.map_or("", String::as_str);
    let theme = table
        .theme
        .as_deref()
        .map_or_else(String::new, |theme| format!(" {}", hash(theme)));
    let all =
        |sites: &[String]| -> String { sites.iter().map(|site| format!(" {site}")).collect() };
    let (forms, photos) = (all(&sites.forms), all(&sites.photos));
    format!(
        "default-src 'none'; style-src {own}{theme}; font-src 'self'; img-src 'self'{photos}; form-action 'self'{forms}; base-uri 'none'; frame-ancestors 'none'"
    )
}

/// The other sites a page's browser may reach, and what is on every
/// page.
#[derive(Default)]
pub(super) struct Sites {
    /// Those its buttons leave for.
    pub forms: Vec<String>,
    /// Those its pictures come from: the app's own stores of files that
    /// have addresses of their own.
    pub photos: Vec<String>,
    /// Where the app says it is, for an address a page gives to whoever
    /// isn't reading it in a browser.
    pub origin: Option<String>,
    /// What is on every page, as [`super::counts::around`] gives it.
    pub around: super::counts::Around,
    /// The id of what the page is sent, for a report its browser may send
    /// (chunk PG16).
    pub sent: Option<String>,
}

impl Sites {
    /// Those of a page none of whose buttons leave. Every store is let in,
    /// not only those of the pictures shown: a page that brings itself up
    /// to date is held to the policy it was opened with.
    pub fn new(ctx: &Ctx<'_>, table: &RouteTable) -> Sites {
        let host = ctx.host();
        let mut photos: Vec<String> = Vec::new();
        for store in &table.files {
            let site = host
                .capability(store)
                .and_then(|held| held.direct(store)?.site());
            photos.extend(site.filter(|site| !photos.contains(site)));
        }
        Sites {
            forms: Vec::new(),
            photos,
            origin: ctx.started().address().map(str::to_string),
            around: super::counts::Around::default(),
            sent: super::reports::sent(ctx),
        }
    }
}

pub(super) fn hash(style: &str) -> String {
    let hash = jadpo_value::hash::sha256(style.as_bytes());
    format!("'sha256-{}'", jadpo_value::encoding::to_base64(&hash))
}

/// The typeface. Only a program that draws pages names it, so any other's
/// binary holds none of its 62 KB.
pub const FONT: &[u8] = include_bytes!("font/HankenGrotesk.woff2");

/// Where it is served: the start of its SHA-256 is in its name, so a browser
/// can keep it for good.
pub(super) const FONT_PATH: &str = "/_jadpo/hanken-grotesk-170db667.woff2";

/// The answer to `request` when it is for `font`, the program's typeface.
pub(super) fn font(request: &Request, font: Option<&'static [u8]>) -> Option<Response> {
    let font = font.filter(|_| {
        request.path == FONT_PATH && matches!(request.method.as_str(), "GET" | "HEAD")
    })?;
    Some(Response {
        status: 200,
        headers: [
            ("content-type", "font/woff2"),
            ("cache-control", "public, max-age=31536000, immutable"),
            ("x-content-type-options", "nosniff"),
        ]
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .to_vec(),
        body: font.to_vec(),
        ..Response::default()
    })
}

#[cfg(test)]
mod tests {
    use jadpo_std::pages::{LOOK_CLASSES, LOOK_COLOURS};

    use super::*;

    #[test]
    fn the_typeface_is_named_by_its_own_hash() {
        let hash: String = jadpo_value::hash::sha256(FONT)
            .iter()
            .take(4)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(FONT_PATH, format!("/_jadpo/hanken-grotesk-{hash}.woff2"));
        for look in LOOKS {
            assert!(look.contains(&format!("url({FONT_PATH})")));
        }
    }

    #[test]
    fn an_app_has_the_look_it_names_and_the_first_when_it_names_none() {
        assert_eq!(LOOKS.len(), jadpo_std::pages::NEWEST_LOOK as usize);
        assert_eq!(look(&RouteTable::default()), LOOKS[0]);
        for (at, held) in (1..).zip(LOOKS) {
            let table = RouteTable {
                look: Some(at),
                ..RouteTable::default()
            };
            assert_eq!(look(&table), held);
            let policy = policy(&table, &Sites::default());
            assert!(policy.contains(&hash(held)), "{policy}");
        }
    }

    #[test]
    fn an_apps_css_is_told_the_names_every_look_has() {
        for look in LOOKS {
            has_every_name(look);
        }
    }

    fn has_every_name(look: &str) {
        let light = look.split_once("@media").map_or(look, |(light, _)| light);
        for (name, [red, green, blue]) in LOOK_COLOURS {
            let long = format!("--{name}:#{red:02x}{green:02x}{blue:02x}");
            let short = format!("--{name}:#{:x}{:x}{:x};", red & 15, green & 15, blue & 15);
            assert!(light.contains(&long) || light.contains(&short), "{name}");
        }
        for class in LOOK_CLASSES
            .iter()
            .filter(|class| **class != "page-sign-in")
        {
            assert!(
                look.contains(&format!(".{class}")) || *class == "left",
                "{class}"
            );
        }
        // And the other way about, so that a new part of a page can be
        // styled from the day it is drawn. `.aside` only moves a link into
        // the menu on a phone.
        let rules = look.split('}').filter_map(|rule| rule.rsplit_once('{'));
        for (selectors, _) in rules {
            let after_a_dot = selectors.split('.').skip(1);
            for class in
                after_a_dot.filter(|rest| rest.starts_with(|c: char| c.is_ascii_lowercase()))
            {
                let end = class
                    .find(|c: char| !c.is_ascii_lowercase() && c != '-')
                    .unwrap_or(class.len());
                let class = &class[..end];
                assert!(LOOK_CLASSES.contains(&class) || class == "aside", "{class}");
            }
        }
    }

    #[test]
    fn only_a_program_with_pages_serves_it() {
        let get = |method: &str, path: &str| Request {
            method: method.into(),
            path: path.into(),
            ..Request::default()
        };
        let served = font(&get("GET", FONT_PATH), Some(FONT)).expect("served");
        assert_eq!(served.status, 200);
        assert_eq!(served.body, FONT);
        assert!(font(&get("GET", FONT_PATH), None).is_none());
        assert!(font(&get("POST", FONT_PATH), Some(FONT)).is_none());
        assert!(font(&get("GET", "/_jadpo/other.woff2"), Some(FONT)).is_none());
    }
}
