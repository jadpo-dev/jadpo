//! What a component's script does with what it is given, read without
//! running it (area 22, "An app's own components").
//!
//! [`tokens`] splits the file as a browser would, so a name in a string or
//! a comment is never taken for code, and [`read`] holds the names in it to
//! the declaration: its `start`, the calls and settings it uses, the words
//! it reads, and the parts of the browser a component leaves alone. It is a
//! check that tells an author early, not a sandbox: the page's policy is
//! what stops a script reaching another site.

use jadpo_diag::{Diagnostic, Span, nearest, rule};

/// What `start` is given besides its element.
const GIVEN: [&str; 5] = ["data", "words", "settings", "call", "answer"];

/// Names a component never uses, wherever they are, and why.
const REFUSED: [(&[&str], &str, &str); 4] = [
    (
        &[
            "fetch",
            "fetchLater",
            "XMLHttpRequest",
            "WebSocket",
            "WebSocketStream",
            "WebTransport",
            "EventSource",
            "sendBeacon",
            "RTCPeerConnection",
            "postMessage",
            "BroadcastChannel",
        ],
        "A component reaches the app only through `call`, so every request is one the page lists, with its sign-in, limits and refusals.",
        "List the call in the component's `calls:` and use `call.<name>({ ... })`",
    ),
    (
        &[
            "Worker",
            "SharedWorker",
            "serviceWorker",
            "import",
            "importScripts",
            "export",
            "eval",
            "Function",
            "jadpo",
        ],
        "A component is one file, let into the page by its own hash, so it can't bring in or make more code.",
        "Put what it needs in this file, in or beside `function start`",
    ),
    (
        &[
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "setHTMLUnsafe",
            "srcdoc",
            "DOMParser",
            "createContextualFragment",
        ],
        "Text read as HTML lets whoever wrote it put anything in the page.",
        "Use `textContent`, `document.createElement` and `append`, or draw it in the template",
    ),
    (
        &["localStorage", "sessionStorage", "indexedDB", "cookie"],
        "What a component keeps in the browser is read by the next person to use it, and by nothing in the app.",
        "Keep it through a call, or in a variable while the page is open",
    ),
];

/// Ordinary words that are also the browser's own names, refused only where
/// they are the browser's.
const BROWSERS: [&str; 5] = ["location", "history", "Image", "open", "write"];

/// What the browser's own names are reached through.
const HOLDERS: [&str; 8] = [
    "window",
    "globalThis",
    "self",
    "top",
    "parent",
    "frames",
    "document",
    "defaultView",
];

const BROWSERS_WHY: &str = "Where the page is, and what is loaded into it, are the page's: a component stays inside its own element.";
const BROWSERS_NEXT: &str = "Link to a page from the template, or give your own value another name";

/// The words after which `/` starts a regular expression.
const BEFORE_REGEX: [&str; 14] = [
    "return",
    "typeof",
    "case",
    "in",
    "of",
    "delete",
    "void",
    "throw",
    "new",
    "else",
    "do",
    "instanceof",
    "yield",
    "await",
];

/// One piece of a script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    /// A name or one of the language's words.
    Name(String),
    /// Text between quotes, with its escapes read; or a part of a template
    /// between backquotes, `whole` when it is all of one.
    Text { text: String, whole: bool },
    /// A regular expression or a number.
    Other,
    /// One character of anything else.
    Mark(char),
}

/// A piece, and where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub piece: Piece,
    pub start: usize,
    pub end: usize,
    /// How many brackets it is inside.
    pub depth: usize,
}

/// Why a script can't be read, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreadable {
    pub start: usize,
    pub end: usize,
    pub message: &'static str,
    pub next: &'static str,
}

/// What a bracket was opened by.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opened {
    /// The bracket, and whether it is the `( )` of an `if`, a `while`, a
    /// `for` or a `with`, after which a statement starts.
    Bracket { close: char, statement: bool },
    /// `${` in a template.
    Template,
}

