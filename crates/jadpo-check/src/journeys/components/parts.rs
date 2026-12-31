//! A part of Jadpo's own that a component draws in its place (area 22,
//! "Changing how a part is drawn"): `replaces: Part.card` draws each record
//! of its `takes:` type wherever a page lists it as a card, and so on for
//! each [`Part`]. Its template says where the pieces Jadpo still draws go,
//! each as `{{ jadpo.<piece> }}`.

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_graph::Key;
use jadpo_syntax::ast::{self, AstNode};

use super::super::general::{Listing, Shows};
use super::super::{
    Reader, asked_type, every_journey, has_site, journeys_in, models, pages_in, site,
};
use super::{ComponentModel, ComponentRead, reads};
use crate::lookups::{Lookup, Name};
use crate::tree;
use crate::types::{Ty, TypeView};

/// What a component can draw in place of Jadpo's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// A record in a list, a grid or a board.
    Card,
    /// A record in a table.
    Row,
    /// The top of every page.
    Header,
    /// The foot of every page.
    Footer,
    /// What something costs, and what it did.
    Price,
    /// One of an enum's values.
    Tag,
}

/// A piece of Jadpo's own, and what it is.
type Known = (&'static str, &'static str);

impl Part {
    pub const ALL: [Part; 6] = [
        Part::Card,
        Part::Row,
        Part::Header,
        Part::Footer,
        Part::Price,
        Part::Tag,
    ];

    /// How `replaces:` names it.
    pub fn written(self) -> &'static str {
        match self {
            Part::Card => "Part.card",
            Part::Row => "Part.row",
            Part::Header => "Part.header",
            Part::Footer => "Part.footer",
            Part::Price => "Part.price",
            Part::Tag => "Part.tag",
        }
    }

    pub(super) fn noun(self) -> &'static str {
        match self {
            Part::Card => "a card",
            Part::Row => "a row",
            Part::Header => "a header",
            Part::Footer => "a footer",
            Part::Price => "a price",
            Part::Tag => "a tag",
        }
    }

    /// As a sentence starts with it.
    pub(super) fn called(self) -> &'static str {
        match self {
            Part::Card => "A card",
            Part::Row => "A row",
            Part::Header => "A header",
            Part::Footer => "A footer",
            Part::Price => "A price",
            Part::Tag => "A tag",
        }
    }

    pub(super) fn many(self) -> &'static str {
        match self {
            Part::Card => "cards",
            Part::Row => "a table's rows",
            Part::Header => "the top of every page",
            Part::Footer => "the foot of every page",
            Part::Price => "prices",
            Part::Tag => "tags",
        }
    }

    /// Whether its template is given something.
    pub fn takes(self) -> bool {
        matches!(self, Part::Card | Part::Row | Part::Tag)
    }

    /// The pieces of it Jadpo draws, and what each is. A row also has each
    /// field its table shows, by the field's own name.
    pub fn pieces(self) -> &'static [Known] {
        match self {
            Part::Card => &[
                ("photo", "its picture"),
                ("name", "what it is called, which opens its page"),
                ("say", "the text under that"),
                ("price", "what it costs"),
                ("facts", "the fields its page shows"),
                ("rows", "the list a board's card holds"),
                ("buttons", "what can be done with it"),
            ],
            Part::Row => &[
                ("photo", "its picture"),
                ("name", "what it is called, which opens its page"),
                ("say", "the text under that"),
                ("price", "what it costs"),
                ("buttons", "what can be done with it"),
            ],
            Part::Header => &[
                ("name", "what the site is called, which leads home"),
                ("search", "the box to search in"),
                ("links", "the links, behind a menu on a narrow screen"),
            ],
            Part::Footer => &[
                ("links", "the links"),
                ("languages", "the languages a reader can pick"),
            ],
            Part::Price => &[
                ("now", "what it costs"),
                ("was", "what it cost before, when that was more"),
            ],
            Part::Tag => &[("name", "what the value is called")],
        }
    }

    /// The pieces every one of it has, whatever its pages hold, and why.
    fn needs(self) -> Option<(&'static str, &'static str, &'static str)> {
        match self {
            Part::Card | Part::Row => Some((
                "name",
                "its records' names",
                "The name is what opens the record's page, and what a screen reader says it is.",
            )),
            Part::Header => Some((
                "name",
                "the site's name",
                "The name says whose site it is, and leads to its front page.",
            )),
            Part::Price => Some((
                "now",
                "what things cost",
                "A price without it says nothing.",
            )),
            Part::Tag => Some((
                "name",
                "what the value is called",
                "Its words are what says it to someone who can't see its colour.",
            )),
            Part::Footer => None,
        }
    }

    /// Whether `piece` is there however a record is, so never in an `if`.
    fn always(self, piece: &str) -> bool {
        match self {
            Part::Header | Part::Footer => true,
            _ => ["name", "now", "buttons", "rows"].contains(&piece),
        }
    }
}

