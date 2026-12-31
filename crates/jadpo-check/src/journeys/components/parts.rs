//! A part of Jadpo's own that a component draws in its place (area 22,
//! "Changing how a card is drawn"): `replaces: Part.card` draws each record
//! of its `takes:` type wherever a page lists it as a card. Its template
//! says where the pieces Jadpo still draws go, each as `{{ jadpo.<piece> }}`.

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, nearest, rule};
use jadpo_graph::Key;
use jadpo_syntax::ast::{self, AstNode};

use super::super::general::{Listing, Shows};
use super::super::{Reader, journeys_in, models, pages_in};
use super::{ComponentModel, ComponentRead, reads};
use crate::lookups::Name;
use crate::tree;

/// What `replaces:` names.
pub const CARD: &str = "Part.card";

/// The pieces of a card Jadpo draws, and what each is.
pub const PIECES: [(&str, &str); 7] = [
    ("photo", "its picture"),
    ("name", "what it is called, which opens its page"),
    ("say", "the text under that"),
    ("price", "what it costs"),
    ("facts", "the fields its page shows"),
    ("rows", "the list a board's card holds"),
    ("buttons", "what can be done with it"),
];

/// Elements a piece never goes in: what it holds would end them, or be read
/// as something else.
const NEVER: [&str; 22] = [
    "p", "a", "button", "label", "summary", "select", "option", "textarea", "svg", "math", "table",
    "thead", "tbody", "tr", "ul", "ol", "dl", "pre", "h2", "h3", "h4", "span",
];

/// Whether the piece `name` may be in an element called `outer`: a name is
/// a link or a phrase, so it may be in what holds text.
fn fits(name: &str, outer: &str) -> bool {
    !NEVER.contains(&outer) || (name == "name" && ["h2", "h3", "h4", "p", "span"].contains(&outer))
}

/// The name a template's callable is given a piece by, which no declaration
/// can take.
pub fn piece_param(piece: &str) -> String {
    format!("jadpo.{piece}")
}

/// One place a template puts a piece.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub name: String,
    pub at: jadpo_diag::Span,
    /// Whether it is in an attribute rather than between tags.
    pub quoted: bool,
    /// The elements it is in, outermost first.
    pub inside: Vec<String>,
    /// Whether it is in a `for`, and in an `if`.
    pub repeated: bool,
    pub sometimes: bool,
}

/// The piece `expr` names, when it names one.
pub(super) fn named(expr: &ast::Expr) -> Option<String> {
    let ast::Expr::FieldExpr(field) = expr else {
        return None;
    };
    let Some(ast::Expr::NameRef(owner)) = field.expr() else {
        return None;
    };
    (tree::name_ref_text(&owner)? == "jadpo")
        .then(|| tree::name_ref_text(&field.name_ref()?))
        .flatten()
}

/// The pieces a template puts somewhere, each once, in the order its
/// callable is given them after its words.
pub fn pieces(read: &ComponentRead) -> Vec<&str> {
    let mut names: Vec<&str> = read
        .drawn
        .pieces
        .iter()
        .map(|piece| piece.name.as_str())
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// A list drawn as cards.
struct Cards {
    /// What each card is, and the route that lists them.
    item: String,
    route: String,
    /// The page they are on.
    page: String,
    buttons: bool,
    rows: bool,
}

/// Every list the app's pages draw as cards. A list with two or more fields
/// beside each name, and no `layout:`, is a table.
fn cards(db: &dyn Db, project: Project) -> Vec<Cards> {
    let mut out = Vec::new();
    let mut add = |page: &str, route: &str, rows: &Listing, table: bool| {
        if !table || rows.facts.len() < 2 {
            out.push(Cards {
                item: rows.item.clone(),
                route: route.to_string(),
                page: page.to_string(),
                buttons: !rows.buttons.is_empty(),
                rows: false,
            });
        }
    };
    let mut boards = Vec::new();
    for page in models(db, project) {
        let load = page.load.as_deref().unwrap_or_default();
        match &page.shows {
            Shows::Record {
                rows: Some(rows), ..
            } => add(&page.name, load, rows, true),
            Shows::List { rows, .. } => {
                let table = page.layout.is_none() && page.written_by.is_none();
                add(&page.name, load, rows, table);
            }
            Shows::Board(board) => {
                if let Some(rows) = &board.rows {
                    add(&page.name, load, rows, false);
                }
                boards.push(Cards {
                    item: board.item.clone(),
                    route: load.to_string(),
                    page: page.name.clone(),
                    buttons: !board.buttons.is_empty(),
                    rows: board.rows.is_some(),
                });
            }
            Shows::Words { sections } => {
                for section in sections {
                    if let Some((route, rows)) = &section.list {
                        add(&page.name, route, rows, !section.row);
                    }
                }
            }
            Shows::Record { rows: None, .. } | Shows::Drawn { .. } => {}
        }
    }
    let journeys = project.files(db).iter();
    for journey in journeys
        .flat_map(|file| journeys_in(db, project, *file))
        .filter_map(|read| read.model.as_ref())
    {
        if let Some(rows) = &journey.rows {
            add(&journey.name, &journey.load, rows, true);
        }
    }
    out.extend(boards);
    out
}

/// The component that draws each `item` as a card, when one does.
pub fn card_of<'db>(db: &'db dyn Db, project: Project, item: &str) -> Option<&'db ComponentRead> {
    reads(db, project).find(|read| {
        read.model
            .as_ref()
            .is_some_and(|model| model.replaces_card && model.item == item)
    })
}

