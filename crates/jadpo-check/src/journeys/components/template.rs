//! The HTML of a component's template, read as a browser would (area 22,
//! "An app's own components"): the server writes it inside the page's own
//! `main`, so nothing in it may end what it didn't start, load anything or
//! be read as HTML when it is a value.
//!
//! [`read`] walks the text between the template's tags with one place kept
//! through all of it, and says for each value whether it is in text people
//! read or in an attribute, where it is written plainly. The names, the
//! loops and the conditions are the body checker's
//! (`crate::types::template_body`).

use std::collections::{BTreeMap, BTreeSet};

use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{self, AstNode};

use super::parts::{Piece, named};
use super::read_aloud::{self, Attribute, Element};
use crate::tree::{self, node_span};

/// Elements with nothing inside, which are never closed.
const VOID: [&str; 12] = [
    "area", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr",
];

/// Elements a component never has, and why.
const REFUSED: [(&[&str], &str); 4] = [
    (
        &[
            "script",
            "iframe",
            "frame",
            "frameset",
            "object",
            "embed",
            "portal",
            "fencedframe",
        ],
        "What runs in a component is its script file, which the compiler checks; the page's policy stops anything else.",
    ),
    (
        &["style", "link", "meta", "base"],
        "These change the whole page. A component's look is in `app.css`.",
    ),
    (
        &["form"],
        "A component changes something through `call`, which Jadpo protects; a form of its own would be sent without that.",
    ),
    (
        &[
            "html",
            "head",
            "body",
            "title",
            "main",
            "h1",
            "template",
            "slot",
            "noscript",
            "plaintext",
            "xmp",
            "listing",
            "noembed",
            "noframes",
        ],
        "A component is a part of a page that already has its title, its heading and its `main`.",
    ),
];

/// Attributes that load or go somewhere.
const ADDRESSES: [&str; 6] = ["href", "src", "poster", "cite", "data", "xlink:href"];

/// Attributes whose value people are read or shown, so a number in one is
/// written the locale's way.
const ALOUD: [&str; 7] = [
    "title",
    "alt",
    "placeholder",
    "aria-label",
    "aria-description",
    "aria-valuetext",
    "aria-roledescription",
];

/// How much of something a value is: Jadpo gives `app.css` the share as
/// `--share`, so a bar has its size with no script.
const SHARES: [&str; 2] = ["data-share", "data-of"];

/// The movements an element may be given, `data-motion="rise"`.
pub const MOTIONS: [&str; 5] = ["fade", "rise", "slip", "grow", "count"];

/// A picture of the app's own that a template names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// `mug.webp`, a file in the `pictures/` of the component's domain.
    pub name: String,
    pub at: Span,
    /// The quote around it, when its size may be written after it.
    pub sized: Option<char>,
    /// Whether a browser waits to load it until it is nearly in view.
    pub lazy: bool,
}

/// Why a component never has an attribute of this name, when it doesn't.
fn refused_attribute(name: &str) -> Option<&'static str> {
    if name.starts_with("on") {
        return Some(
            "The page's policy never runs one. Listen from the script, with `addEventListener`.",
        );
    }
    if name == "style" {
        return Some(
            "The page's policy ignores it. Give the element a class, and style that in `app.css`.",
        );
    }
    if ["srcdoc", "srcset", "ping", "background", "nonce", "is"].contains(&name)
        || name.starts_with("form")
    {
        return Some("It would load or send something the compiler doesn't check.");
    }
    let jadpos = [
        "data-start",
        "data-press",
        "data-given",
        "data-page",
        "data-notice",
        "data-report",
        "data-lost",
        "data-shown",
    ];
    jadpos
        .contains(&name)
        .then_some("Jadpo's own page script looks for it.")
}

/// Whether what is written of an address before a value settles where it
/// goes: a page of this site, a place on this page, or an email or a
/// telephone number.
fn settled(held: &str) -> bool {
    let mut chars = held.chars();
    match chars.next() {
        Some('#' | '?') => true,
        Some('/') => chars.next().is_some_and(|c| c.is_ascii_alphanumeric()),
        _ => held.starts_with("mailto:") || held.starts_with("tel:"),
    }
}

