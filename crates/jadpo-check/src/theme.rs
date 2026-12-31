//! An application's own look (area 22, "How pages look"; chunk PG6c):
//! `application { theme: }`, with `brand:`, the one colour its pages'
//! shades are worked out from, and the colours and sizes of its own that
//! `app.css` may use by name (`app_css`).

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_std::pages::{LOOK_COLOURS, LOOK_SIZES, NEWEST_LOOK};
use jadpo_syntax::ast::{self, AstNode};

use crate::connections::whole;
use crate::emails::{application, literal_text};
use crate::tree::{self, name_text, node_span};

/// What `theme:` holds.
pub const KEYS: [&str; 5] = ["look", "brand", "colours", "sizes", "motion"];

/// What `motion:` moves, and how each may.
pub const MOTION: [(&str, &[Motion]); 3] = [
    ("pages", &[Motion::Fade]),
    ("lists", &[Motion::Fade, Motion::Rise]),
    ("sections", &[Motion::Fade, Motion::Rise]),
];

/// How something Jadpo draws moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// `Motion.fade`: it appears.
    Fade,
    /// `Motion.rise`: it appears as it comes up into place.
    Rise,
}

impl Motion {
    fn written(self) -> &'static str {
        match self {
            Motion::Fade => "Motion.fade",
            Motion::Rise => "Motion.rise",
        }
    }
}

/// The largest of an app's own sizes, in pixels.
const LARGEST: u32 = 4000;

/// `theme:` as read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Theme {
    /// `look:`, which of Jadpo's looks its pages have.
    pub look: Option<u32>,
    /// `brand:`, its red, green and blue.
    pub brand: Option<[u8; 3]>,
    /// `colours:`, each by its name in CSS, on a light page and a dark one.
    pub colours: Vec<(String, [u8; 3], [u8; 3])>,
    /// `sizes:`, each by its name in CSS, in pixels.
    pub sizes: Vec<(String, u32)>,
    /// `motion:`, how one page gives way to the next, how what a list holds
    /// arrives, and how the sections of a page of words do.
    pub pages: Option<Motion>,
    pub lists: Option<Motion>,
    pub sections: Option<Motion>,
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
                invalid("`theme:` gives nothing", node_span(&path, member.syntax()), "no `brand:`")
                    .reason("`theme:` holds `brand:`, the colour Jadpo works out your pages' other shades from, the app's own `colours:` and `sizes:`, `motion:`, what moves, and `look:`, which of Jadpo's looks to keep.")
                    .next("Write `theme: { brand: \"#0b7a63\" }` with your brand's colour, or remove `theme:` to keep Jadpo's green"),
            );
        }
        for (setting, entry) in settings {
            match name_text(&setting).unwrap_or_default().as_str() {
                "look" => out.look = out.look(&path, &entry),
                "brand" => out.brand = out.colour(&path, "brand", &entry),
                "colours" => out.colours(&path, &entry),
                "sizes" => out.sizes(&path, &entry),
                "motion" => out.motion(&path, &entry),
                name => out.unknown(&path, name, &setting, "theme", &KEYS),
            }
        }
    }
    out
}

impl Theme {
    fn unknown(&mut self, path: &str, name: &str, key: &ast::Name, of: &str, keys: &[&str]) {
        let next = match nearest(name, keys.iter().copied()) {
            Some(meant) => format!("Write `{meant}:`"),
            None => format!("Remove `{name}:`"),
        };
        let all: Vec<String> = keys.iter().map(|key| format!("`{key}:`")).collect();
        self.problems.push(
            invalid(
                format!("`{name}` isn't something `{of}:` has"),
                node_span(path, key.syntax()),
                "not a setting",
            )
            .reason(format!("`{of}:` holds {}.", all.join(", ")))
            .next(next),
        );
    }

    fn look(&mut self, path: &str, entry: &ast::Member) -> Option<u32> {
        let look = whole(entry).filter(|look| *look <= NEWEST_LOOK);
        if look.is_none() {
            let label = match NEWEST_LOOK {
                1 => "not 1".to_string(),
                newest => format!("not a whole number from 1 to {newest}"),
            };
            self.problems.push(
                invalid("Jadpo has no such look", value_span(path, entry), &label)
                    .reason("Each of Jadpo's looks has a number. An app keeps the one it names, so upgrading Jadpo never changes how its pages look.")
                    .next(format!("Write `look: {NEWEST_LOOK}`, the newest this version of Jadpo has")),
            );
        }
        look
    }

    fn colour(&mut self, path: &str, key: &str, entry: &ast::Member) -> Option<[u8; 3]> {
        let span = value_span(path, entry);
        let written = entry.value().as_ref().and_then(literal_text);
        let read = written.as_deref().and_then(colour);
        if read.is_none() {
            self.problems.push(
                invalid(format!("`{key}:` isn't a colour"), span, "not `#` and six digits")
                    .reason("A colour is written as `#` and six hexadecimal digits, two each for red, green and blue, as a design tool shows it.")
                    .next(match written.as_deref().and_then(longer) {
                        Some(long) => format!("Write `{key}: \"{long}\"`"),
                        None => format!("Write the colour like `{key}: \"#0b7a63\"`"),
                    }),
            );
        }
        read
    }