/// The key of the template of each part drawn on a page whose route is
/// `served`.
pub(super) fn drawn_by(db: &dyn Db, project: Project, served: &dyn Fn(&str) -> bool) -> Vec<Key> {
    let cards = cards(db, project);
    reads(db, project)
        .filter_map(|read| Some((read.model.as_ref()?, read.template.as_ref()?)))
        .filter(|(model, _)| {
            model.replaces_card
                && cards
                    .iter()
                    .any(|card| card.item == model.item && served(&card.route))
        })
        .filter_map(|(_, path)| {
            let path = Name::new(db, path.clone());
            crate::types::template_body(db, project, path).key.clone()
        })
        .collect()
}

/// Whether every page and journey reads, so what lists a type is known.
fn all_read(db: &dyn Db, project: Project) -> bool {
    project.files(db).iter().all(|file| {
        let mut pages = pages_in(db, project, *file).iter();
        let mut journeys = journeys_in(db, project, *file).iter();
        pages.all(|page| page.model.is_some()) && journeys.all(|read| read.model.is_some())
    })
}

/// What is wrong with the parts beyond one file: two for one type, one that
/// no page draws, and one that leaves out what a page's cards need.
pub(super) fn problems(db: &dyn Db, project: Project, out: &mut Vec<Diagnostic>) {
    let parts: Vec<(&ComponentRead, &ComponentModel)> = reads(db, project)
        .filter_map(|read| Some((read, &**read.model.as_ref()?)))
        .filter(|(_, model)| model.replaces_card)
        .collect();
    if parts.is_empty() {
        return;
    }
    let cards = cards(db, project);
    let all = all_read(db, project);
    for (at, (read, model)) in parts.iter().enumerate() {
        let item = &model.item;
        if let Some((first, _)) = parts.iter().take(at).find(|(_, held)| held.item == *item) {
            out.push(
                Diagnostic::new(
                    &rule::COMPONENT_DECLARATION_INVALID,
                    format!("`{}` and `{}` both draw `{item}`", first.name, read.name),
                )
                .at(read.at.clone(), "the second")
                .also(first.at.clone(), "the first")
                .reason("A component with `replaces:` is used wherever its type is listed, so a type has one at most.")
                .next("Remove one, or give the two lists `Output`s of their own"),
            );
            continue;
        }
        let mut used = cards.iter().filter(|card| card.item == *item).peekable();
        if used.peek().is_none() {
            if all {
                out.push(
                    Diagnostic::new(
                        &rule::COMPONENT_UNUSED,
                        format!("No page lists `{item}` as cards"),
                    )
                    .at(read.at.clone(), "drawn nowhere")
                    .reason(format!("A component with `replaces: {CARD}` draws each record of its type wherever a page lists them as cards. A list that shows two or more fields of each and has no `layout:` is a table."))
                    .next(format!(
                        "Give the page that lists `{item}` `layout: Layout.grid`, or remove `{}`",
                        read.name
                    )),
                );
            }
            continue;
        }
        if !read.drawn.problems.is_empty() {
            continue;
        }
        let puts = pieces(read);
        for (piece, what) in [("buttons", "buttons"), ("rows", "a list in each card")] {
            let mut needs = cards.iter().filter(|card| {
                card.item == *item
                    && match piece {
                        "rows" => card.rows,
                        _ => card.buttons,
                    }
            });
            if let Some(card) = needs.next().filter(|_| !puts.contains(&piece)) {
                out.push(
                    Diagnostic::new(
                        &rule::COMPONENT_TEMPLATE_INVALID,
                        format!("`{}` leaves out the {piece} of `{}`", read.name, card.page),
                    )
                    .at(read.at.clone(), "nowhere to put them")
                    .reason(format!("`{}` has {what}, and Jadpo draws them where the template says.", card.page))
                    .next(format!("Write `{{{{ jadpo.{piece} }}}}` in its template, outside any `{{{{ if }}}}`")),
                );
            }
        }
    }
}

