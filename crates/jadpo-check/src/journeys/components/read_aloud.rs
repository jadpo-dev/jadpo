//! What someone who can't see a component is told of it (area 22, "Made for
//! everyone"; chunk PG19): each picture, each answer and each thing to press
//! in its template has words, a screen reader's or a sighted person's.
//! Jadpo names what it draws itself; only the app can name what it writes.

use jadpo_diag::{Diagnostic, Span, rule};

/// An element of a template, as far as its name goes.
#[derive(Clone, Debug)]
pub struct Element {
    pub name: String,
    /// Where its tag starts, and the tag.
    pub start: usize,
    pub at: Span,
    pub attributes: Vec<Attribute>,
    /// The element it is in, by its place among them all.
    pub within: Option<usize>,
    /// Whether it has text that is read out, or a picture that is described.
    pub says: bool,
}

/// An attribute: its name, what is written in it, and whether a value is
/// too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    pub name: String,
    pub held: String,
    pub valued: bool,
}

impl Element {
    fn attribute(&self, name: &str) -> Option<&Attribute> {
        self.attributes.iter().find(|held| held.name == name)
    }

    /// Whether the attribute `name` says something.
    fn has(&self, name: &str) -> bool {
        self.attribute(name)
            .is_some_and(|held| held.valued || !held.held.trim().is_empty())
    }

    fn is(&self, name: &str, value: &str) -> bool {
        self.attribute(name)
            .is_some_and(|held| !held.valued && held.held.eq_ignore_ascii_case(value))
    }

    /// Whether nobody meets it, or not until the script shows it and may
    /// name it.
    fn hidden(&self) -> bool {
        self.attribute("hidden").is_some() || self.is("aria-hidden", "true")
    }

    fn has_label(&self) -> bool {
        ["aria-label", "aria-labelledby", "title"]
            .iter()
            .any(|name| self.has(name))
    }

    /// What it says itself, to whatever it is in.
    pub fn described(&self) -> bool {
        self.has("aria-label") || (self.name == "img" && self.has("alt"))
    }
}

/// Marks element `at` and those around it as having something that is read
/// out, up to one that hides what is in it.
pub fn says(elements: &mut [Element], mut at: Option<usize>) {
    while let Some(element) = at.and_then(|at| elements.get_mut(at)) {
        if element.hidden() {
            return;
        }
        element.says = true;
        at = element.within;
    }
}

/// What in `elements` has no words.
pub fn unnamed(elements: &[Element]) -> Vec<Diagnostic> {
    elements
        .iter()
        .filter(|element| !hidden(elements, element))
        .filter_map(|element| problem(elements, element))
        .collect()
}

fn around<'e>(
    elements: &'e [Element],
    element: &'e Element,
) -> impl Iterator<Item = &'e Element> + 'e {
    std::iter::successors(Some(element), |held| {
        held.within.and_then(|at| elements.get(at))
    })
}

fn hidden(elements: &[Element], element: &Element) -> bool {
    around(elements, element).any(Element::hidden)
}

fn problem(elements: &[Element], element: &Element) -> Option<Diagnostic> {
    let kind = element.attribute("type");
    let kind = kind.map_or("", |held| held.held.as_str());
    let refused = |message: String, label: &str, reason: &str, next: String| {
        Diagnostic::new(&rule::COMPONENT_NAME_MISSING, message)
            .at(element.at.clone(), label.to_string())
            .reason(reason)
            .next(next)
    };
    match element.name.as_str() {
        "img" => {
            let left = element.is("role", "presentation") || element.is("role", "none");
            let described = element.attribute("alt").is_some() || element.has_label();
            (!described && !left).then(|| {
                refused(
                    "This picture says nothing to someone who can't see it".to_string(),
                    "no `alt`",
                    "A screen reader reads `alt` out. Without one it reads the file's name, or nothing.",
                    "Add `alt=\"{{ words.<name> }}\"`, or `alt=\"\"` when the picture only decorates".to_string(),
                )
            })
        }
        // A button that sends has the browser's own word on it.
        "input" if ["hidden", "submit", "reset"].contains(&kind) => None,
        "input" if kind == "button" => {
            (!element.has("value") && !element.has_label()).then(|| pressed(&refused, "input"))
        }
        "input" if kind == "image" => {
            (!element.has("alt") && !element.has_label()).then(|| pressed(&refused, "input"))
        }
        name @ ("input" | "select" | "textarea" | "meter" | "progress") => {
            let id = element.attribute("id");
            let named = element.has_label()
                || around(elements, element).any(|held| held.name == "label" && held.says)
                || elements.iter().any(|held| {
                    held.name == "label"
                        && held.says
                        && held.attribute("for").is_some_and(|to| {
                            id.is_some_and(|id| (&to.held, to.valued) == (&id.held, id.valued))
                        })
                });
            (!named).then(|| {
                refused(
                    format!("Nothing says what this `<{name}>` is for"),
                    "no label",
                    "A screen reader reads out an answer's label when someone comes to it. A `placeholder` isn't one: it goes as they type.",
                    "Put it in a `<label>` with its words, or add `aria-label=\"{{ words.<name> }}\"`".to_string(),
                )
            })
        }
        "a" if element.attribute("href").is_none() => None,
        name @ ("a" | "button" | "summary") => {
            (!element.says && !element.has_label()).then(|| pressed(&refused, name))
        }
        _ => None,
    }
}

fn pressed(refused: &dyn Fn(String, &str, &str, String) -> Diagnostic, name: &str) -> Diagnostic {
    refused(
        format!("This `<{name}>` has no words"),
        "nothing to read out",
        "A screen reader would say only that there is something to press. An icon with no words may puzzle everyone else too.",
        "Write what it does inside it, or add `aria-label=\"{{ words.<name> }}\"`".to_string(),
    )
}
