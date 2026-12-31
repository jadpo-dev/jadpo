//! An app's own CSS, `app.css` beside `app.jadpo` (area 22, "Your own CSS";
//! chunk PG6c). It is ordinary CSS, sent after Jadpo's look and winning over
//! it, and checked so that it can't drift from the app's design or quietly do
//! nothing: colours and fixed sizes go by name, and every name and class is
//! one the pages have.

use std::collections::BTreeSet;

use cssparser::{BasicParseError, ParseError, Parser, Token};
use jadpo_db::{APP_CSS, Db, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_std::pages::{LOOK_CLASSES, LOOK_COLOURS, LOOK_SIZES, page_class};

use crate::theme::{Theme, colour, longer, theme};

/// `app.css` as read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppCss {
    /// What its pages are sent, when there is one: without its comments.
    pub text: Option<String>,
    pub problems: Vec<Diagnostic>,
}

/// Properties whose words may be a colour's name. Elsewhere `red` is a name
/// of the app's own, such as an animation's.
const COLOURED: [&str; 8] = [
    "background",
    "border",
    "outline",
    "shadow",
    "fill",
    "stroke",
    "text-decoration",
    "column-rule",
];

/// Functions that make a colour out of numbers.
const MAKES_COLOUR: [&str; 11] = [
    "rgb",
    "rgba",
    "hsl",
    "hsla",
    "hwb",
    "lab",
    "lch",
    "oklab",
    "oklch",
    "color",
    "device-cmyk",
];

/// Lengths that are the same wherever they are used, in pixels.
const FIXED: [(&str, f32); 8] = [
    ("px", 1.0),
    ("rem", 16.0),
    ("pt", 4.0 / 3.0),
    ("pc", 16.0),
    ("in", 96.0),
    ("cm", 96.0 / 2.54),
    ("mm", 96.0 / 25.4),
    ("q", 96.0 / 101.6),
];

/// The width of a line, not a space: no name is needed up to here.
const LINE: f32 = 3.0;

#[salsa::tracked(returns(ref))]
pub fn app_css(db: &dyn Db, project: Project) -> AppCss {
    let Some(text) = project
        .records(db)
        .iter()
        .find(|record| record.path == APP_CSS)
        .and_then(|record| record.text.as_ref().ok())
    else {
        return AppCss::default();
    };
    // A page with a mistake in it is still a page.
    let mut journeys: Vec<&str> = Vec::new();
    for file in project.files(db) {
        let read = crate::journeys::journeys_in(db, project, *file).iter();
        journeys.extend(read.map(|read| read.name.as_str()));
        let read = crate::journeys::pages_in(db, project, *file).iter();
        journeys.extend(read.map(|read| read.name.as_str()));
    }
    let mut drawn = crate::journeys::components::classes(db, project);
    let site = crate::journeys::site(db, project).as_ref();
    if let Some(drawn) = &mut drawn
        && site.is_some_and(|site| site.links().any(|link| link.icon.is_some()))
    {
        drawn.push("icon".to_string());
    }
    let (shares, _) = crate::journeys::components::moves(db, project);
    check(text, theme(db, project), &journeys, drawn, shares)
}