impl Reader<'_> {
    /// `replaces: Part.card`; true once it says so.
    pub(super) fn replaces(&mut self, member: &ast::Member, key: jadpo_diag::Span) -> bool {
        let value = member.value();
        let written = value.as_ref().map(|value| tree::written(value.syntax()));
        if written.as_deref() == Some(CARD) {
            return true;
        }
        let at = value.as_ref().map_or(key, |value| self.span(value));
        self.report(
            &rule::COMPONENT_DECLARATION_INVALID,
            format!("`replaces:` is `{CARD}`"),
            (at, "not a part"),
            "A card, as a page's list or board draws one, is the only part of Jadpo's own that a component can draw instead for now.",
            format!("Write `replaces: {CARD}`, or remove `replaces:` and name the component in a page's `component:`"),
        );
        false
    }

    /// Where `read`'s template puts the pieces of what it `replaces`.
    pub(super) fn pieces(&mut self, read: &ComponentRead, replaces: bool) {
        let held = &read.drawn.pieces;
        for (at, piece) in held.iter().enumerate() {
            let name = &piece.name;
            let found = PIECES.iter().any(|(known, _)| known == name);
            let problem = if !replaces {
                Some((
                    format!("`jadpo.{name}` is for a component with `replaces:`"),
                    "nothing of Jadpo's here",
                    "Jadpo draws the pieces of a card for a component that draws one in its place. This component is a part of a page of its own.".to_string(),
                    "Write it out from `data`".to_string(),
                ))
            } else if !found {
                let names = PIECES.map(|(name, _)| name);
                let near = nearest(name, names).unwrap_or("name");
                let listed: Vec<String> = PIECES
                    .iter()
                    .map(|(name, what)| format!("`jadpo.{name}`, {what}"))
                    .collect();
                Some((
                    format!("A card has no piece called `{name}`"),
                    "not a piece",
                    format!("The pieces are {}.", crate::and_list(&listed)),
                    format!("Write `{{{{ jadpo.{near} }}}}`"),
                ))
            } else if piece.quoted {
                Some((
                    format!("`jadpo.{name}` can't be in an attribute"),
                    "in quotes",
                    "A piece is HTML, which goes between tags.".to_string(),
                    "Put it between tags, or write a field of `data` here".to_string(),
                ))
            } else if let Some(outer) = piece.inside.iter().find(|outer| !fits(name, outer)) {
                Some((
                    format!("`jadpo.{name}` can't be in a `<{outer}>`"),
                    "in the wrong element",
                    "It may hold paragraphs, links and forms, which a browser would move out of this element, or which can't be used inside it.".to_string(),
                    "Put it in a `<div>`".to_string(),
                ))
            } else if piece.repeated || held.iter().take(at).any(|other| other.name == *name) {
                Some((
                    format!("`jadpo.{name}` is written more than once"),
                    "written again",
                    "A piece can hold forms and names that a page has once.".to_string(),
                    "Write it once, outside any `{{ for }}`".to_string(),
                ))
            } else if piece.sometimes && ["name", "buttons", "rows"].contains(&name.as_str()) {
                Some((
                    format!("`jadpo.{name}` is only sometimes there"),
                    "in an `if`",
                    "It is how someone opens the record or does something with it, so every card has it.".to_string(),
                    "Write it outside the `{{ if }}`".to_string(),
                ))
            } else {
                None
            };
            if let Some((message, label, reason, next)) = problem {
                self.report(
                    &rule::COMPONENT_TEMPLATE_INVALID,
                    message,
                    (piece.at.clone(), label),
                    &reason,
                    next,
                );
                return;
            }
        }
        if replaces && read.template.is_some() && !held.iter().any(|piece| piece.name == "name") {
            self.report(
                &rule::COMPONENT_TEMPLATE_INVALID,
                format!("`{}` leaves out its records' names", read.name),
                (read.at.clone(), "no `{{ jadpo.name }}`"),
                "The name is what opens the record's page, and what a screen reader says the card is.",
                "Write `{{ jadpo.name }}` in its template",
            );
        }
    }
}
