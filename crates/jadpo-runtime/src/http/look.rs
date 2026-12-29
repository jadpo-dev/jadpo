//! How a drawn page looks (area 22, "How pages look"; chunk PG6c): its
//! styles, which are sent inside the page, and its typeface, which the app
//! itself serves, so nobody who opens a page is known to a font service.
//!
//! The typeface is Hanken Grotesk, `fonts/webfonts/HankenGrotesk[wght].woff2`
//! of <https://github.com/marcologous/hanken-grotesk> at eff37d18, unchanged.
//! Its licence, `font/OFL.txt`, goes wherever Jadpo's source does, and is
//! named inside the font itself.

use std::sync::LazyLock;

use super::{Request, Response};

/// How every page looks. It is sent inside the page, since a file of its own
/// would cost a first visit another trip to the server, and it is all in one
/// CSS layer, so any rule outside it wins.
pub(super) const LOOK: &str = include_str!("look.css");

/// Nothing runs and nothing loads from elsewhere: a page is its HTML, its
/// typeface and its look, with the app's `theme` when it has one. Each is
/// named by its hash, so that no other style is let in. A form is sent to
/// this site, and on to `sites`, those its buttons leave for. A page with a
/// script has more ([`super::script`]).
pub(super) fn policy(theme: Option<&str>, sites: &[String]) -> String {
    static OWN: LazyLock<String> = LazyLock::new(|| hash(LOOK));
    let theme = theme.map_or_else(String::new, |theme| format!(" {}", hash(theme)));
    let sites: String = sites.iter().map(|site| format!(" {site}")).collect();
    format!(
        "default-src 'none'; style-src {}{theme}; font-src 'self'; img-src 'self'; form-action 'self'{sites}; base-uri 'none'; frame-ancestors 'none'",
        *OWN
    )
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
        assert!(LOOK.contains(&format!("url({FONT_PATH})")));
    }

    #[test]
    fn an_apps_css_is_told_the_names_the_look_has() {
        let light = LOOK.split_once("@media").map_or(LOOK, |(light, _)| light);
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
                LOOK.contains(&format!(".{class}")) || *class == "left",
                "{class}"
            );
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