/// `drawn` is the classes of the app's own components, or `None` when one of
/// them has a mistake, which may be what hides its classes; `shares` is
/// whether one of them gives the CSS `--share`.
fn check(
    text: &str,
    theme: &Theme,
    journeys: &[&str],
    drawn: Option<Vec<String>>,
    shares: bool,
) -> AppCss {
    let whole = drawn.is_some();
    let classes = LOOK_CLASSES
        .iter()
        .map(|name| name.to_string())
        .chain(journeys.iter().map(|name| page_class(name)))
        .chain(drawn.into_iter().flatten())
        .collect();
    let mut colours: Vec<(String, [u8; 3])> = LOOK_COLOURS
        .iter()
        .map(|(name, shade)| (name.to_string(), *shade))
        .collect();
    colours.extend(
        theme
            .colours
            .iter()
            .map(|(name, light, _)| (name.clone(), *light)),
    );
    let mut sizes: Vec<(String, u32)> = LOOK_SIZES
        .iter()
        .map(|(name, size)| (name.to_string(), *size))
        .collect();
    sizes.extend(theme.sizes.iter().cloned());
    let mut reader = Reader {
        text,
        colours,
        sizes,
        classes,
        whole,
        declared: (shares || !whole)
            .then(|| "share".to_string())
            .into_iter()
            .collect(),
        used: Vec::new(),
        problems: Vec::new(),
    };
    if journeys.is_empty() {
        reader
            .invalid(
                (0, text.len().min(1)),
                "The app has no page for `app.css` to style",
                "no page uses it",
            )
            .why("`app.css` styles the pages Jadpo draws, and this app describes none.")
            .then("Remove `app.css`, or add a journey");
    }
    // Every problem is kept by the reader; the parser stops only at blocks
    // nested deeper than anyone writes.
    let mut input = Parser::new(text);
    if reader.rules(&mut input, Holds::Rules).is_err() {
        let at = input.position().byte_index();
        reader
            .invalid(
                (at.saturating_sub(1), at),
                "The blocks here are nested too deeply to read",
                "too deep",
            )
            .why("The rest of the file would go unchecked.")
            .then("Write the inner rules on their own");
    }
    reader.names();
    let kept = kept(text);
    if let Some(at) = text.to_ascii_lowercase().find("</style") {
        reader.invalid((at, at + 7), "`app.css` can't hold `</style`", "ends the styles early")
            .why("The CSS is sent inside the page, where this would end it and show the rest as text.")
            .then("Remove it, or write it as `<\\/style`");
    }
    AppCss {
        text: Some(kept),
        problems: reader.problems,
    }
}

/// What a block holds: rules, or declarations with rules among them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Holds {
    Rules,
    Declarations,
    /// `from`, `50%`: declarations in a block that no selector names.
    Frames,
}

/// One token and where it is. What a function or brackets hold comes after
/// it, with `within` the function's name.
struct Piece<'i> {
    token: Token<'i>,
    at: (usize, usize),
    within: Option<String>,
}

struct Reader<'t> {
    text: &'t str,
    colours: Vec<(String, [u8; 3])>,
    sizes: Vec<(String, u32)>,
    classes: BTreeSet<String>,
    /// Whether those are all of them.
    whole: bool,
    /// Names the CSS gives itself, `--gap: ...`, and those it uses.
    declared: BTreeSet<String>,
    used: Vec<(String, (usize, usize))>,
    problems: Vec<Diagnostic>,
}

/// A problem just added, to say more of.
struct Added<'r>(&'r mut Vec<Diagnostic>);

impl Added<'_> {
    fn why(self, reason: impl Into<String>) -> Self {
        if let Some(last) = self.0.pop() {
            self.0.push(last.reason(reason.into()));
        }
        self
    }

    fn then(self, next: impl Into<String>) {
        if let Some(last) = self.0.pop() {
            self.0.push(last.next(next.into()));
        }
    }
}

fn span((start, end): (usize, usize)) -> Span {
    let offset = |at: usize| u32::try_from(at).unwrap_or(u32::MAX);
    Span::new(APP_CSS, offset(start), offset(end))
}

type Read = Result<(), ParseError<()>>;

