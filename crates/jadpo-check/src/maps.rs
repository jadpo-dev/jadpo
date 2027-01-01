//! The map service an app names for its pages (area 22, "Your own map
//! service"; chunk PG15): `application { maps: }`, with the address of its
//! style, every other site that style loads from, and who made the maps.
//!
//! All of it goes into the policy a browser holds a page to and into the
//! page's HTML, so an address is taken only when it is made of nothing but
//! the characters an address needs: nothing that ends a directive, a tag or
//! an attribute is among them.

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{self, AstNode, Expr};

use crate::case::is_lower_snake;
use crate::emails::{application, literal_text};
use crate::tree::{self, name_text, node_span};

/// What `maps:` holds.
pub const KEYS: [&str; 4] = ["light", "dark", "sites", "credit"];

/// The member that nests its words, in `shared/translations/`.
pub const MAPS: &str = "maps";

const STYLE: &str = "https://maps.example.com/styles/light";

/// `maps:` as read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Maps {
    /// `None` while anything of it is wrong.
    pub service: Option<Service>,
    /// What each link of `credit:` is called, for its words.
    pub credits: Vec<String>,
    /// Where it is written.
    pub at: Option<Span>,
    pub problems: Vec<Diagnostic>,
}

/// A map service an app names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Service {
    /// The style of its maps on a light page and a dark one.
    pub light: String,
    pub dark: String,
    /// Every site a map is fetched from, each once, in the order given.
    pub sites: Vec<String>,
    /// Who made the maps: each link's name, and where it leads.
    pub credit: Vec<(String, String)>,
}

/// The key of the words of the link `name` of `credit:`.
pub fn credit_key(name: &str) -> String {
    format!("{MAPS}.credit.{name}")
}

/// Whether the app names a map service, which needs words.
pub fn has_maps(db: &dyn Db, project: Project) -> bool {
    application(db, project)
        .iter()
        .any(|(_, key, _)| name_text(key).as_deref() == Some(MAPS))
}

/// `application { maps: }`.
#[salsa::tracked(returns(ref))]
pub fn maps(db: &dyn Db, project: Project) -> Maps {
    let sections = application(db, project);
    // One given twice is the sections' own problem.
    let given = sections
        .iter()
        .find(|(_, key, _)| name_text(key).as_deref() == Some(MAPS));
    let Some((path, key, member)) = given else {
        return Maps::default();
    };
    let mut reader = Reader {
        path,
        out: Vec::new(),
    };
    let at = node_span(path, key.syntax());
    let (service, credits) = reader.service(member, at.clone());
    Maps {
        service: service.filter(|_| reader.out.is_empty()),
        credits,
        at: Some(at),
        problems: reader.out,
    }
}

/// The site `address` is on, `https://` and its host, when it is a whole
/// address a browser's policy can name.
fn site(address: &str) -> Option<&str> {
    const SCHEME: &str = "https://";
    let rest = address.strip_prefix(SCHEME)?;
    let host = rest.find(['/', '?']).unwrap_or(rest.len());
    let (host, after) = rest.split_at(host);
    let (name, port) = match host.split_once(':') {
        Some((name, port)) => (name, Some(port)),
        None => (host, None),
    };
    let part = |part: &str| {
        !part.is_empty()
            && !part.starts_with('-')
            && !part.ends_with('-')
            && part
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    };
    let named = name.contains('.') && name.split('.').all(part);
    let port = port.is_none_or(|port| {
        port.bytes().all(|byte| byte.is_ascii_digit())
            && !port.starts_with('0')
            && port.parse::<u16>().is_ok()
    });
    let plain = after
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"/?&=%+:@~._-".contains(&byte));
    (named && port && plain).then(|| &address[..SCHEME.len() + host.len()])
}

struct Reader<'r> {
    path: &'r str,
    out: Vec<Diagnostic>,
}