    /// The app's own name `key` gives, as CSS has it, when nothing else has
    /// that name.
    fn named(&mut self, path: &str, key: &ast::Name) -> Option<String> {
        let name = name_text(key)?.replace('_', "-");
        let jadpos = LOOK_COLOURS.iter().any(|(held, _)| *held == name)
            || LOOK_SIZES.iter().any(|(held, _)| *held == name);
        let twice = self.colours.iter().any(|(held, ..)| *held == name)
            || self.sizes.iter().any(|(held, _)| *held == name);
        if jadpos || twice {
            let whose = if jadpos {
                "one of Jadpo's own"
            } else {
                "in `theme:` already"
            };
            self.problems.push(
                invalid(
                    format!("The name `{name}` is {whose}"),
                    node_span(path, key.syntax()),
                    "a name that is taken",
                )
                .reason(format!(
                    "`app.css` uses every colour and size by its name, `var(--{name})`, so each name means one thing."
                ))
                .next("Give it another name, for what it is used for, such as `sale`"),
            );
            return None;
        }
        Some(name)
    }

    fn colours(&mut self, path: &str, entry: &ast::Member) {
        for (key, shades) in tree::members(entry.block()) {
            let Some(name) = self.named(path, &key) else {
                continue;
            };
            let (mut light, mut dark) = (None, None);
            let members = tree::members(shades.block());
            let given: Vec<String> = members
                .iter()
                .filter_map(|(key, _)| name_text(key))
                .collect();
            if let Some(lacks) = ["light", "dark"]
                .iter()
                .find(|key| !given.iter().any(|given| given == *key))
            {
                self.problems.push(
                    invalid(
                        format!("`{name}` has no `{lacks}:` colour"),
                        node_span(path, shades.syntax()),
                        &format!("no `{lacks}:`"),
                    )
                    .reason("Pages are light or dark as the reader's device asks, and one colour is seldom readable on both.")
                    .next("Write `{ light: \"#b3261e\", dark: \"#ff9a9a\" }` with the two shades"),
                );
            }
            for (key, shade) in members {
                match name_text(&key).unwrap_or_default().as_str() {
                    "light" => light = self.colour(path, "light", &shade),
                    "dark" => dark = self.colour(path, "dark", &shade),
                    other => self.unknown(path, other, &key, &name, &["light", "dark"]),
                }
            }
            if let (Some(light), Some(dark)) = (light, dark) {
                self.colours.push((name, light, dark));
            }
        }
    }

    /// `motion: { pages: Motion.fade lists: Motion.rise }`.
    fn motion(&mut self, path: &str, entry: &ast::Member) {
        for (key, member) in tree::members(entry.block()) {
            let name = name_text(&key).unwrap_or_default();
            let Some((_, may)) = MOTION.iter().find(|(held, _)| *held == name) else {
                self.unknown(path, &name, &key, "motion", &MOTION.map(|(held, _)| held));
                continue;
            };
            let written = member.value().map(|value| tree::written(value.syntax()));
            let motion = may
                .iter()
                .find(|motion| written.as_deref() == Some(motion.written()));
            let Some(motion) = motion.copied() else {
                let all: Vec<String> = may
                    .iter()
                    .map(|motion| format!("`{}`", motion.written()))
                    .collect();
                self.problems.push(
                    invalid(
                        format!("`{name}:` doesn't say how they move"),
                        value_span(path, &member),
                        &format!("not {}", all.join(" or ")),
                    )
                    .reason("Someone who asks their device for less motion never sees any of it, whatever this says.")
                    .next(format!("Write `{name}: {}`, or remove it so that they don't move", may[0].written())),
                );
                continue;
            };
            match name.as_str() {
                "pages" => self.pages = Some(motion),
                "lists" => self.lists = Some(motion),
                _ => self.sections = Some(motion),
            }
        }
    }

    fn sizes(&mut self, path: &str, entry: &ast::Member) {
        for (key, size) in tree::members(entry.block()) {
            let Some(name) = self.named(path, &key) else {
                continue;
            };
            match whole(&size).filter(|size| *size <= LARGEST) {
                Some(size) => self.sizes.push((name, size)),
                None => self.problems.push(
                    invalid(
                        format!("`{name}` isn't a size"),
                        value_span(path, &size),
                        &format!("not a whole number from 1 to {LARGEST}"),
                    )
                    .reason("A size is a whole number of pixels, at the browser's usual text size. It grows with the text when a reader makes that larger.")
                    .next(format!("Write a whole number, such as `{}: 320`", name.replace('-', "_"))),
                ),
            }
        }
    }
}

fn value_span(path: &str, entry: &ast::Member) -> Span {
    entry.value().map_or_else(
        || node_span(path, entry.syntax()),
        |value| node_span(path, value.syntax()),
    )
}

/// `#c8324f` as its red, green and blue.
pub(crate) fn colour(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let part = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

/// What was meant by `c8324f`, or by CSS's short `#c35`.
pub(crate) fn longer(text: &str) -> Option<String> {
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