/// Elements a piece never goes in: what it holds would end them, or be read
/// as something else.
const NEVER: [&str; 22] = [
    "p", "a", "button", "label", "summary", "select", "option", "textarea", "svg", "math", "table",
    "thead", "tbody", "tr", "ul", "ol", "dl", "pre", "h2", "h3", "h4", "span",
];

/// Whether the piece `name` of `part` may be in an element called `outer`:
/// a phrase, or a link, may be in what holds text.
fn fits(part: Part, name: &str, outer: &str) -> bool {
    let phrase = match part {
        Part::Card => name == "name",
        Part::Row => !["photo", "say", "price", "buttons"].contains(&name),
        Part::Header => name == "name",
        Part::Footer => false,
        Part::Price | Part::Tag => true,
    };
    !NEVER.contains(&outer) || (phrase && ["h2", "h3", "h4", "p", "span"].contains(&outer))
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
    pub at: Span,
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

/// A list the app's pages draw.
#[derive(PartialEq, Eq)]
struct Drawn {
    /// Whether each record is a card, or a row of a table.
    part: Part,
    /// What each is, and the route that lists them.
    item: String,
    route: String,
    /// The page they are on.
    page: String,
    buttons: bool,
    rows: bool,
    facts: Vec<String>,
}

/// What the app's pages draw that a component can.
#[derive(Default)]
struct Places {
    lists: Vec<Drawn>,
    /// The fields shown of each type.
    shows: Vec<(String, Vec<String>)>,
    prices: bool,
}

/// Everything the app's pages draw. A list with two or more fields beside
/// each name, and no `layout:`, is a table.
fn places(db: &dyn Db, project: Project) -> Places {
    let mut out = Places::default();
    let mut add = |page: &str, route: &str, rows: &Listing, table: bool| {
        out.prices |= rows.price.is_some();
        out.shows.push((rows.item.clone(), rows.facts.clone()));
        out.lists.push(Drawn {
            part: match table && rows.facts.len() > 1 {
                true => Part::Row,
                false => Part::Card,
            },
            item: rows.item.clone(),
            route: route.to_string(),
            page: page.to_string(),
            buttons: !rows.buttons.is_empty(),
            rows: false,
            facts: rows.facts.clone(),
        });
    };
    let (mut boards, mut shows, mut prices) = (Vec::new(), Vec::new(), false);
    for page in models(db, project) {
        let load = page.load.as_deref().unwrap_or_default();
        match &page.shows {
            Shows::Record {
                output,
                price,
                facts,
                rows,
                ..
            } => {
                prices |= price.is_some();
                shows.push((output.clone(), facts.clone()));
                if let Some(rows) = rows {
                    add(&page.name, load, rows, true);
                }
            }
            Shows::List { rows, .. } => {
                let table = page.layout.is_none() && page.written_by.is_none();
                add(&page.name, load, rows, table);
            }
            Shows::Board(board) => {
                shows.push((board.item.clone(), board.facts.clone()));
                if let Some(rows) = &board.rows {
                    add(&page.name, load, rows, false);
                }
                boards.push(Drawn {
                    part: Part::Card,
                    item: board.item.clone(),
                    route: load.to_string(),
                    page: page.name.clone(),
                    buttons: !board.buttons.is_empty(),
                    rows: board.rows.is_some(),
                    facts: Vec::new(),
                });
            }
            Shows::Words { sections } => {
                for section in sections {
                    if let Some((route, rows)) = &section.list {
                        add(&page.name, route, rows, !section.row);
                    }
                }
            }
            Shows::Drawn { .. } => {}
        }
    }
    for journey in every_journey(db, project) {
        shows.push((journey.output.clone(), journey.facts.clone()));
        if let Some(rows) = &journey.rows {
            add(&journey.name, &journey.load, rows, true);
        }
    }
    out.lists.extend(boards);
    // Most are the same on every platform.
    let mut said: Vec<Drawn> = Vec::new();
    for list in std::mem::take(&mut out.lists) {
        if !said.contains(&list) {
            said.push(list);
        }
    }
    out.lists = said;
    out.shows.extend(shows);
    out.prices |= prices;
    out
}

/// The component that draws `part` of each `item`, when one does; a part
/// that is given nothing is of none.
pub fn part_of<'db>(
    db: &'db dyn Db,
    project: Project,
    part: Part,
    item: &str,
) -> Option<&'db ComponentRead> {
    reads(db, project).find(|read| {
        read.model
            .as_ref()
            .is_some_and(|model| model.replaces == Some(part) && model.item == item)
    })
}