impl Reader<'_> {
    fn report(
        &mut self,
        title: impl Into<String>,
        (span, label): (Span, &str),
        reason: impl Into<String>,
        next: impl Into<String>,
    ) {
        self.out.push(
            Diagnostic::new(&rule::PAGE_MAPS_INVALID, title)
                .at(span, label.to_string())
                .reason(reason)
                .next(next),
        );
    }

    fn service(&mut self, member: &ast::Member, at: Span) -> (Option<Service>, Vec<String>) {
        let (mut light, mut dark) = (None, None);
        let (mut sites, mut credit) = (Vec::new(), Vec::new());
        let mut given: Vec<&str> = Vec::new();
        for (key, entry) in tree::members(member.block()) {
            let name = name_text(&key).unwrap_or_default();
            let span = node_span(self.path, key.syntax());
            let Some(known) = KEYS.into_iter().find(|known| *known == name) else {
                self.unknown(&name, span);
                continue;
            };
            if given.contains(&known) {
                self.report(
                    format!("`{known}:` is given twice"),
                    (span, "given again"),
                    "The app's maps come from one service.",
                    format!("Remove one `{known}:`"),
                );
                continue;
            }
            given.push(known);
            match known {
                "light" => light = self.style(known, &entry),
                "dark" => dark = self.style(known, &entry),
                "sites" => sites = self.sites(&entry, span),
                _ => credit = self.credit(&entry, span),
            }
        }
        for (needs, why, next) in [
            (
                "light",
                "A map is drawn from a style, a file at an address the map service gives you. `light:` is the one for a light page, and for a dark one too without `dark:`.",
                format!("Add `light: \"{STYLE}\"` with the address of the service's style"),
            ),
            (
                "credit",
                "Whoever makes a map asks for their name on it, and a page says who that is under each map.",
                "Add `credit: { <name>: \"https://<their site>\" }`, and its words under `maps:` in `shared/translations/`".to_string(),
            ),
        ] {
            if !given.contains(&needs) {
                self.report(
                    format!("`maps:` has no `{needs}:`"),
                    (at.clone(), &format!("no `{needs}:`")),
                    why,
                    next,
                );
            }
        }
        let credits = credit.iter().map(|(name, _)| name.clone()).collect();
        let credit = credit
            .into_iter()
            .filter_map(|(name, address)| Some((name, address?)))
            .collect();
        let Some(light) = light else {
            return (None, credits);
        };
        let dark = dark.unwrap_or_else(|| light.clone());
        let mut every: Vec<String> = Vec::new();
        for held in [&light, &dark].into_iter().chain(&sites) {
            let held = site(held).unwrap_or_default();
            if !every.iter().any(|known| known == held) {
                every.push(held.to_string());
            }
        }
        let service = Service {
            light,
            dark,
            sites: every,
            credit,
        };
        (Some(service), credits)
    }

    fn unknown(&mut self, name: &str, span: Span) {
        let all: Vec<String> = KEYS.iter().map(|key| format!("`{key}:`")).collect();
        self.report(
            format!("`{name}` isn't something `maps:` has"),
            (span, "not a setting"),
            format!("`maps:` holds {}.", crate::and_list(&all)),
            match nearest(name, KEYS) {
                Some(meant) => format!("Write `{meant}:`"),
                None => format!("Remove `{name}:`"),
            },
        );
    }

    /// `light: "https://maps.example.com/styles/light"`.
    fn style(&mut self, name: &str, entry: &ast::Member) -> Option<String> {
        let found = entry.value().as_ref().and_then(literal_text);
        let found = found.filter(|address| site(address).is_some());
        if found.is_none() {
            self.report(
                format!("`{name}:` isn't an address a map can come from"),
                (self.value(entry), "not a whole `https://` address"),
                "It is part of what the page sends each visitor, so it is written in the source: `https://`, the service's own host in lower case, and a path of letters, digits and `/?&=%+:@~._-`.",
                format!("Write `{name}: \"{STYLE}\"` with the address of the service's style"),
            );
        }
        found
    }

    /// `sites: ["https://tiles.example.com"]`.
    fn sites(&mut self, entry: &ast::Member, key: Span) -> Vec<String> {
        const REASON: &str = "A page lets a map fetch only from the sites named here and its styles' own. Each is `https://` and a host, with nothing after it and no `*`.";
        let written: Vec<Expr> = match entry.value() {
            Some(Expr::ListExpr(list)) => list.exprs().collect(),
            _ => Vec::new(),
        };
        if written.is_empty() {
            self.report(
                "`sites:` names no site",
                (key, "not a list of sites"),
                REASON,
                "Write `sites: [\"https://tiles.example.com\"]`, or remove it when the style loads everything from its own site",
            );
        }
        let mut out = Vec::new();
        for value in &written {
            let text = literal_text(value).unwrap_or_default();
            let named = site(&text);
            if named == Some(text.as_str()) {
                out.push(text);
                continue;
            }
            let next = match named {
                Some(named) => format!("Write `\"{named}\"`"),
                None => "Write it like `\"https://tiles.example.com\"`".to_string(),
            };
            self.report(
                "`sites:` holds something that isn't a site",
                (
                    node_span(self.path, value.syntax()),
                    "not `https://` and a host alone",
                ),
                REASON,
                next,
            );
        }
        out
    }

    /// `credit: { maker: "https://maps.example.com" }`: each link, which has
    /// its words even when its address isn't one.
    fn credit(&mut self, entry: &ast::Member, key: Span) -> Vec<(String, Option<String>)> {
        const REASON: &str = "`credit:` holds a link for each maker, as the links of `site:` are written. What each says is under `maps:` in `shared/translations/`.";
        let members = tree::members(entry.block());
        if members.is_empty() {
            self.report(
                "`credit:` names nobody",
                (key, "no links"),
                REASON,
                "Write `credit: { maker: \"https://maps.example.com\" }`",
            );
        }
        let mut out: Vec<(String, Option<String>)> = Vec::new();
        for (key, entry) in members {
            let name = name_text(&key).unwrap_or_default();
            if !is_lower_snake(&name) || out.iter().any(|(held, _)| *held == name) {
                self.report(
                    format!("`{name}` can't be another link of `credit:`"),
                    (
                        node_span(self.path, key.syntax()),
                        "not a name of its own in snake_case",
                    ),
                    "Each link has its own name, which its words are kept under.",
                    "Give it a name of its own, such as `maker`",
                );
                continue;
            }
            let address = entry.value().as_ref().and_then(literal_text);
            let address = address.filter(|address| site(address).is_some());
            if address.is_none() {
                self.report(
                    format!("`{name}:` isn't the address of whoever made the maps"),
                    (self.value(&entry), "not a whole `https://` address"),
                    REASON,
                    format!("Write `{name}: \"https://maps.example.com\"` with their page"),
                );
            }
            out.push((name, address));
        }
        out
    }

    fn value(&self, entry: &ast::Member) -> Span {
        entry.value().map_or_else(
            || node_span(self.path, entry.syntax()),
            |value| node_span(self.path, value.syntax()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::site;

    #[test]
    fn an_address_is_on_a_site_a_policy_can_name() {
        for (address, on) in [
            ("https://maps.example.com", "https://maps.example.com"),
            ("https://maps.example.com/", "https://maps.example.com"),
            (
                "https://maps.example.com:8443/styles/light.json?key=a-B_1",
                "https://maps.example.com:8443",
            ),
            ("https://a.example?key=1", "https://a.example"),
        ] {
            assert_eq!(site(address), Some(on), "{address}");
        }
    }

    /// Nothing that could end a directive, a tag or an attribute, name more
    /// than one site, or be read as another host than it looks.
    #[test]
    fn nothing_else_is() {
        for address in [
            "",
            "https://",
            "http://maps.example.com",
            "HTTPS://maps.example.com",
            "//maps.example.com",
            "maps.example.com",
            "https:/maps.example.com",
            "data:text/html,hi",
            "javascript:alert(1)",
            "https://*",
            "https://*.example.com",
            "https://maps.example.com; script-src *",
            "https://maps.example.com;script-src",
            "https://maps.example.com/a;script-src",
            "https://maps.example.com/a, default-src",
            "https://maps.example.com https://other.example",
            "https://maps.example.com/\u{a0}x",
            "https://maps.example.com/\nx",
            "https://maps.example.com/\r\nset-cookie:a",
            "https://maps.example.com/\"><script>",
            "https://maps.example.com/\'unsafe-inline\'",
            "https://maps.example.com/<b>",
            "https://maps.example.com/a#b",
            "https://maps.example.com/{z}/{x}",
            "https://maps.example.com\\@other.example",
            "https://someone@maps.example.com",
            "https://someone:secret@maps.example.com",
            "https://maps.example.com:",
            "https://maps.example.com:0",
            "https://maps.example.com:99999",
            "https://maps.example.com:*",
            "https://maps.example.com:80:80",
            "https://maps..example.com",
            "https://.example.com",
            "https://maps.example.com.",
            "https://-maps.example.com",
            "https://MAPS.example.com",
            "https://m\u{430}ps.example.com",
            "https://localhost",
            "https://[::1]",
            "https://maps.example.com%2eother.example",
        ] {
            assert_eq!(site(address), None, "{address}");
        }
    }
}
