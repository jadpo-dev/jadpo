//! An application's own look (area 22, "Your brand colour"; chunk PG6c):
//! `application { theme: { brand: "#c8324f" } }`, the one colour its pages'
//! shades are worked out from.

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::AstNode;

use crate::emails::{application, literal_text};
use crate::tree::{self, name_text, node_span};

/// What `theme:` holds.
pub const KEYS: [&str; 1] = ["brand"];

/// `theme:` as read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Theme {
    /// `brand:`, its red, green and blue.
    pub brand: Option<[u8; 3]>,
    pub problems: Vec<Diagnostic>,
}

fn invalid(title: impl Into<String>, span: Span, label: &str) -> Diagnostic {
    Diagnostic::new(&rule::THEME_SETTINGS_INVALID, title).at(span, label.to_string())
}

/// `application { theme: }`.
#[salsa::tracked(returns(ref))]
pub fn theme(db: &dyn Db, project: Project) -> Theme {
    let mut out = Theme::default();
    for (path, key, member) in application(db, project) {
        if name_text(&key).as_deref() != Some("theme") {
            continue;
        }
        let settings = tree::members(member.block());
        if settings.is_empty() {
            out.problems.push(
                invalid("`theme:` gives no colour", node_span(&path, member.syntax()), "no `brand:`")
                    .reason("`theme:` holds `brand:`, the colour Jadpo works out your pages' other shades from.")
                    .next("Write `theme: { brand: \"#0b7a63\" }` with your brand's colour, or remove `theme:` to keep Jadpo's green"),
            );
        }
        for (setting, entry) in settings {
            let name = name_text(&setting).unwrap_or_default();
            if name != "brand" {
                let next = match nearest(&name, KEYS) {
                    Some(meant) => format!("Write `{meant}:`"),
                    None => format!("Remove `{name}:`"),
                };
                out.problems.push(
                    invalid(format!("`{name}` isn't something `theme:` has"), node_span(&path, setting.syntax()), "not a setting")
                        .reason("`theme:` holds `brand:`, one colour; Jadpo works out every other shade from it.")
                        .next(next),
                );
                continue;
            }
            let span = entry.value().map_or_else(
                || node_span(&path, entry.syntax()),
                |value| node_span(&path, value.syntax()),
            );
            let written = entry.value().as_ref().and_then(literal_text);
            match written.as_deref().and_then(colour) {
                Some(brand) => out.brand = Some(brand),
                None => out.problems.push(
                    invalid("`brand:` isn't a colour", span, "not `#` and six digits")
                        .reason("A colour is written as `#` and six hexadecimal digits, two each for red, green and blue, as a design tool shows it.")
                        .next(match written.as_deref().and_then(longer) {
                            Some(long) => format!("Write `brand: \"{long}\"`"),
                            None => "Write the colour like `brand: \"#0b7a63\"`".to_string(),
                        }),
                ),
            }
        }
    }
    out
}

/// `#c8324f` as its red, green and blue.
fn colour(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let part = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

/// What was meant by `c8324f`, or by CSS's short `#c35`.
fn longer(text: &str) -> Option<String> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    let long = match digits.len() {
        3 => format!(
            "#{}",
            digits.chars().flat_map(|c| [c, c]).collect::<String>()
        ),
        _ => format!("#{digits}"),
    };
    colour(&long).map(|_| long)
}