fn ends_line(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

fn starts_name(c: char) -> bool {
    c == '_' || c == '$' || c == '#' || c.is_alphabetic()
}

fn in_name(c: char) -> bool {
    c == '_' || c == '$' || c == '\u{200c}' || c == '\u{200d}' || c.is_alphanumeric()
}

struct Scanner<'t> {
    text: &'t str,
    at: usize,
    out: Vec<Token>,
    open: Vec<(Opened, usize)>,
    /// Whether the `)` just read ended the `( )` of a statement.
    after_statement: bool,
}

/// A script's pieces, without its spaces and comments.
pub fn tokens(text: &str) -> Result<Vec<Token>, Unreadable> {
    let mut scanner = Scanner {
        text,
        at: 0,
        out: Vec::new(),
        open: Vec::new(),
        after_statement: false,
    };
    while scanner.next()? {}
    if let Some((_, start)) = scanner.open.last() {
        return Err(Unreadable {
            start: *start,
            end: start + 1,
            message: "This is never closed",
            next: "Add the bracket that closes it",
        });
    }
    Ok(scanner.out)
}

impl Scanner<'_> {
    fn rest(&self) -> &str {
        self.text.get(self.at..).unwrap_or_default()
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += c.len_utf8();
        Some(c)
    }

    fn push(&mut self, piece: Piece, start: usize) {
        self.out.push(Token {
            piece,
            start,
            end: self.at,
            depth: self.open.len(),
        });
    }

    fn fail<T>(
        &self,
        start: usize,
        message: &'static str,
        next: &'static str,
    ) -> Result<T, Unreadable> {
        let first = self.text.get(start..).and_then(|t| t.chars().next());
        Err(Unreadable {
            start,
            end: start + first.map_or(0, char::len_utf8),
            message,
            next,
        })
    }

    /// Reads one piece, or says there are none left.
    fn next(&mut self) -> Result<bool, Unreadable> {
        let start = self.at;
        let Some(c) = self.peek() else {
            return Ok(false);
        };
        let rest = self.rest();
        if c.is_whitespace() || c == '\u{feff}' {
            self.bump();
        } else if rest.starts_with("//") {
            while self.peek().is_some_and(|c| !ends_line(c)) {
                self.bump();
            }
        } else if rest.starts_with("/*") {
            let Some(end) = rest.get(2..).and_then(|rest| rest.find("*/")) else {
                return self.fail(
                    start,
                    "This comment is never closed",
                    "Add `*/` where it ends",
                );
            };
            self.at += end + 4;
        } else if rest.starts_with("<!--") || (rest.starts_with("-->") && self.first_on_line()) {
            // Browsers still take these for comments, to the end of the
            // line, which nobody reading the script expects.
            return self.fail(
                start,
                "A browser reads this as a comment",
                "Write a comment with `//`, or put a space between the marks",
            );
        } else if c == '\\' {
            return self.fail(
                start,
                "A name is written with an escape",
                "Write the name's letters as they are",
            );
        } else if c == '"' || c == '\'' {
            self.quoted(c)?;
        } else if c == '`' {
            self.bump();
            self.template(start, true)?;
        } else if starts_name(c) {
            self.bump();
            while self.peek().is_some_and(in_name) {
                self.bump();
            }
            let name = self
                .text
                .get(start..self.at)
                .unwrap_or_default()
                .to_string();
            self.push(Piece::Name(name), start);
        } else if c.is_ascii_digit()
            || (c == '.' && rest.chars().nth(1).is_some_and(|c| c.is_ascii_digit()))
        {
            self.bump();
            while self.peek().is_some_and(|c| in_name(c) || c == '.') {
                self.bump();
            }
            self.push(Piece::Other, start);
        } else if c == '/' {
            match self.regex_here() {
                Some(true) => self.regex()?,
                Some(false) => {
                    self.bump();
                    self.push(Piece::Mark('/'), start);
                }
                None => {
                    return self.fail(
                        start,
                        "`/` after `}` can be a division or a regular expression",
                        "Put what is before it, or the regular expression, in a variable of its own",
                    );
                }
            }
        } else {
            self.mark(c)?;
        }
        Ok(true)
    }

    fn first_on_line(&self) -> bool {
        let before = self.text.get(..self.at).unwrap_or_default();
        before
            .chars()
            .rev()
            .take_while(|c| !ends_line(*c))
            .all(char::is_whitespace)
            || before.trim_end().ends_with("*/")
    }

    fn mark(&mut self, c: char) -> Result<(), Unreadable> {
        let start = self.at;
        match c {
            '(' | '[' | '{' => {
                let statement = c == '('
                    && matches!(
                        self.out.last(),
                        Some(Token { piece: Piece::Name(name), .. })
                            if ["if", "while", "for", "with"].contains(&name.as_str())
                    )
                    && !self.after_dot(self.out.len().saturating_sub(1));
                self.bump();
                self.push(Piece::Mark(c), start);
                let close = match c {
                    '(' => ')',
                    '[' => ']',
                    _ => '}',
                };
                self.open
                    .push((Opened::Bracket { close, statement }, start));
            }
            ')' | ']' | '}' => {
                match self.open.pop() {
                    Some((Opened::Bracket { close, statement }, _)) if close == c => {
                        self.after_statement = statement;
                    }
                    Some((Opened::Template, opened)) if c == '}' => {
                        self.bump();
                        return self.template(opened, false);
                    }
                    _ => {
                        return self.fail(
                            start,
                            "This closes nothing",
                            "Remove it, or open the bracket it closes",
                        );
                    }
                }
                self.bump();
                self.push(Piece::Mark(c), start);
            }
            _ => {
                self.bump();
                self.push(Piece::Mark(c), start);
            }
        }
        Ok(())
    }

    fn after_dot(&self, index: usize) -> bool {
        after_dot(&self.out, index)
    }

    /// Whether the `/` here starts a regular expression; `None` when only
    /// running the script would tell.
    fn regex_here(&self) -> Option<bool> {
        let Some(last) = self.out.last() else {
            return Some(true);
        };
        Some(match &last.piece {
            Piece::Name(name) => {
                BEFORE_REGEX.contains(&name.as_str())
                    && !self.after_dot(self.out.len().saturating_sub(1))
            }
            Piece::Text { .. } | Piece::Other => false,
            Piece::Mark(')') => self.after_statement,
            Piece::Mark(']') => false,
            Piece::Mark('}') => return None,
            Piece::Mark(sign @ ('+' | '-')) => {
                // `n++ / 2` divides; `n + /a/` doesn't.
                let before = self
                    .out
                    .len()
                    .checked_sub(2)
                    .and_then(|at| self.out.get(at));
                !before.is_some_and(|before| {
                    before.piece == Piece::Mark(*sign) && before.end == last.start
                })
            }
            Piece::Mark(_) => true,
        })
    }

    fn regex(&mut self) -> Result<(), Unreadable> {
        let start = self.at;
        self.bump();
        let mut class = false;
        loop {
            match self.bump() {
                Some('\\') if self.peek().is_some_and(|c| !ends_line(c)) => {
                    self.bump();
                }
                Some('[') => class = true,
                Some(']') => class = false,
                Some('/') if !class => break,
                Some(c) if !ends_line(c) => {}
                _ => {
                    return self.fail(
                        start,
                        "This regular expression is never closed",
                        "Add `/` where it ends",
                    );
                }
            }
        }
        while self.peek().is_some_and(in_name) {
            self.bump();
        }
        self.push(Piece::Other, start);
        Ok(())
    }

    fn quoted(&mut self, quote: char) -> Result<(), Unreadable> {
        let start = self.at;
        self.bump();
        let mut text = String::new();
        loop {
            match self.bump() {
                Some(c) if c == quote => break,
                Some('\\') => self.escape(&mut text),
                Some(c) if c != '\n' && c != '\r' => text.push(c),
                _ => {
                    return self.fail(
                        start,
                        "This text is never closed",
                        "Add the quote that ends it, on the same line",
                    );
                }
            }
        }
        self.push(Piece::Text { text, whole: true }, start);
        Ok(())
    }

    /// What follows a `\` in text.
    fn escape(&mut self, text: &mut String) {
        let Some(c) = self.bump() else {
            return;
        };
        let code = match c {
            'x' => self.hex(2),
            'u' if self.peek() == Some('{') => {
                self.bump();
                let code = self.hex(6);
                if self.peek() == Some('}') {
                    self.bump();
                }
                code
            }
            'u' => self.hex(4),
            '\r' => {
                if self.peek() == Some('\n') {
                    self.bump();
                }
                return;
            }
            c if ends_line(c) => return,
            'n' | 'r' | 't' | 'b' | 'f' | 'v' | '0' => Some(u32::from(' ')),
            c => Some(u32::from(c)),
        };
        text.extend(code.and_then(char::from_u32));
    }

    fn hex(&mut self, most: usize) -> Option<u32> {
        let digits: String = self
            .rest()
            .chars()
            .take(most)
            .take_while(char::is_ascii_hexdigit)
            .collect();
        self.at += digits.len();
        u32::from_str_radix(&digits, 16).ok()
    }

    /// A template's text up to its end or its next `${`; `start` is where
    /// the template or the `${` before it was opened.
    fn template(&mut self, opened: usize, first: bool) -> Result<(), Unreadable> {
        let start = self.at;
        let mut text = String::new();
        loop {
            if self.rest().starts_with("${") {
                self.push(Piece::Text { text, whole: false }, start);
                self.open.push((Opened::Template, self.at));
                self.at += 2;
                return Ok(());
            }
            match self.bump() {
                Some('`') => break,
                Some('\\') => self.escape(&mut text),
                Some(c) => text.push(c),
                None => {
                    return self.fail(
                        opened,
                        "This text is never closed",
                        "Add the backquote that ends it",
                    );
                }
            }
        }
        self.push(Piece::Text { text, whole: first }, start);
        Ok(())
    }
}