/// The key of the template of each part drawn on a page whose route is
/// `served`. What isn't of one route's records is drawn by whatever serves
/// any.
pub(super) fn drawn_by(db: &dyn Db, project: Project, served: &dyn Fn(&str) -> bool) -> Vec<Key> {
    let parts: Vec<(&ComponentModel, &String)> = reads(db, project)
        .filter_map(|read| Some((&**read.model.as_ref()?, read.template.as_ref()?)))
        .filter(|(model, _)| model.replaces.is_some())
        .collect();
    if parts.is_empty() {
        return Vec::new();
    }
    let lists = places(db, project).lists;
    let any = crate::routes::groups(db, project)
        .routes()
        .any(|(_, held)| served(&held.label()));
    parts
        .into_iter()
        .filter(|(model, _)| match model.replaces {
            Some(part @ (Part::Card | Part::Row)) => lists
                .iter()
                .any(|list| list.part == part && list.item == model.item && served(&list.route)),
            _ => any,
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
/// no page draws, and one that leaves out what its pages have.
pub(super) fn problems(db: &dyn Db, project: Project, out: &mut Vec<Diagnostic>) {
    let parts: Vec<(&ComponentRead, &ComponentModel, Part)> = reads(db, project)
        .filter_map(|read| {
            let model = &**read.model.as_ref()?;
            Some((read, model, model.replaces?))
        })
        .collect();
    if parts.is_empty() {
        return;
    }
    let places = places(db, project);
    let all = all_read(db, project);
    for (at, (read, model, part)) in parts.iter().enumerate() {
        let (item, part) = (&model.item, *part);
        let same = |held: &&(&ComponentRead, &ComponentModel, Part)| {
            held.2 == part && held.1.item == *item
        };
        if let Some((first, ..)) = parts.iter().take(at).find(same) {
            let what = match item.is_empty() {
                true => part.many().to_string(),
                false => format!("`{item}`"),
            };
            out.push(
                Diagnostic::new(
                    &rule::COMPONENT_DECLARATION_INVALID,
                    format!("`{}` and `{}` both draw {what}", first.name, read.name),
                )
                .at(read.at.clone(), "the second")
                .also(first.at.clone(), "the first")
                .reason("A component with `replaces:` is used wherever Jadpo would draw that part, so there is one at most.")
                .next(match part {
                    Part::Card | Part::Row => {
                        "Remove one, or give the two lists `Output`s of their own"
                    }
                    _ => "Remove one",
                }),
            );
            continue;
        }
        if let Some((message, reason, next)) = unused(db, project, &places, (part, item)) {
            if all {
                out.push(
                    Diagnostic::new(&rule::COMPONENT_UNUSED, message)
                        .at(read.at.clone(), "drawn nowhere")
                        .reason(reason)
                        .next(format!("{next}, or remove `{}`", read.name)),
                );
            }
            continue;
        }
        if !read.problems.is_empty() {
            continue;
        }
        match part {
            Part::Card | Part::Row => listed(read, (part, item), &places, out),
            Part::Header | Part::Footer => around(db, project, read, part, out),
            Part::Price | Part::Tag => {}
        }
    }
}

/// Why no page draws `part` of each `item`, and what would; `None` when one
/// does.
fn unused(
    db: &dyn Db,
    project: Project,
    places: &Places,
    (part, item): (Part, &str),
) -> Option<(String, String, String)> {
    let lookup = Lookup::new(db, project);
    let used = match part {
        Part::Card | Part::Row => places
            .lists
            .iter()
            .any(|list| list.part == part && list.item == item),
        Part::Header | Part::Footer => has_site(db, project),
        Part::Price => places.prices,
        Part::Tag => places.shows.iter().any(|(output, facts)| {
            facts.iter().any(|name| {
                matches!(asked_type(&lookup, output, name), Some(Ty::Named(held)) if held == item)
            })
        }),
    };
    let written = part.written();
    (!used).then(|| match part {
        Part::Card => (
            format!("No page lists `{item}` as cards"),
            format!("A component with `replaces: {written}` draws each record of its type wherever a page lists them as cards. A list that shows two or more fields of each and has no `layout:` is a table, whose rows are `{}`.", Part::Row.written()),
            format!("Give the page that lists `{item}` `layout: Layout.grid`"),
        ),
        Part::Row => (
            format!("No page lists `{item}` as a table"),
            format!("A component with `replaces: {written}` draws each record of its type wherever a page lists them as a table, which is a list that shows two or more fields of each and has no `layout:`. Any other list is cards, which are `{}`.", Part::Card.written()),
            format!("Show two or more fields in the page that lists `{item}`"),
        ),
        Part::Header | Part::Footer => (
            format!("No page has {}", part.noun()),
            "Every page has a header and a footer once the app says what its site is called and leads to.".to_string(),
            "Add `site:` to `application`".to_string(),
        ),
        Part::Price => (
            "No page shows a price".to_string(),
            "A page shows what something costs when its `price:` names the field that says.".to_string(),
            "Add `price:` to a page".to_string(),
        ),
        Part::Tag => (
            format!("No page shows a `{item}`"),
            "Jadpo draws an enum as a tag where a page's `show:` names a field that holds one.".to_string(),
            format!("Add a field that holds a `{item}` to a page's `show:`"),
        ),
    })
}

/// What `read`, which draws `part` of each `item`, leaves out of the lists
/// that have them.
fn listed(
    read: &ComponentRead,
    (part, item): (Part, &str),
    places: &Places,
    out: &mut Vec<Diagnostic>,
) {
    let puts = pieces(read);
    let lists = || {
        let lists = places.lists.iter();
        lists.filter(|list| list.part == part && list.item == item)
    };
    for (piece, what) in [("buttons", "buttons"), ("rows", "a list in each card")] {
        let mut needs = lists().filter(|list| match piece {
            "rows" => list.rows,
            _ => list.buttons,
        });
        if let Some(list) = needs.next().filter(|_| !puts.contains(&piece)) {
            out.push(left_out(
                read,
                piece,
                &format!("the {piece} of `{}`", list.page),
                &format!("`{}` has {what}", list.page),
            ));
        }
    }
    if part != Part::Row {
        return;
    }
    let known = |piece: &str| part.pieces().iter().any(|(name, _)| *name == piece);
    for list in lists() {
        if let Some(piece) = read
            .drawn
            .pieces
            .iter()
            .find(|piece| !known(&piece.name) && !list.facts.contains(&piece.name))
        {
            out.push(
                Diagnostic::new(
                    &rule::COMPONENT_TEMPLATE_INVALID,
                    format!("`{}` doesn't show `{}`", list.page, piece.name),
                )
                .at(piece.at.clone(), "not one of its columns")
                .reason("A row has a piece for each field its table shows, drawn as Jadpo draws that field.")
                .next(format!(
                    "Add `{name}` to the `show:` of `{}`, or write `{{{{ data.{name} }}}}`",
                    list.page,
                    name = piece.name
                )),
            );
            return;
        }
        let columns = 1 + list.facts.len() + usize::from(list.buttons);
        let cells = read.drawn.outermost.len();
        if cells != columns {
            let mut named = vec!["the name".to_string()];
            named.extend(list.facts.iter().map(|name| format!("`{name}`")));
            named.extend(list.buttons.then(|| "the buttons".to_string()));
            out.push(
                Diagnostic::new(
                    &rule::COMPONENT_TEMPLATE_INVALID,
                    format!(
                        "`{}` has {cells} cells, and the table of `{}` has {columns} columns",
                        read.name, list.page
                    ),
                )
                .at(read.at.clone(), "cells under the wrong headings")
                .reason(format!(
                    "Jadpo draws the table's headings, so a row has a `<td>` for each column, in order: {}.",
                    crate::and_list(&named)
                ))
                .next("Write one `<td>` for each column in its template"),
            );
            return;
        }
    }
}

/// What `read`, which draws the header or the footer, leaves out of what the
/// site has.
fn around(
    db: &dyn Db,
    project: Project,
    read: &ComponentRead,
    part: Part,
    out: &mut Vec<Diagnostic>,
) {
    let Some(site) = site(db, project) else {
        return;
    };
    let has = match part {
        Part::Header => vec![
            ("search", "search", site.search.is_some()),
            (
                "links",
                "links",
                !(site.header.is_empty() && site.sidebar.is_empty()),
            ),
        ],
        _ => vec![
            ("links", "links", !site.footer.is_empty()),
            (
                "languages",
                "languages to pick from",
                crate::translations::jadpo::languages(db, project).len() > 1,
            ),
        ],
    };
    let puts = pieces(read);
    for (piece, what, held) in has {
        if held && !puts.contains(&piece) {
            out.push(left_out(
                read,
                piece,
                &format!("the site's {piece}"),
                &format!("The app's `site:` has {what} for {}", part.noun()),
            ));
        }
    }
}

fn left_out(read: &ComponentRead, piece: &str, what: &str, has: &str) -> Diagnostic {
    Diagnostic::new(
        &rule::COMPONENT_TEMPLATE_INVALID,
        format!("`{}` leaves out {what}", read.name),
    )
    .at(read.at.clone(), "nowhere to put them")
    .reason(format!(
        "{has}, and Jadpo draws them where the template says."
    ))
    .next(format!(
        "Write `{{{{ jadpo.{piece} }}}}` in its template, outside any `{{{{ if }}}}`"
    ))
}

impl Reader<'_> {
    /// `replaces: Part.card`, once it says a part.
    pub(super) fn replaces(&mut self, member: &ast::Member, key: Span) -> Option<Part> {
        let value = member.value();
        let written = value.as_ref().map(|value| tree::written(value.syntax()));
        let written = written.unwrap_or_default();
        if let Some(part) = Part::ALL.into_iter().find(|part| part.written() == written) {
            return Some(part);
        }
        let at = value.as_ref().map_or(key, |value| self.span(value));
        let names = Part::ALL.map(Part::written);
        let near = nearest(&written, names).unwrap_or("Part.card");
        let listed: Vec<String> = Part::ALL
            .iter()
            .map(|part| format!("`{}`, {}", part.written(), part.many()))
            .collect();
        self.report(
            &rule::COMPONENT_DECLARATION_INVALID,
            "`replaces:` doesn't name a part",
            (at, "not a part"),
            &format!("The parts of Jadpo's own that a component can draw instead are {}.", crate::and_list(&listed)),
            format!("Write `replaces: {near}`, or remove `replaces:` and name the component in a page's `component:`"),
        );
        None
    }

    /// Where `read`'s template puts the pieces of what it replaces.
    pub(super) fn pieces(&mut self, read: &ComponentRead, model: &ComponentModel) {
        let held = &read.drawn.pieces;
        let Some(part) = model.replaces else {
            if let Some(piece) = held.first() {
                self.report(
                    &rule::COMPONENT_TEMPLATE_INVALID,
                    format!("`jadpo.{}` is for a component with `replaces:`", piece.name),
                    (piece.at.clone(), "nothing of Jadpo's here"),
                    "Jadpo draws the pieces of a part for a component that draws one in its place. This component is a part of a page of its own.",
                    "Write it out from `data`",
                );
            }
            return;
        };
        if part == Part::Row && !self.cells(read) {
            return;
        }
        let fields: Vec<String> = match part {
            Part::Row => {
                let fields = self.lookup.fields(&model.item).unwrap_or_default();
                fields.iter().map(|field| field.name.clone()).collect()
            }
            _ => Vec::new(),
        };
        for (at, piece) in held.iter().enumerate() {
            let name = &piece.name;
            let found = part.pieces().iter().any(|(known, _)| known == name);
            let problem = if !found && !fields.contains(name) {
                let names = part.pieces().iter().map(|(name, _)| *name);
                let near = nearest(name, names.chain(fields.iter().map(String::as_str)))
                    .or(part.pieces().first().map(|(name, _)| *name))
                    .unwrap_or_default();
                let mut listed: Vec<String> = part
                    .pieces()
                    .iter()
                    .map(|(name, what)| format!("`jadpo.{name}`, {what}"))
                    .collect();
                if part == Part::Row {
                    listed.push("each field its table shows, by its own name".to_string());
                }
                Some((
                    format!("{} has no piece called `{name}`", part.called()),
                    "not a piece",
                    match listed.as_slice() {
                        [only] => format!("Its one piece is {only}."),
                        _ => format!("The pieces are {}.", crate::and_list(&listed)),
                    },
                    format!("Write `{{{{ jadpo.{near} }}}}`"),
                ))
            } else if piece.quoted {
                Some((
                    format!("`jadpo.{name}` can't be in an attribute"),
                    "in quotes",
                    "A piece is HTML, which goes between tags.".to_string(),
                    match part.takes() {
                        true => "Put it between tags, or write a field of `data` here",
                        false => "Put it between tags",
                    }
                    .to_string(),
                ))
            } else if let Some(outer) = piece.inside.iter().find(|outer| !fits(part, name, outer)) {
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
            } else if piece.sometimes && part.always(name) {
                Some((
                    format!("`jadpo.{name}` is only sometimes there"),
                    "in an `if`",
                    match part {
                        Part::Card | Part::Row => "It is how someone opens the record or does something with it, so every one has it.",
                        Part::Header | Part::Footer => "It is how someone gets around the site, so every page has it.",
                        Part::Price | Part::Tag => "It is what this says, so it is always there.",
                    }
                    .to_string(),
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
        if let Some((needed, what, why)) = part.needs()
            && read.template.is_some()
            && !held.iter().any(|piece| piece.name == needed)
        {
            self.report(
                &rule::COMPONENT_TEMPLATE_INVALID,
                format!("`{}` leaves out {what}", read.name),
                (read.at.clone(), &format!("no `{{{{ jadpo.{needed} }}}}`")),
                why,
                format!("Write `{{{{ jadpo.{needed} }}}}` in its template"),
            );
        }
    }

    /// Whether a row's template is cells and nothing else: Jadpo writes each
    /// one's heading on it, and counts them against the table's columns.
    fn cells(&mut self, read: &ComponentRead) -> bool {
        const WHY: &str = "Jadpo draws the table and its headings, and this is what is in one row of it: a `<td>` for each column.";
        let drawn = &read.drawn;
        let other = drawn.outermost.iter().find(|(name, ..)| name != "td");
        if let Some((name, at, _)) = other {
            self.report(
                &rule::COMPONENT_TEMPLATE_INVALID,
                format!("A row's `<{name}>` is in no cell"),
                (at.clone(), "not in a `<td>`"),
                WHY,
                "Put it in a `<td>`",
            );
            return false;
        }
        if let Some(at) = &drawn.loose {
            self.report(
                &rule::COMPONENT_TEMPLATE_INVALID,
                "This is in no cell of the row",
                (at.clone(), "not in a `<td>`"),
                WHY,
                "Put it in a `<td>`",
            );
            return false;
        }
        if let Some((_, at, _)) = drawn.outermost.iter().find(|(.., sometimes)| *sometimes) {
            self.report(
                &rule::COMPONENT_TEMPLATE_INVALID,
                "This cell is only sometimes there",
                (at.clone(), "in an `if` or a `for`"),
                "Every row has a cell for each column, or those after it would be under the wrong headings.",
                "Write the `<td>` outside, and the `{{ if }}` inside it",
            );
            return false;
        }
        // Jadpo finds the cells by how they start.
        let path = read.template.as_deref().unwrap_or_default();
        let text = super::record(self.db, self.project, path);
        if text.matches("<td").count() != drawn.outermost.len() {
            self.report(
                &rule::COMPONENT_TEMPLATE_INVALID,
                format!("`{}` has a `<td>` that isn't one of the row's cells", read.name),
                (read.at.clone(), "a table in a cell, or `<TD>`"),
                "Jadpo writes on each `<td>` which column it is in, so a row's template has no others, and writes them in small letters.",
                "Write what is in the cell with other elements",
            );
            return false;
        }
        true
    }
}