/// Whether an address written out goes somewhere a page may lead.
fn written_out(held: &str) -> bool {
    let held: String = held
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect();
    let scheme = held
        .split(['/', '?', '#'])
        .next()
        .and_then(|first| first.split_once(':'))
        .map(|(scheme, _)| scheme.to_ascii_lowercase());
    // An entity could spell the `:` of another scheme.
    match scheme {
        Some(scheme) => ["https", "http", "mailto", "tel"].contains(&scheme.as_str()),
        None => !held.contains('&') || settled(&held),
    }
}

/// Where in the HTML the next character is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    Text,
    /// After `<`.
    Opened,
    /// In a tag's name.
    Tag {
        closing: bool,
        name: String,
    },
    /// In a tag, after its name or an attribute; `apart` once there is a
    /// space.
    Inside {
        closing: bool,
        apart: bool,
    },
    /// In an attribute's name, or after it.
    Attribute {
        name: String,
        ended: bool,
    },
    /// After an attribute's `=`.
    Equals {
        name: String,
    },
    /// In an attribute's value.
    Value {
        name: String,
        /// The quote that ends it, or none when it has none.
        quote: Option<char>,
        held: String,
        /// Whether something other than text is written into it.
        valued: bool,
    },
    Comment {
        held: String,
    },
}

/// The place, and what is open around it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Here {
    place: Place,
    /// The tag being read: its name, where it is, and whether it ends `/>`.
    tag: (String, usize, bool),
    open: Vec<(String, usize)>,
}

/// What a component's template is, besides its expressions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TemplateRead {
    /// Where each value starts that is written plainly, in an attribute
    /// nobody is read.
    pub plain: BTreeSet<u32>,
    /// Where each value starts that only the body checker, who knows its
    /// type, can hold to what its attribute needs, with that attribute: a
    /// picture's `src` or a link's `href`, which only a file's own link may
    /// begin, and `data-share` and `data-of`, which are numbers.
    pub links: BTreeMap<u32, String>,
    /// The words it reads, by name, and where.
    pub words: Vec<(String, Span)>,
    /// Where it puts the pieces Jadpo draws.
    pub pieces: Vec<Piece>,
    /// The elements that are in no other, in order: each one's name, where
    /// it starts, and whether it is in an `if` or a `for`.
    pub outermost: Vec<(String, Span, bool)>,
    /// The first text or value that is in no element.
    pub loose: Option<Span>,
    /// The app's own pictures it shows.
    pub pictures: Vec<Shown>,
    /// Whether it says how much of something a value is, and the movements
    /// it uses.
    pub shares: bool,
    pub motions: BTreeSet<String>,
    /// The classes it gives its elements.
    pub classes: BTreeSet<String>,
    pub problems: Vec<Diagnostic>,
}

/// Reads the template at `path`; one that can't be parsed is the body
/// checker's to report.
pub fn read(path: &str, text: &str) -> TemplateRead {
    let parse = jadpo_syntax::parse_template(text);
    if !parse.errors().is_empty() {
        return TemplateRead::default();
    }
    let Some(template) = ast::Template::cast(parse.syntax()) else {
        return TemplateRead::default();
    };
    let mut walk = Walk {
        path,
        here: Here {
            place: Place::Text,
            tag: (String::new(), 0, false),
            open: Vec::new(),
        },
        out: TemplateRead::default(),
        broken: false,
        around: (0, 0),
        begun: 0,
        shown: Vec::new(),
        sized: false,
        counts: false,
        counting: None,
        attributes: Vec::new(),
        elements: Vec::new(),
    };
    walk.parts(template.template_body());
    walk.end(text.len());
    if !walk.broken {
        walk.out.problems = read_aloud::unnamed(&walk.elements);
    }
    if walk.broken {
        // Where the values after it are isn't known, so none is refused for
        // being in text: one mistake is told once.
        let values = template.syntax().descendants();
        walk.out.plain.extend(
            values
                .filter_map(ast::TemplateValue::cast)
                .filter_map(|value| value.expr())
                .map(|expr| node_span(path, expr.syntax()).start),
        );
    }
    for field in template
        .syntax()
        .descendants()
        .filter_map(ast::FieldExpr::cast)
    {
        let Some(ast::Expr::NameRef(owner)) = field.expr() else {
            continue;
        };
        if let Some(name) = field.name_ref()
            && tree::name_ref_text(&owner).as_deref() == Some("words")
            && let Some(word) = tree::name_ref_text(&name)
        {
            walk.out.words.push((word, node_span(path, name.syntax())));
        }
    }
    walk.out
}