/// Whether the piece at `index` is written after `.` or `?.`, and so is a
/// part of something. `...name` isn't.
fn after_dot(tokens: &[Token], index: usize) -> bool {
    let mark = |back: usize| {
        index
            .checked_sub(back)
            .and_then(|at| tokens.get(at))
            .is_some_and(|token| token.piece == Piece::Mark('.'))
    };
    mark(1) && !(mark(2) && mark(3))
}

/// A word the script reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordUse {
    pub name: String,
    /// Whether it is filled in, `words.moved({ errand })`.
    pub filled: bool,
    pub at: Span,
}

/// What a component's script does with what it is given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptRead {
    /// Whether `start` asks for the page's data.
    pub data: bool,
    /// Whether it asks for `answer`, which gives a form's question its
    /// answer.
    pub answer: bool,
    pub words: Vec<WordUse>,
    /// Everything it writes between quotes, which may name a class.
    pub texts: Vec<String>,
    pub problems: Vec<Diagnostic>,
}

/// Reads the script at `path` against the names its declaration lists.
pub fn read(path: &str, text: &str, calls: &[&str], settings: &[&str]) -> ScriptRead {
    let mut out = ScriptRead::default();
    let tokens = match tokens(text) {
        Ok(tokens) => tokens,
        Err(broken) => {
            out.problems.push(
                Diagnostic::new(&rule::COMPONENT_SCRIPT_INVALID, broken.message)
                    .at(span(path, broken.start, broken.end), "can't be read past here")
                    .reason("Jadpo reads a component's script to check what it uses, so it has to be able to tell its code from its text.")
                    .next(broken.next),
            );
            return out;
        }
    };
    let mut reader = Reader {
        path,
        tokens: &tokens,
        out,
    };
    reader.refused();
    if let Some(given) = reader.start(text) {
        reader.out.data = given.contains(&"data");
        reader.out.answer = given.contains(&"answer");
        for (name, listed) in [("call", calls), ("settings", settings)] {
            reader.listed(name, given.contains(&name), listed);
        }
        if given.contains(&"words") {
            reader.words();
        }
    }
    reader.out.texts = tokens
        .iter()
        .filter_map(|token| match &token.piece {
            Piece::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect();
    reader.out
}

fn span(path: &str, start: usize, end: usize) -> Span {
    let at = |at: usize| u32::try_from(at).unwrap_or(u32::MAX);
    Span::new(path, at(start), at(end))
}

struct Reader<'t> {
    path: &'t str,
    tokens: &'t [Token],
    out: ScriptRead,
}

impl Reader<'_> {
    fn name(&self, index: usize) -> Option<&str> {
        match &self.tokens.get(index)?.piece {
            Piece::Name(name) => Some(name),
            _ => None,
        }
    }

    fn is(&self, index: usize, mark: char) -> bool {
        self.tokens
            .get(index)
            .is_some_and(|token| token.piece == Piece::Mark(mark))
    }

    fn at(&self, index: usize) -> Span {
        self.tokens.get(index).map_or_else(
            || span(self.path, 0, 0),
            |token| span(self.path, token.start, token.end),
        )
    }

    fn report(&mut self, message: String, at: (Span, &str), reason: &str, next: impl Into<String>) {
        self.out.problems.push(
            Diagnostic::new(&rule::COMPONENT_SCRIPT_INVALID, message)
                .at(at.0, at.1.to_string())
                .reason(reason)
                .next(next.into()),
        );
    }

    /// Whether the name at `index` is a key, `{ name: ... }`, rather than
    /// something the script reads.
    fn is_key(&self, index: usize) -> bool {
        self.is(index + 1, ':')
            && index
                .checked_sub(1)
                .is_some_and(|before| self.is(before, '{') || self.is(before, ','))
    }

    /// The name before the `.`, `?.` or `[` the piece at `index` follows.
    fn owner(&self, index: usize) -> Option<&str> {
        let mut at = index.checked_sub(2)?;
        if self.is(at, '.') {
            // `window?.['open']`.
            at = at.checked_sub(1)?;
        }
        if self.is(at, '?') {
            at = at.checked_sub(1)?;
        }
        self.name(at)
    }

    /// Whether the text at `index` is all there is between `[` and `]`
    /// after something, and so names a part of it.
    fn in_brackets(&self, index: usize) -> bool {
        index.checked_sub(1).is_some_and(|at| self.is(at, '['))
            && self.is(index + 1, ']')
            && index.checked_sub(2).is_some_and(|at| {
                self.name(at).is_some() || [')', ']', '.'].iter().any(|mark| self.is(at, *mark))
            })
    }

    /// The parts of the browser a component leaves alone.
    fn refused(&mut self) {
        for index in 0..self.tokens.len() {
            let (name, part) = match self.tokens.get(index).map(|token| &token.piece) {
                Some(Piece::Name(name)) => (name.as_str(), after_dot(self.tokens, index)),
                Some(Piece::Text { text, whole: true }) if self.in_brackets(index) => {
                    (text.as_str(), true)
                }
                _ => continue,
            };
            let found = REFUSED
                .iter()
                .find(|(names, _, _)| names.contains(&name))
                .map(|(_, why, next)| (*why, *next))
                .or_else(|| {
                    let owned = part && self.owner(index).is_some_and(|o| HOLDERS.contains(&o));
                    let bare = !part
                        && !self.is_key(index)
                        && match name {
                            "open" => {
                                self.is(index + 1, '(')
                                    && index
                                        .checked_sub(1)
                                        .is_none_or(|at| self.name(at) != Some("function"))
                            }
                            "write" => false,
                            _ => true,
                        };
                    (BROWSERS.contains(&name) && (owned || bare))
                        .then_some((BROWSERS_WHY, BROWSERS_NEXT))
                });
            if let Some((why, next)) = found {
                let message = format!("A component can't use `{name}`");
                self.report(message, (self.at(index), "not for a component"), why, next);
                continue;
            }
            // Passed on or read by a worked-out name, the window would give
            // any of them.
            let bracket = match self.is(index + 1, '?') && self.is(index + 2, '.') {
                true => index + 3,
                false => index + 1,
            };
            let whole = ["window", "globalThis"].contains(&name)
                && !part
                && !self.is_key(index)
                && self.part(index).is_none()
                && !(self.is(bracket, '[')
                    && matches!(
                        self.tokens.get(bracket + 1).map(|token| &token.piece),
                        Some(Piece::Text { whole: true, .. })
                    )
                    && self.is(bracket + 2, ']'));
            if whole {
                let message = format!("`{name}` is used without naming a part of it");
                self.report(
                    message,
                    (self.at(index), "which part isn't said"),
                    "A component uses only some of the browser, so what it uses is written out.",
                    format!("Write `{name}.<name>`"),
                );
            }
        }
    }

    /// The part named after the name at `index`, `call.move` or
    /// `call?.move`.
    fn part(&self, index: usize) -> Option<usize> {
        let dot = match self.is(index + 1, '?') {
            true => index + 2,
            false => index + 1,
        };
        (self.is(dot, '.') && self.name(dot + 1).is_some()).then_some(dot + 1)
    }

    /// `function start(el, { data, words, settings, call })`, and which of
    /// those it asks for.
    fn start(&mut self, text: &str) -> Option<Vec<&'static str>> {
        const WHY: &str = "Jadpo runs `start` once the page is open, with the component's element and what it is given.";
        const NEXT: &str = "Write `function start(el, { data, words, settings, call }) { ... }`";
        let found: Vec<usize> = (0..self.tokens.len())
            .filter(|index| {
                self.name(*index) == Some("start")
                    && self
                        .tokens
                        .get(*index)
                        .is_some_and(|token| token.depth == 0)
                    && index.checked_sub(1).and_then(|at| self.name(at)) == Some("function")
            })
            .collect();
        let at = match found.as_slice() {
            [at] => *at,
            [] => {
                let end = text.lines().next().map_or(0, str::len);
                let message = "The script has no `function start`".to_string();
                self.report(
                    message,
                    (span(self.path, 0, end), "nothing to run"),
                    WHY,
                    NEXT,
                );
                return None;
            }
            [_, second, ..] => {
                let at = self.at(*second);
                let message = "The script has more than one `start`".to_string();
                self.report(
                    message,
                    (at, "another one"),
                    WHY,
                    "Give one of them another name",
                );
                return None;
            }
        };
        if let Some(before) = at.checked_sub(2)
            && self.name(before) == Some("async")
        {
            let at = self.at(before);
            self.report(
                "`start` is `async`".to_string(),
                (at, "answers too late"),
                "`start` gives back what stops the component, which Jadpo needs at once in case the page changes.",
                "Remove `async`, and put what waits in a function of its own",
            );
            return None;
        }
        // The pieces between `(` and its `)`.
        let from = at + 2;
        let to = (from..self.tokens.len()).find(|index| {
            self.is(*index, ')') && self.tokens.get(*index).is_some_and(|t| t.depth == 0)
        })?;
        let mut given = Vec::new();
        if from == to {
            return Some(given);
        }
        let wrong = |reader: &mut Self, index: usize, label: &str| {
            let at = reader.at(index.min(to));
            reader.report(
                "`start` takes its element, then what it is given in `{ }`".to_string(),
                (at, label),
                "The names in the `{ }` say what the component is given, which is how Jadpo checks the script and sends the page no more than it uses.",
                NEXT,
            );
            None
        };
        if self.name(from).is_none() {
            return wrong(self, from, "not a name for the element");
        }
        let mut index = from + 1;
        if self.is(index, ',') {
            index += 1;
        }
        if index == to {
            return Some(given);
        }
        if index != from + 2 || !self.is(index, '{') {
            return wrong(self, index, "not `{ ... }`");
        }
        index += 1;
        while !self.is(index, '}') {
            let Some(name) = self.name(index) else {
                return wrong(self, index, "not a name");
            };
            let Some(known) = GIVEN.into_iter().find(|known| *known == name) else {
                let (name, near) = (name.to_string(), nearest(name, GIVEN));
                let at = self.at(index);
                let problem = Diagnostic::new(
                    &rule::COMPONENT_SCRIPT_INVALID,
                    format!("`start` isn't given `{name}`"),
                )
                .at(at.clone(), "no such thing")
                .reason("A component is given `data`, `words`, `settings` and `call`, and one that draws a form's question `answer`.");
                self.out.problems.push(match near {
                    Some(near) => problem
                        .next(format!("Use `{near}` instead of `{name}`"))
                        .edit(at, near),
                    None => problem.next(format!("Remove `{name}`")),
                });
                return None;
            };
            given.push(known);
            index += 1;
            if self.is(index, ',') {
                index += 1;
            } else if !self.is(index, '}') {
                return wrong(self, index, "given under its own name");
            }
        }
        index += 1;
        if self.is(index, ',') {
            index += 1;
        }
        if index != to {
            return wrong(self, index, "nothing more is given");
        }
        Some(given)
    }

    /// Each place `name` is used as itself, and the part it reads: the
    /// index of each, once any use of it whole is reported. The one in
    /// `start`'s own `{ }` isn't a use.
    fn uses(&mut self, name: &str) -> Vec<usize> {
        let mut out = Vec::new();
        let mut asked = false;
        for index in 0..self.tokens.len() {
            if self.name(index) != Some(name) || after_dot(self.tokens, index) || self.is_key(index)
            {
                continue;
            }
            if let Some(part) = self.part(index) {
                out.push(part);
                continue;
            }
            if !asked && self.asked_here(index) {
                asked = true;
                continue;
            }
            let at = self.at(index);
            self.report(
                format!("`{name}` is used without naming one of them"),
                (at, "which one isn't said"),
                "Jadpo checks each name a component uses against its declaration and its words, so each is written out.",
                format!("Write `{name}.<name>`, and give anything else another name than `{name}`"),
            );
        }
        out
    }

    /// Whether the name at `index` is in `start`'s own `{ }`.
    fn asked_here(&self, index: usize) -> bool {
        let Some(start) = (0..self.tokens.len()).find(|at| {
            self.name(*at) == Some("start")
                && self.tokens.get(*at).is_some_and(|token| token.depth == 0)
                && at.checked_sub(1).and_then(|at| self.name(at)) == Some("function")
        }) else {
            return false;
        };
        let end = (start..self.tokens.len()).find(|at| {
            self.is(*at, ')') && self.tokens.get(*at).is_some_and(|token| token.depth == 0)
        });
        (start..end.unwrap_or(start)).contains(&index)
    }

    /// Holds `call.<name>` or `settings.<name>` to the names the
    /// declaration lists, and each of those to being used.
    fn listed(&mut self, what: &str, given: bool, listed: &[&str]) {
        let item = match what {
            "call" => "calls",
            other => other,
        };
        let used = match given {
            true => self.uses(what),
            false => Vec::new(),
        };
        for part in &used {
            let Some(name) = self.name(*part).map(str::to_string) else {
                continue;
            };
            if listed.contains(&name.as_str()) {
                continue;
            }
            let at = self.at(*part);
            let problem = Diagnostic::new(
                &rule::COMPONENT_SCRIPT_INVALID,
                format!("The component's `{item}:` has no `{name}`"),
            )
            .at(at.clone(), "not declared")
            .reason("What a script uses is in the component's declaration, so every page that uses the component gives it.");
            self.out
                .problems
                .push(match nearest(&name, listed.iter().copied()) {
                    Some(near) => problem
                        .next(format!("Use `{near}` instead of `{name}`"))
                        .edit(at, near),
                    None => problem.next(format!("Add `{name}` to the component's `{item}:`")),
                });
        }
        for name in listed {
            if used.iter().any(|part| self.name(*part) == Some(name)) {
                continue;
            }
            let end = self.tokens.first().map_or(0, |token| token.end);
            let start = self.tokens.first().map_or(0, |token| token.start);
            let message = format!("The script never uses `{what}.{name}`");
            self.report(
                message,
                (span(self.path, start, end), "not in this file"),
                "Every page that uses the component has to give what it declares, so it declares only what it uses.",
                format!("Use `{what}.{name}`, or remove `{name}` from the component's `{item}:`"),
            );
        }
    }

    fn words(&mut self) {
        for part in self.uses("words") {
            let Some(name) = self.name(part).map(str::to_string) else {
                continue;
            };
            let filled = self.is(part + 1, '(');
            let at = self.at(part);
            self.out.words.push(WordUse { name, filled, at });
        }
    }
}