impl<'t> Reader<'t> {
    fn invalid(&mut self, at: (usize, usize), title: impl Into<String>, label: &str) -> Added<'_> {
        self.problems.push(
            Diagnostic::new(&rule::THEME_CSS_INVALID, title.into()).at(span(at), label.to_string()),
        );
        Added(&mut self.problems)
    }

    /// The block, or the file, `input` is in.
    fn rules(&mut self, input: &mut Parser<'t>, holds: Holds) -> Read {
        let mut pieces: Vec<Piece<'t>> = Vec::new();
        loop {
            let start = input.position().byte_index();
            let Ok(token) = input.next_including_whitespace_and_comments().cloned() else {
                break;
            };
            let at = (start, input.position().byte_index());
            match token {
                Token::Comment(_) => {}
                Token::WhiteSpace(_) if pieces.is_empty() => {}
                Token::Semicolon => {
                    self.statement(&pieces, holds);
                    pieces.clear();
                }
                Token::CurlyBracketBlock => {
                    let inner = self.prelude(&pieces, at, holds);
                    pieces.clear();
                    input.parse_nested_block(|inside| self.rules(inside, inner))?;
                    self.closed(input, at, '}');
                }
                token => self.piece(input, token, at, None, &mut pieces)?,
            }
        }
        self.statement(&pieces, holds);
        Ok(())
    }

    /// `token` and whatever it opens.
    fn piece(
        &mut self,
        input: &mut Parser<'t>,
        token: Token<'t>,
        at: (usize, usize),
        within: Option<&str>,
        pieces: &mut Vec<Piece<'t>>,
    ) -> Read {
        let inner = match &token {
            Token::Function(name) => Some((name.to_ascii_lowercase(), ')')),
            Token::ParenthesisBlock => Some((within.unwrap_or_default().to_string(), ')')),
            Token::SquareBracketBlock => Some(("[".to_string(), ']')),
            Token::CurlyBracketBlock => Some(("{".to_string(), '}')),
            _ => None,
        };
        pieces.push(Piece {
            token,
            at,
            within: within.map(str::to_string),
        });
        let Some((name, close)) = inner else {
            return Ok(());
        };
        input.parse_nested_block(|inside| -> Read {
            loop {
                let start = inside.position().byte_index();
                let token: Result<Token<'t>, BasicParseError> =
                    inside.next_including_whitespace_and_comments().cloned();
                let Ok(token) = token else {
                    return Ok(());
                };
                let at = (start, inside.position().byte_index());
                if !matches!(token, Token::Comment(_)) {
                    self.piece(inside, token, at, Some(&name), pieces)?;
                }
            }
        })?;
        self.closed(input, at, close);
        Ok(())
    }

    /// The parser ends an open block at the end of the file; a browser does
    /// too, taking everything after it as part of it.
    fn closed(&mut self, input: &Parser<'t>, open: (usize, usize), close: char) {
        let end = input.position().byte_index();
        if !self
            .text
            .get(..end)
            .is_some_and(|read| read.ends_with(close))
        {
            self.invalid(open, format!("This is never closed with `{close}`"), "opened here")
                .why("A browser takes everything after it as part of it, so the rules below would do nothing.")
                .then(format!("Add the `{close}` where it ends"));
        }
    }

    /// What is before a `{`, and what the block then holds.
    fn prelude(&mut self, pieces: &[Piece<'t>], block: (usize, usize), holds: Holds) -> Holds {
        self.broken(pieces);
        if let Some(Piece {
            token: Token::AtKeyword(name),
            ..
        }) = pieces.first()
        {
            return match name.to_ascii_lowercase().as_str() {
                "keyframes" | "-webkit-keyframes" => Holds::Frames,
                "font-face" | "property" | "page" | "counter-style" | "view-transition" => {
                    Holds::Declarations
                }
                _ => holds,
            };
        }
        if holds == Holds::Frames {
            return Holds::Declarations;
        }
        if pieces.is_empty() {
            self.invalid(block, "A rule doesn't say what it styles", "nothing before it")
                .why("Each rule starts with a selector, such as `.primary`, for the parts of the page it styles.")
                .then("Write the selector before the `{`");
        }
        for pair in pieces.windows(2) {
            let [dot, name] = pair else { continue };
            let (Token::Delim('.'), Token::Ident(class)) = (&dot.token, &name.token) else {
                continue;
            };
            if !self.whole || self.classes.contains(class.as_ref()) {
                continue;
            }
            let next = match nearest(class, self.classes.iter().map(String::as_str)) {
                Some(meant) => format!("Write `.{meant}`"),
                None => "Use one of the classes under \"Your own CSS\" in the pages documentation, or remove the rule".to_string(),
            };
            self.invalid(
                (dot.at.0, name.at.1),
                format!("No page has the class `{class}`"),
                "nothing it would style",
            )
            .why("Jadpo draws the pages, so their classes are its own, one for each journey, `.page-<journey>`, and those of the app's own components. A rule for any other does nothing.")
            .then(next);
        }
        Holds::Declarations
    }

    /// What no browser can read, and skips without a word.
    fn broken(&mut self, pieces: &[Piece<'t>]) -> bool {
        let found = pieces.iter().find(|piece| {
            matches!(
                piece.token,
                Token::BadString(_)
                    | Token::BadUrl(_)
                    | Token::CloseParenthesis
                    | Token::CloseSquareBracket
                    | Token::CloseCurlyBracket
            )
        });
        let Some(at) = found.map(|piece| piece.at) else {
            return false;
        };
        let written = self.text.get(at.0..at.1).unwrap_or_default().to_string();
        let title = if written.starts_with(['"', '\'']) {
            "This text has no end quote".to_string()
        } else {
            format!("`{written}` isn't CSS here")
        };
        self.invalid(at, title, "can't be read")
            .why("A browser skips what it can't read without saying so.")
            .then("Correct it, or remove it");
        true
    }

    /// `name: value`, or an at-rule with no block.
    fn statement(&mut self, pieces: &[Piece<'t>], holds: Holds) {
        let (Some(first), Some(last)) = (pieces.first(), pieces.last()) else {
            return;
        };
        let whole = (first.at.0, last.at.1);
        if self.broken(pieces) {
            return;
        }
        if let Token::AtKeyword(name) = &first.token {
            if name.eq_ignore_ascii_case("import") {
                self.elsewhere(whole);
            }
            return;
        }
        let colon = pieces
            .iter()
            .find(|piece| !matches!(piece.token, Token::WhiteSpace(_)) && piece.at != first.at);
        let (Token::Ident(name), Some(Token::Colon), true) = (
            &first.token,
            colon.map(|piece| &piece.token),
            holds == Holds::Declarations,
        ) else {
            self.invalid(whole, "This isn't a rule", "can't be read")
                .why("A browser skips what it can't read without saying so. A rule is a selector and `{ }`, holding `property: value;` lines.")
                .then("Correct it, or remove it");
            return;
        };
        let property = name.to_ascii_lowercase();
        if let Some(own) = name.strip_prefix("--") {
            self.declared.insert(own.to_string());
        }
        let coloured = property.ends_with("color")
            || property.starts_with("--")
            || COLOURED.iter().any(|part| property.contains(part));
        self.value(pieces.get(1..).unwrap_or_default(), coloured);
    }

    fn value(&mut self, pieces: &[Piece<'t>], coloured: bool) {
        let mut in_var = false;
        for piece in pieces {
            let written = self.text.get(piece.at.0..piece.at.1).unwrap_or_default();
            match &piece.token {
                Token::Hash(digits) | Token::IDHash(digits) => {
                    let digits = digits.get(..6).or(digits.get(..3)).unwrap_or(digits);
                    self.raw_colour(
                        piece.at,
                        written,
                        longer(digits).as_deref().and_then(colour),
                    );
                }
                Token::Function(name) if name.eq_ignore_ascii_case("var") => in_var = true,
                Token::Function(name)
                    if MAKES_COLOUR
                        .iter()
                        .any(|makes| name.eq_ignore_ascii_case(makes)) =>
                {
                    self.raw_colour(piece.at, &format!("{written}...)"), None);
                }
                Token::Ident(name) if in_var && piece.within.as_deref() == Some("var") => {
                    in_var = false;
                    if let Some(name) = name.strip_prefix("--") {
                        self.used.push((name.to_string(), piece.at));
                    }
                }
                Token::Ident(name) if coloured => {
                    let known = cssparser::color::parse_named_color(&name.to_ascii_lowercase());
                    if let Ok((red, green, blue)) = known {
                        self.raw_colour(piece.at, written, Some([red, green, blue]));
                    }
                }
                Token::Dimension { value, unit, .. } => {
                    let size = FIXED
                        .iter()
                        .find(|(fixed, _)| unit.eq_ignore_ascii_case(fixed))
                        .map(|(_, pixels)| (value * pixels).abs());
                    if let Some(size) = size.filter(|size| *size > LINE) {
                        self.raw_size(piece.at, written, size, *value < 0.0);
                    }
                }
                Token::UnquotedUrl(address) => self.address(address, piece.at),
                Token::QuotedString(address)
                    if matches!(piece.within.as_deref(), Some("url" | "src" | "image-set")) =>
                {
                    self.address(address, piece.at);
                }
                _ => {}
            }
        }
    }

    fn raw_colour(&mut self, at: (usize, usize), written: &str, shade: Option<[u8; 3]>) {
        let near = shade.and_then(|shade| {
            self.colours
                .iter()
                .min_by_key(|(_, held)| {
                    held.iter()
                        .zip(shade)
                        .map(|(one, other)| u32::from(one.abs_diff(other)).pow(2))
                        .sum::<u32>()
                })
                .map(|(name, _)| name.clone())
        });
        let next = match near {
            Some(name) => format!(
                "Write `var(--{name})`, the closest the app has, or name this colour under `theme: {{ colours: }}` in `app.jadpo`"
            ),
            None => "Name the colour under `theme: { colours: }` in `app.jadpo`, and write `var(--<name>)`".to_string(),
        };
        self.raw(
            at,
            format!("`{written}` isn't one of the app's colours"),
            "a colour of its own",
        )
        .why(
            "A colour used by its name changes everywhere at once, and has a shade for dark pages.",
        )
        .then(next);
    }

    fn raw_size(&mut self, at: (usize, usize), written: &str, size: f32, negative: bool) {
        let near = self
            .sizes
            .iter()
            .min_by(|(_, one), (_, other)| {
                let off = |held: u32| (f64::from(held) - f64::from(size)).abs();
                off(*one).total_cmp(&off(*other))
            })
            .map(|(name, _)| name.clone())
            .unwrap_or_default();
        let near = if negative {
            format!("calc(-1 * var(--{near}))")
        } else {
            format!("var(--{near})")
        };
        self.raw(at, format!("`{written}` isn't one of the app's sizes"), "a size of its own")
            .why("Sizes used by name keep the pages' spacing even, and grow when a reader makes the text larger.")
            .then(format!(
                "Write `{near}`, the closest the app has, or name this size under `theme: {{ sizes: }}` in `app.jadpo`"
            ));
    }

    fn raw(&mut self, at: (usize, usize), title: String, label: &str) -> Added<'_> {
        self.problems
            .push(Diagnostic::new(&rule::THEME_VALUE_RAW, title).at(span(at), label.to_string()));
        Added(&mut self.problems)
    }

    fn address(&mut self, address: &str, at: (usize, usize)) {
        if !address.starts_with('/') || address.starts_with("//") {
            self.elsewhere(at);
        }
    }

    fn elsewhere(&mut self, at: (usize, usize)) {
        self.invalid(at, "`app.css` loads something from elsewhere", "not on this site")
            .why("A page loads nothing from another site, so nobody else learns who opened it, and the browser would refuse this.")
            .then("Remove it, or serve the file from one of the app's own routes and write its path, `url(/...)`");
    }

    /// Every `var(--name)` once all the names are known.
    fn names(&mut self) {
        for (name, at) in std::mem::take(&mut self.used) {
            let held = |held: &str| held == name;
            if self.colours.iter().any(|(name, _)| held(name))
                || self.sizes.iter().any(|(name, _)| held(name))
                || self.declared.contains(&name)
            {
                continue;
            }
            let all = self
                .colours
                .iter()
                .map(|(name, _)| name.as_str())
                .chain(self.sizes.iter().map(|(name, _)| name.as_str()))
                .chain(self.declared.iter().map(String::as_str));
            let next = match nearest(&name, all) {
                Some(meant) => format!("Write `var(--{meant})`"),
                None => format!(
                    "Name it under `theme: {{ colours: }}` or `theme: {{ sizes: }}` in `app.jadpo`, as `{}`",
                    name.replace('-', "_")
                ),
            };
            self.invalid(
                at,
                format!("Nothing is named `--{name}`"),
                "no such colour or size",
            )
            .why("A browser ignores a line that uses a name it doesn't have, without saying so.")
            .then(next);
        }
    }
}

/// `text` as it is sent: each comment emptied, each run of white space one
/// space.
fn kept(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    let mut quote = None;
    while let Some(letter) = letters.next() {
        match (quote, letter) {
            (Some(_), '\\') => {
                out.push(letter);
                out.extend(letters.next());
            }
            (Some(open), _) => {
                out.push(letter);
                if letter == open {
                    quote = None;
                }
            }
            (None, '"' | '\'') => {
                quote = Some(letter);
                out.push(letter);
            }
            (None, '/') if letters.peek() == Some(&'*') => {
                letters.next();
                let mut before = ' ';
                for inside in letters.by_ref() {
                    if before == '*' && inside == '/' {
                        break;
                    }
                    before = inside;
                }
                // Kept as a comment, since `a/**/b` is two words.
                if !out.ends_with([' ', ';', '{', '}']) && !out.is_empty() {
                    out.push_str("/**/");
                }
            }
            (None, letter) if letter.is_ascii_whitespace() => {
                if !out.ends_with([' ', ';', '{', '}']) && !out.is_empty() {
                    out.push(' ');
                }
            }
            (None, letter) => out.push(letter),
        }
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_and_spaces_are_left_out_and_text_is_kept() {
        assert_eq!(
            kept(
                "/* ours */\n.primary {\n  color: var(--sale); /* red */\n}\n.a/*x*/.b::before { content: \"/*  \\\" */\" }\n"
            ),
            ".primary {color: var(--sale);}.a/**/.b::before {content: \"/*  \\\" */\" }"
        );
    }

    fn problems(css: &str) -> Vec<String> {
        let theme = Theme {
            colours: vec![("sale".to_string(), [0xb3, 0x26, 0x1e], [0xff, 0x9a, 0x9a])],
            sizes: vec![("poster".to_string(), 320)],
            ..Theme::default()
        };
        check(css, &theme, &["PlaceOrder"], Some(Vec::new()), false)
            .problems
            .into_iter()
            .map(|problem| format!("{}: {}", problem.rule.id, problem.message))
            .collect()
    }

    #[test]
    fn ordinary_css_by_name_is_taken() {
        for css in [
            "",
            "/* nothing yet */",
            "@view-transition { navigation: auto; }",
            ".primary > button { background: var(--sale); }",
            ".page-place-order h1 { font-size: var(--size-48); margin: 0 auto }",
            // What isn't a colour or a fixed size is the app's to write.
            "main { max-width: 100%; width: 60ch; color: inherit; line-height: 1.4; padding: 0 5vw; z-index: 3 }",
            ".field { border: 1px solid var(--line); box-shadow: none; color: transparent }",
            ".link { color: currentColor; background: color-mix(in oklab, var(--sale) 20%, var(--page)) }",
            // A width a page changes at can't be a name in CSS.
            "@media (min-width: 40rem) { main { max-width: var(--poster) } }",
            ":root { --gap: var(--size-24) } .buttons { gap: var(--gap) }",
            ".choice { &:hover { background: var(--panel) } .price { color: var(--sale) } }",
            "@keyframes red { from { opacity: 0 } 50% { opacity: .5 } } h1 { animation: red 1s }",
            "h1::before { content: \"#f00 13px\"; background: url(/crest.svg) }",
            ".choice:has(:checked) { margin-top: calc(-1 * var(--size-8)) }",
            "h1 { color: var(--sale) !important }",
        ] {
            let found = problems(css);
            assert!(found.is_empty(), "{css}: {found:?}");
        }
    }

    #[test]
    fn a_colour_or_a_fixed_size_of_its_own_is_refused() {
        for (css, written) in [
            (
                "h1 { color: #ff0000 }",
                "`#ff0000` isn't one of the app's colours",
            ),
            (
                "h1 { color: #f00 }",
                "`#f00` isn't one of the app's colours",
            ),
            ("h1 { color: Red }", "`Red` isn't one of the app's colours"),
            (
                "h1 { border: 1px solid red }",
                "`red` isn't one of the app's colours",
            ),
            (
                "h1 { color: rgb(255 0 0) }",
                "`rgb(...)` isn't one of the app's colours",
            ),
            (
                "h1 { color: var(--sale, #f00) }",
                "`#f00` isn't one of the app's colours",
            ),
            (
                ":root { --mine: #f00 }",
                "`#f00` isn't one of the app's colours",
            ),
            (
                "h1 { padding: 13px }",
                "`13px` isn't one of the app's sizes",
            ),
            (
                "h1 { width: calc(100% - 2rem) }",
                "`2rem` isn't one of the app's sizes",
            ),
            (
                "@media print { h1 { margin: -1cm } }",
                "`-1cm` isn't one of the app's sizes",
            ),
        ] {
            assert_eq!(
                problems(css),
                [format!("theme.value_raw: {written}")],
                "{css}"
            );
        }
    }

    #[test]
    fn the_closest_name_is_offered() {
        let next = |css: &str| {
            let found = check(
                css,
                &Theme::default(),
                &["PlaceOrder"],
                Some(Vec::new()),
                false,
            )
            .problems;
            found[0]
                .next
                .as_ref()
                .map(|next| next.text.clone())
                .unwrap_or_default()
        };
        assert!(next("h1 { padding: 13px }").contains("`var(--size-12)`"));
        assert!(next("h1 { margin: -30px }").contains("`calc(-1 * var(--size-32))`"));
        assert!(next("h1 { color: #b00020 }").contains("`var(--error)`"));
        assert!(next(".primery { }").contains("`.primary`"));
        assert!(next("h1 { color: var(--eror) }").contains("`var(--error)`"));
    }

    #[test]
    fn what_would_do_nothing_is_refused() {
        for (css, title) in [
            (
                ".primery { color: inherit }",
                "No page has the class `primery`",
            ),
            (".page-order { }", "No page has the class `page-order`"),
            ("h1 { color: var(--sail) }", "Nothing is named `--sail`"),
            ("h1 { color: inherit", "This is never closed with `}`"),
            ("h1 { color: var(--sale }", "This is never closed with `)`"),
            ("color: inherit;", "This isn't a rule"),
            ("h1 { inherit }", "This isn't a rule"),
            ("{ color: inherit }", "A rule doesn't say what it styles"),
            (
                "@import \"other.css\";",
                "`app.css` loads something from elsewhere",
            ),
            (
                "h1 { background: url(https://cdn.example/a.png) }",
                "`app.css` loads something from elsewhere",
            ),
            (
                "h1 { background: url(\"//cdn.example/a.png\") }",
                "`app.css` loads something from elsewhere",
            ),
            (
                "h1::before { content: \"</style>\" }",
                "`app.css` can't hold `</style`",
            ),
        ] {
            let found = problems(css);
            assert!(
                found.contains(&format!("theme.css_invalid: {title}")),
                "{css}: {found:?}"
            );
        }
    }

    #[test]
    fn an_app_with_no_page_has_nothing_to_style() {
        let found = check(
            "h1 { color: inherit }",
            &Theme::default(),
            &[],
            Some(Vec::new()),
            false,
        )
        .problems;
        assert_eq!(found.len(), 1);
    }
}