/// `name="{{ ... }}"`, whose value would choose where it leads.
pub(crate) fn could_lead_anywhere(name: &str, at: Span) -> Diagnostic {
    Diagnostic::new(
        &rule::COMPONENT_TEMPLATE_INVALID,
        format!("`{name}` could lead anywhere"),
    )
    .at(at, "chosen by a value")
    .reason("A value may be something a person typed, so it never chooses the site or what kind of address it is. Only a `File`'s own link, its `url`, may.")
    .next(format!("Start it with written text, such as `{name}=\"/page/{{{{ ... }}}}\"`"))
}

/// Whether `expr` may be a file's own link: `photo.url`.
fn names_link(expr: &ast::Expr) -> bool {
    matches!(expr, ast::Expr::FieldExpr(field)
        if field.name_ref().and_then(|name| tree::name_ref_text(&name)).as_deref() == Some("url"))
}

struct Walk<'t> {
    path: &'t str,
    here: Here,
    out: TemplateRead,
    /// Whether something couldn't be read, so what follows may be
    /// anywhere: one mistake is told once.
    broken: bool,
    /// How many `for`s and `if`s are open.
    around: (u32, u32),
    /// Where the value being read starts.
    begun: usize,
    /// The pictures of the tag being read, whether it says a size, and
    /// whether its digits roll.
    shown: Vec<Shown>,
    sized: bool,
    counts: bool,
    /// How many elements are open inside which one's digits roll.
    counting: Option<usize>,
    /// The attributes of the tag being read, and every element so far.
    attributes: Vec<Attribute>,
    elements: Vec<Element>,
}

impl Walk<'_> {
    fn report(&mut self, message: String, at: Span, label: &str, reason: &str, next: String) {
        if self.broken {
            return;
        }
        self.broken = true;
        self.out.problems.push(
            Diagnostic::new(&rule::COMPONENT_TEMPLATE_INVALID, message)
                .at(at, label.to_string())
                .reason(reason)
                .next(next),
        );
    }

    /// Something is read out here, in the innermost element that is open.
    fn says(&mut self) {
        let at = self.innermost();
        read_aloud::says(&mut self.elements, at);
    }

    /// The innermost open element, by its place among them all.
    fn innermost(&self) -> Option<usize> {
        let (_, start) = self.here.open.last()?;
        self.elements.iter().rposition(|held| held.start == *start)
    }

    fn span(&self, start: usize, end: usize) -> Span {
        let at = |at: usize| u32::try_from(at).unwrap_or(u32::MAX);
        Span::new(self.path, at(start), at(end))
    }

    fn parts(&mut self, body: Option<ast::TemplateBody>) {
        for part in body.iter().flat_map(ast::TemplateBody::template_parts) {
            if self.broken {
                return;
            }
            match part {
                ast::TemplatePart::TemplateLiteral(literal) => {
                    if let Some(token) = literal.template_text_token() {
                        self.text(token.text(), usize::from(token.text_range().start()));
                    }
                }
                ast::TemplatePart::TemplateValue(value) => self.value(&value),
                ast::TemplatePart::TemplateIf(branch) => {
                    let at = branch.template_if_tag().map_or_else(
                        || node_span(self.path, branch.syntax()),
                        |tag| node_span(self.path, tag.syntax()),
                    );
                    let bodies: Vec<_> = std::iter::once(branch.template_body())
                        .chain(branch.template_elses().map(|other| other.template_body()))
                        .collect();
                    self.around.1 += 1;
                    self.branches(bodies, at);
                    self.around.1 -= 1;
                }
                ast::TemplatePart::TemplateFor(each) => {
                    let at = each.template_for_tag().map_or_else(
                        || node_span(self.path, each.syntax()),
                        |tag| node_span(self.path, tag.syntax()),
                    );
                    self.around.0 += 1;
                    self.branches(vec![each.template_body()], at);
                    self.around.0 -= 1;
                }
                ast::TemplatePart::TemplateInclude(include) => {
                    let at = node_span(self.path, include.syntax());
                    self.report(
                        "A component's template includes nothing".to_string(),
                        at,
                        "emails have partials, components don't",
                        "A partial is a piece of an email, written for mail programs.",
                        "Write its HTML here".to_string(),
                    );
                }
            }
        }
    }

    /// What is written only sometimes, or many times: each leaves the HTML
    /// where it found it.
    fn branches(&mut self, bodies: Vec<Option<ast::TemplateBody>>, at: Span) {
        const WHY: &str = "What is inside may be written many times or not at all, and the HTML has to be whole each way.";
        const NEXT: &str = "Put it around whole elements, in an attribute's quotes, or around whole attributes with a space before each";
        if !self.settle() {
            self.report(
                "This can't be here in the HTML".to_string(),
                at,
                "part of a tag or a comment",
                WHY,
                NEXT.to_string(),
            );
            return;
        }
        if let Place::Value { name, held, .. } = &self.here.place
            && ADDRESSES.contains(&name.as_str())
            && !settled(held)
        {
            self.address(name.clone(), at);
            return;
        }
        if let Place::Value { name, .. } = &self.here.place
            && SHARES.contains(&name.as_str())
        {
            self.not_a_number(name.clone(), at);
            return;
        }
        let start = self.here.clone();
        for body in bodies {
            self.here = start.clone();
            self.parts(body);
            if self.broken {
                return;
            }
            if !self.settle() || !same(&start, &self.here) {
                self.report(
                    "This opens or closes something it doesn't finish".to_string(),
                    at,
                    "not whole where its block closes",
                    WHY,
                    NEXT.to_string(),
                );
                return;
            }
            if let Place::Value { name, held, .. } = &self.here.place
                && name == "class"
            {
                self.out
                    .classes
                    .extend(held.split_ascii_whitespace().map(str::to_string));
            }
        }
        self.here = start;
        match &mut self.here.place {
            Place::Inside { apart, .. } => *apart = false,
            Place::Value { valued, .. } => *valued = true,
            _ => {}
        }
    }

    /// Finishes a tag's name or an attribute that needs nothing more; false
    /// where nothing may be put.
    fn settle(&mut self) -> bool {
        match &self.here.place {
            Place::Text | Place::Value { quote: Some(_), .. } => true,
            Place::Inside { closing, .. } => !closing,
            Place::Tag { closing: false, .. } => {
                self.tag_named();
                !self.broken
            }
            Place::Attribute { .. } | Place::Value { quote: None, .. } => {
                self.attribute_ended();
                !self.broken
            }
            _ => false,
        }
    }

    fn address(&mut self, name: String, at: Span) {
        let problem = could_lead_anywhere(&name, at);
        if !self.broken {
            self.broken = true;
            self.out.problems.push(problem);
        }
    }

    fn not_a_number(&mut self, name: String, at: Span) {
        self.report(
            format!("`{name}=` isn't one number"),
            at,
            "not a number alone",
            "`data-share` is how much there is, and `data-of` how much there could be, 100 when it isn't said. `app.css` is given the share as `--share`, from 0 to 1.",
            format!("Write `{name}=\"{{{{ data.<field> }}}}\"`, or a number"),
        );
    }

    fn value(&mut self, value: &ast::TemplateValue) {
        let Some(expr) = value.expr() else {
            return;
        };
        let at = node_span(self.path, value.syntax());
        if self.here.place == Place::Text && self.here.open.is_empty() {
            self.out.loose.get_or_insert_with(|| at.clone());
        }
        if let Some(name) = named(&expr) {
            let open = self.here.open.iter();
            self.out.pieces.push(Piece {
                name,
                at: node_span(self.path, expr.syntax()),
                quoted: self.here.place != Place::Text,
                inside: open.map(|(name, _)| name.clone()).collect(),
                repeated: self.around.0 > 0,
                sometimes: self.around.1 > 0,
            });
        }
        if self.here.place == Place::Text {
            self.says();
        }
        match &mut self.here.place {
            Place::Text => {}
            Place::Value {
                name,
                quote: Some(_),
                held,
                valued,
            } => {
                if ADDRESSES.contains(&name.as_str()) && !*valued && !settled(held) {
                    let leads = matches!(
                        (self.here.tag.0.as_str(), name.as_str()),
                        ("img", "src") | ("a", "href")
                    );
                    if !leads || !held.is_empty() || !names_link(&expr) {
                        let name = name.clone();
                        self.address(name, at);
                        return;
                    }
                    let start = node_span(self.path, expr.syntax()).start;
                    self.out.links.insert(start, name.clone());
                }
                if SHARES.contains(&name.as_str()) {
                    if *valued || !held.is_empty() {
                        let name = name.clone();
                        self.not_a_number(name, at);
                        return;
                    }
                    let start = node_span(self.path, expr.syntax()).start;
                    self.out.links.insert(start, name.clone());
                }
                *valued = true;
                if !ALOUD.contains(&name.as_str()) {
                    self.out
                        .plain
                        .insert(node_span(self.path, expr.syntax()).start);
                }
            }
            _ => self.report(
                "A value can't be here in the HTML".to_string(),
                at,
                "not in text or in quotes",
                "A value is text: it never chooses an element or an attribute, and a browser needs quotes to know where it ends.",
                "Write it between tags, or between the quotes of an attribute, such as `data-id=\"{{ data.id }}\"`".to_string(),
            ),
        }
    }

    fn text(&mut self, text: &str, start: usize) {
        for (index, c) in text.char_indices() {
            if self.broken {
                return;
            }
            self.step(c, start + index);
        }
    }

    fn step(&mut self, c: char, at: usize) {
        let space = c.is_ascii_whitespace();
        match self.here.place.clone() {
            Place::Text => {
                if c == '<' {
                    self.here.place = Place::Opened;
                    self.here.tag = (String::new(), at, false);
                    return;
                }
                if !space {
                    self.says();
                }
                if !space && self.here.open.is_empty() && self.out.loose.is_none() {
                    self.out.loose = Some(self.span(at, at + c.len_utf8()));
                }
            }
            Place::Opened => match c {
                '/' => {
                    self.here.place = Place::Tag {
                        closing: true,
                        name: String::new(),
                    }
                }
                '!' => {
                    self.here.place = Place::Comment {
                        held: String::new(),
                    }
                }
                '?' => {
                    let at = self.span(self.here.tag.1, at + 1);
                    self.report(
                        "This isn't HTML".to_string(),
                        at,
                        "not an element",
                        "A browser would drop everything up to the next `>`.",
                        "Remove it, or write `&lt;` for a `<` people see".to_string(),
                    );
                }
                c if c.is_ascii_alphabetic() => {
                    self.here.place = Place::Tag {
                        closing: false,
                        name: c.to_ascii_lowercase().to_string(),
                    }
                }
                // Text, as a browser takes it.
                '<' => self.here.tag.1 = at,
                _ => self.here.place = Place::Text,
            },
            Place::Tag { closing, mut name } => {
                if space || c == '>' || c == '/' {
                    if closing {
                        self.here.tag.0 = name;
                        self.here.place = Place::Inside {
                            closing: true,
                            apart: true,
                        };
                    } else {
                        self.tag_named();
                    }
                    if !self.broken {
                        self.step(c, at);
                    }
                } else if c.is_ascii_alphanumeric() || c == '-' || c == ':' {
                    name.push(c.to_ascii_lowercase());
                    self.here.place = Place::Tag { closing, name };
                } else {
                    let at = self.span(self.here.tag.1, at + c.len_utf8());
                    self.report(
                        "This isn't an element's name".to_string(),
                        at,
                        "not a name",
                        "An element's name is letters, digits and hyphens.",
                        "Correct the name, or write `&lt;` for a `<` people see".to_string(),
                    );
                }
            }
            Place::Inside { closing, apart } => {
                if space {
                    self.here.place = Place::Inside {
                        closing,
                        apart: true,
                    };
                } else if c == '>' {
                    self.tag_ended(closing, at + 1);
                } else if c == '/' && !closing {
                    self.here.tag.2 = true;
                    self.here.place = Place::Inside {
                        closing,
                        apart: true,
                    };
                } else if closing
                    || !apart
                    || self.here.tag.2
                    || matches!(c, '"' | '\'' | '<' | '=')
                {
                    let at = self.span(at, at + c.len_utf8());
                    self.report(
                        "This can't be here in a tag".to_string(),
                        at,
                        "not an attribute",
                        "A tag is its name and its attributes, each `name=\"value\"` with a space before it.",
                        "Put a space before the attribute, or remove this".to_string(),
                    );
                } else {
                    self.here.place = Place::Attribute {
                        name: c.to_ascii_lowercase().to_string(),
                        ended: false,
                    };
                }
            }
            Place::Attribute { mut name, ended } => {
                if c == '=' {
                    self.here.place = Place::Equals { name };
                } else if space {
                    self.here.place = Place::Attribute { name, ended: true };
                } else if ended || c == '>' || c == '/' {
                    self.attribute_ended();
                    if let Place::Inside { apart, .. } = &mut self.here.place {
                        *apart = ended;
                    }
                    if !self.broken {
                        self.step(c, at);
                    }
                } else {
                    name.push(c.to_ascii_lowercase());
                    self.here.place = Place::Attribute { name, ended };
                }
            }
            Place::Equals { name } => {
                if space {
                    return;
                }
                let quote = matches!(c, '"' | '\'').then_some(c);
                self.begun = at + usize::from(quote.is_some());
                if quote.is_none() && matches!(c, '>' | '<' | '=' | '`') {
                    let at = self.span(at, at + 1);
                    self.report(
                        format!("`{name}` has no value"),
                        at,
                        "expected its value",
                        "`=` is followed by the attribute's value, in quotes.",
                        format!("Write `{name}=\"...\"`, or remove the `=`"),
                    );
                    return;
                }
                self.here.place = Place::Value {
                    name,
                    quote,
                    held: String::new(),
                    valued: false,
                };
                if quote.is_none() {
                    self.step(c, at);
                }
            }
            Place::Value {
                name,
                quote,
                mut held,
                valued,
            } => {
                let ends = match quote {
                    Some(quote) => c == quote,
                    None => space || c == '>',
                };
                if ends {
                    self.attribute_ended();
                    if quote.is_none() && !self.broken {
                        self.step(c, at);
                    }
                    return;
                }
                held.push(c);
                self.here.place = Place::Value {
                    name,
                    quote,
                    held,
                    valued,
                };
            }
            Place::Comment { mut held } => {
                held.push(c);
                let started = held.len() <= 2;
                let early = held.starts_with("-->") || held.starts_with("--->");
                if (started && !"--".starts_with(held.as_str())) || early {
                    let at = self.span(self.here.tag.1, at + 1);
                    self.report(
                        "This isn't a comment".to_string(),
                        at,
                        "not `<!-- ... -->`",
                        "A browser would drop everything up to the next `>`.",
                        "Write `<!-- ... -->`, or remove it".to_string(),
                    );
                    return;
                }
                if held.len() > 4 && (held.ends_with("-->") || held.ends_with("--!>")) {
                    self.here.place = Place::Text;
                    return;
                }
                self.here.place = Place::Comment { held };
            }
        }
    }

    /// An element's name has been read.
    fn tag_named(&mut self) {
        let Place::Tag { name, .. } = &self.here.place else {
            return;
        };
        let name = name.clone();
        let start = self.here.tag.1;
        let at = self.span(start, start + 1 + name.len());
        if let Some((_, why)) = REFUSED
            .iter()
            .find(|(names, _)| names.contains(&name.as_str()))
        {
            self.report(
                format!("A component's template can't have a `<{name}>`"),
                at,
                "not in a component",
                why,
                format!("Remove the `<{name}>`"),
            );
            return;
        }
        if let Some((outer, _)) = self.here.open.last()
            && outer == "textarea"
        {
            self.report(
                "A `<textarea>` holds only text".to_string(),
                at,
                "read as text",
                "A browser shows the tags in it as they are written.",
                "Close the `</textarea>` first, or write `&lt;`".to_string(),
            );
            return;
        }
        self.here.tag.0 = name;
        self.here.place = Place::Inside {
            closing: false,
            apart: false,
        };
    }

    /// An attribute has been read, and its value when it has one.
    fn attribute_ended(&mut self) {
        let (name, quote, value) = match &self.here.place {
            Place::Attribute { name, .. } => (name.clone(), None, None),
            Place::Value {
                name,
                held,
                valued,
                quote,
            } => (name.clone(), *quote, Some((held.clone(), *valued))),
            _ => return,
        };
        self.here.place = Place::Inside {
            closing: false,
            apart: false,
        };
        let at = self.span(self.here.tag.1, self.here.tag.1 + 1 + self.here.tag.0.len());
        if let Some(why) = refused_attribute(&name) {
            self.report(
                format!("A component's template can't have `{name}=`"),
                at,
                "on this element",
                why,
                format!("Remove `{name}=`"),
            );
            return;
        }
        let (held, valued) = value.clone().unwrap_or_default();
        self.attributes.push(Attribute {
            name: name.clone(),
            held,
            valued,
        });
        self.sized |= name == "width" || name == "height";
        let Some((held, valued)) = value else {
            return;
        };
        if SHARES.contains(&name.as_str()) {
            let number = held.parse::<f64>().is_ok_and(|held| held >= 0.0);
            if valued != held.is_empty() || (!valued && !number) {
                self.not_a_number(name, at);
                return;
            }
            self.out.shares = true;
        }
        if name == "tabindex" && !valued && held.trim().parse::<u32>().is_ok_and(|held| held > 0) {
            self.report(
                format!("`tabindex=\"{held}\"` moves this ahead of the whole page"),
                at,
                "out of turn",
                "Someone using a keyboard would come to it before the menu and everything above it.",
                "Write `tabindex=\"0\"`, and put it where it should be come to".to_string(),
            );
            return;
        }
        if name == "data-motion" {
            if valued || !MOTIONS.contains(&held.as_str()) {
                let near = nearest(&held, MOTIONS).unwrap_or("rise");
                self.report(
                    format!("Jadpo has no movement called `{held}`"),
                    at,
                    "on this element",
                    "`data-motion` is `fade`, `rise` or `slip`, for something arriving, `grow` for what `--share` sizes, or `count` for a number whose digits roll. Any other movement is written in `app.css`.",
                    format!("Write `data-motion=\"{near}\"`"),
                );
                return;
            }
            self.counts = held == "count";
            self.out.motions.insert(held);
            return;
        }
        // A name alone: any other address starts with a `/` or its scheme.
        let file = !held.is_empty() && !held.starts_with(['/', '#', '?']) && !held.contains(':');
        if name == "src" && self.here.tag.0 == "img" && !valued && file {
            let at = self.span(self.begun, self.begun + held.len());
            self.shown.push(Shown {
                name: held,
                at,
                sized: quote,
                lazy: false,
            });
            return;
        }
        if ADDRESSES.contains(&name.as_str()) && !valued && !written_out(&held) {
            self.report(
                format!("`{name}` isn't an address a page leads to"),
                at,
                "on this element",
                "A link is to a page of the app, or to another site over `https`.",
                "Write `/<path>` or `https://...`".to_string(),
            );
            return;
        }
        if name == "name" && held.starts_with('_') {
            self.report(
                format!("`{held}` is a name of Jadpo's own"),
                at,
                "on this element",
                "Jadpo's page script finds what a page sends by names that start with `_`.",
                "Start the name with a letter".to_string(),
            );
            return;
        }
        if name == "class" {
            self.out
                .classes
                .extend(held.split_ascii_whitespace().map(str::to_string));
        }
    }

    fn tag_ended(&mut self, closing: bool, end: usize) {
        self.here.place = Place::Text;
        let (name, start, alone) = std::mem::take(&mut self.here.tag);
        let at = self.span(start, end);
        let (sized, counts) = (
            std::mem::take(&mut self.sized),
            std::mem::take(&mut self.counts),
        );
        let attributes = std::mem::take(&mut self.attributes);
        let lazy = attributes
            .iter()
            .any(|held| held.name == "loading" && held.held.eq_ignore_ascii_case("lazy"));
        if !closing {
            let element = Element {
                name: name.clone(),
                start,
                at: at.clone(),
                attributes,
                within: self.innermost(),
                says: false,
            };
            let (within, described) = (element.within, element.described());
            self.elements.push(element);
            if described {
                read_aloud::says(&mut self.elements, within);
            }
        }
        self.out
            .pictures
            .extend(self.shown.drain(..).map(|shown| Shown {
                lazy,
                sized: shown.sized.filter(|_| !sized),
                ..shown
            }));
        if !closing && self.counting.is_some() {
            self.report(
                format!("A `<{name}>` is inside a number that rolls"),
                at,
                "not text",
                "`data-motion=\"count\"` rolls each digit of a number, so the element with it holds the number and nothing else.",
                "Give `data-motion=\"count\"` to an element around the number alone".to_string(),
            );
            return;
        }
        if closing && self.counting == Some(self.here.open.len()) {
            self.counting = None;
        }
        if !closing {
            if self.here.open.is_empty() {
                let sometimes = self.around != (0, 0);
                self.out
                    .outermost
                    .push((name.clone(), at.clone(), sometimes));
            }
            let drawn = self
                .here
                .open
                .iter()
                .any(|(outer, _)| outer == "svg" || outer == "math");
            if VOID.contains(&name.as_str()) || (alone && drawn) {
                return;
            }
            if alone {
                self.report(
                    format!("`<{name}/>` isn't closed"),
                    at,
                    "a browser ignores the `/`",
                    "A browser would put everything after it inside it.",
                    format!("Write `<{name}></{name}>`"),
                );
                return;
            }
            self.here.open.push((name, start));
            if counts {
                self.counting = Some(self.here.open.len());
            }
            return;
        }
        let Some(outer) = self.here.open.iter().rposition(|(open, _)| *open == name) else {
            self.report(
                format!("`</{name}>` closes nothing opened here"),
                at,
                "not what is open",
                "The template is written inside the page's own elements, so it closes only what it opened, in the same `{{ if }}` or `{{ for }}`.",
                format!("Remove the `</{name}>`"),
            );
            return;
        };
        let inside = self.here.open.split_off(outer);
        if let Some((open, start)) = inside.get(1..).and_then(<[_]>::last) {
            self.unclosed(open, *start);
        }
    }

    fn unclosed(&mut self, name: &str, start: usize) {
        let at = self.span(start, start + 1 + name.len());
        self.report(
            format!("`<{name}>` is never closed"),
            at,
            "opened here",
            "What comes after it in the page would be inside it.",
            format!("Add `</{name}>` where it ends"),
        );
    }

    /// The end of the template: everything is closed.
    fn end(&mut self, length: usize) {
        if self.broken {
            return;
        }
        if !matches!(self.here.place, Place::Text | Place::Opened) {
            let start = self.here.tag.1;
            let at = self.span(start, length.min(start + 1));
            self.report(
                "This is never finished".to_string(),
                at,
                "a tag or a comment with no end",
                "What comes after the template in the page would be read as part of it.",
                "Add the `>` that ends it".to_string(),
            );
        } else if let Some((name, start)) = self.here.open.last().cloned() {
            self.unclosed(&name, start);
        }
    }
}

/// Whether two places are the same to what comes after, whatever was
/// written between them.
fn same(a: &Here, b: &Here) -> bool {
    if a.open != b.open {
        return false;
    }
    match (&a.place, &b.place) {
        (Place::Text, Place::Text) => true,
        (Place::Inside { closing: a, .. }, Place::Inside { closing: b, .. }) => a == b,
        (
            Place::Value {
                name: a, quote: p, ..
            },
            Place::Value {
                name: b, quote: q, ..
            },
        ) => a == b && p == q,
        _ => false,
    }
}
