//! General pages (area 22, "General pages"; chunk PG7): a `page` follows no
//! record through stages. It shows a list one of the app's `GET` routes
//! returns, searched by what that route takes and each row opening another
//! page, or one record; and it can link to the app's other pages.
//!
//! Where a page leads is written as an address, so it is held to the
//! project's pages once each has been read ([`link_problems`]).

use std::collections::BTreeSet;
use std::sync::Arc;

use jadpo_db::{Db, File, ItemKind, Project, item_tree, location};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{self, Decl, Expr};

use super::board::{self, Board, SortModel};
use super::button::{self, ButtonModel, Look, OneOf};
use super::components::uses::{Page, UseModel, used};
use super::form::{FieldModel, required};
use super::front::{Picture, Section};
use super::platforms::{self, Platform};
use super::records::{Chart, Timeline};
use super::{LOAD, Named, Reader, Takes, form_address, journeys_in, journeys_on, params};
use crate::lookups::Lookup;
use crate::routes::{RouteModel, Segment, path_text};
use crate::tree;
use crate::types::{Def, FieldDef, Prim, Ty, TypeView};

/// What a `page` holds.
pub const ITEMS: [&str; 22] = [
    "path",
    "load",
    "picture",
    "sections",
    "layout",
    "refresh_on",
    "find_by",
    "found",
    "sort",
    "rows",
    "each",
    "photo",
    "price",
    "map",
    "show",
    "timeline",
    "chart",
    "actions",
    "component",
    "links",
    platforms::SUPPORTED,
    platforms::OVERRIDES,
];

/// The address on another site that `member` is, such as a shop's page on a
/// social network.
fn away(member: &ast::Member) -> Option<String> {
    let written = tree::written(ast::AstNode::syntax(&member.value()?));
    let address = written.strip_prefix('"')?.strip_suffix('"')?;
    let host = address.strip_prefix("https://")?.split('/').next()?;
    let plain = !address.contains(|c: char| c.is_whitespace() || matches!(c, '"' | '\\' | '{'));
    (plain && host.contains('.') && !host.contains('@')).then(|| address.to_string())
}

/// How a page lays out what it says at length, `Layout.tabs`. Only
/// `layout:` reads it, so an app may still have a `Layout` of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layout {
    /// Each closed under its heading until it is opened.
    Accordion,
    /// Side by side, one of them open.
    Tabs,
    /// All open, side by side.
    Columns,
    /// A list's rows as cards side by side, each under its picture.
    Grid,
    /// Those cards in one row, which slides sideways.
    Row,
    /// A list's rows as what people wrote to each other.
    Messages,
}

impl Layout {
    /// Whether it lays out the rows of a list, and not what a page says at
    /// length.
    pub fn of_rows(self) -> bool {
        matches!(self, Layout::Grid | Layout::Row | Layout::Messages)
    }

    fn written(self) -> &'static str {
        match self {
            Layout::Accordion => "Layout.accordion",
            Layout::Tabs => "Layout.tabs",
            Layout::Columns => "Layout.columns",
            Layout::Grid => "Layout.grid",
            Layout::Row => "Layout.row",
            Layout::Messages => "Layout.messages",
        }
    }
}

const LAYOUT: OneOf<'static, Layout> = OneOf {
    rule: &rule::PAGE_PART_INVALID,
    kind: "Layout",
    names: &[
        ("accordion", Layout::Accordion),
        ("tabs", Layout::Tabs),
        ("columns", Layout::Columns),
        ("grid", Layout::Grid),
        ("row", Layout::Row),
        ("messages", Layout::Messages),
    ],
    usual: "accordion",
    says: "how the page is laid out",
    not: "not a layout",
    reason: "`Layout.accordion` closes each part under its heading until someone opens it, `Layout.tabs` puts their headings side by side with one part open, and `Layout.columns` puts the parts themselves side by side. `Layout.grid`, `Layout.row` and `Layout.messages` are for a list's rows.",
};

/// What a page has only when it loads something.
const LOADED: [&str; 14] = [
    "found",
    "sort",
    "refresh_on",
    "find_by",
    "rows",
    "each",
    "photo",
    "price",
    "map",
    "show",
    "timeline",
    "chart",
    "actions",
    "component",
];

const COUNTED: Named = Named {
    item: "from",
    takes: Takes::Get,
    example: "GET",
    reason: "A link says how many there are of what it leads to, as one of the app's `GET` routes counts them.",
};

/// Whom `shown_to:` names by whether they are signed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Viewer {
    SignedIn,
    SignedOut,
}

const VIEWER: &str = "Viewer";

impl Viewer {
    const NAMES: [(&str, Viewer); 2] = [
        ("signed_in", Viewer::SignedIn),
        ("signed_out", Viewer::SignedOut),
    ];
}

/// A link at the foot of a page, to another of the app's.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Link {
    pub name: String,
    pub segments: Vec<Segment>,
    /// The address on another site it leads to instead.
    pub away: Option<String>,
    /// What the page's own record gives it, when it is about that record.
    pub opens: Option<Opens>,
    /// The button it looks like, when it looks like one.
    pub look: Option<Look>,
    /// How many of something it says there are.
    pub count: Option<Count>,
    /// The route it calls, as `jadpo routes` prints it, when it is a button
    /// on every page rather than a link: `segments` is then where whoever
    /// pressed it is taken.
    pub on_press: Option<String>,
    /// Who sees it; `None` for everyone.
    pub shown_to: Option<Viewer>,
    /// The app's own picture in front of its words, by path.
    pub icon: Option<String>,
}

/// How many of something a link on every page leads to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Count {
    /// The route that says it, as `jadpo routes` prints it, what that
    /// returns, and the field of it that holds the number.
    pub from: String,
    pub output: String,
    pub shows: String,
}

/// `found:`: how many there are of what a list shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Found {
    /// The route that counts them, as `jadpo routes` prints it.
    pub load: String,
    /// The type it returns, whose fields the words may write.
    pub output: String,
}

const FOUND: Named = Named {
    item: "found",
    takes: Takes::Get,
    example: "GET",
    reason: "How many there are is what one of the app's `GET` routes returns, since a page of a list holds only some of them.",
};

/// Where a page leads: another page's address, and the field that gives
/// each of its placeholders.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Opens {
    pub segments: Vec<Segment>,
    pub from: Vec<(String, String)>,
    /// The page's questions that open answered, and the field that answers
    /// each.
    pub chosen: Vec<(String, String)>,
}

/// What a record costs: the field that says, and the one that holds what it
/// cost before.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Price {
    pub field: String,
    pub was: Option<String>,
}

/// The pictures after a record's first: the field that lists them, what each
/// is, and the field of that with the file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Photos {
    pub field: String,
    pub item: String,
    pub photo: String,
}

/// The rows of a list, and what each is for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Listing {
    /// The record's field that holds them; `None` when they are all the
    /// route returns.
    pub field: Option<String>,
    /// What each row is.
    pub item: String,
    /// The page each row opens.
    pub opens: Option<Opens>,
    /// The field each has a picture in.
    pub photo: Option<String>,
    pub price: Option<Price>,
    /// The field that says where each is, on a map above them.
    pub map: Option<String>,
    /// The fields each shows beside their names.
    pub facts: Vec<String>,
    /// What can be done with each.
    pub buttons: Vec<ButtonModel>,
}

/// What a page shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Shows {
    /// One record, and what can be done with it.
    Record {
        output: String,
        photo: Option<String>,
        /// The answer of one of its buttons whose choice's picture takes
        /// that one's place.
        follows: Option<String>,
        /// The pictures after that one.
        more: Option<Photos>,
        price: Option<Price>,
        /// The field that says where it is, on a map.
        map: Option<String>,
        facts: Vec<String>,
        buttons: Vec<ButtonModel>,
        rows: Option<Listing>,
    },
    List {
        rows: Listing,
        /// The field of the route's input that asks for the rows after the
        /// ones shown, when the route returns a `Page`.
        after: Option<String>,
    },
    /// A board's cards.
    Board(Board),
    /// A list its component draws: what each item is, and what asks for the
    /// items after those shown.
    Drawn { item: String, after: Option<String> },
    /// Words alone, and sections under them.
    Words { sections: Vec<Section> },
}

/// One page, without positions.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PageModel {
    pub name: String,
    pub segments: Vec<Segment>,
    /// The route it reads, as `jadpo routes` prints it; `None` for a page
    /// of words alone.
    pub load: Option<String>,
    /// The `WEBSOCKET` route whose messages bring it up to date.
    pub refresh_on: Option<Vec<Segment>>,
    /// The type that route is searched by.
    pub input: Option<String>,
    /// The answers it is searched by: fields of the route's input.
    pub find_by: Vec<FieldModel>,
    /// What counts them all.
    pub found: Option<Found>,
    /// Whether what it shows is something the browser keeps, which it may
    /// have none of yet.
    pub keeps: bool,
    pub shows: Shows,
    /// The app's own picture beside its title, on a page of words or a list.
    pub picture: Option<Picture>,
    /// The stages its record has been through.
    pub timeline: Option<Timeline>,
    /// A chart of the rows it lists.
    pub chart: Option<Chart>,
    /// The orders its list can be put in; the first is the one it starts
    /// in.
    pub sort: Vec<SortModel>,
    /// The app's own component it is drawn with, given what it loads.
    pub component: Option<UseModel>,
    /// Each link by name, and the address it opens.
    pub links: Vec<Link>,
    /// How its sections, or the texts it shows, are laid out.
    pub layout: Option<Layout>,
    /// The field of each row that says who wrote it, when they are laid out
    /// as messages.
    pub written_by: Option<String>,
}

/// One page read from its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageRead {
    pub name: String,
    /// `None` when anything in it is wrong.
    pub model: Option<Arc<PageModel>>,
    pub address: Option<(Vec<Segment>, Span)>,
    /// Where its words are missed: its `load:`, or its name.
    pub at: Span,
    /// Every address it leads to and where that is written.
    pub leads: Vec<(Opens, Option<String>, Span)>,
    /// The component its `component:` names.
    pub uses: Option<String>,
    /// The app's own pictures it shows, by path.
    pub pictures: Vec<String>,
    pub problems: Vec<Diagnostic>,
}

/// The pages one file declares, as the web has them.
pub fn pages_in(db: &dyn Db, project: Project, file: File) -> &Vec<PageRead> {
    pages_on(db, project, file, Platform::Web)
}

/// The pages one file declares, as `platform` has them.
#[salsa::tracked(returns(ref))]
pub fn pages_on(db: &dyn Db, project: Project, file: File, platform: Platform) -> Vec<PageRead> {
    let items = item_tree(db, file);
    if !items.items.iter().any(|item| item.kind == ItemKind::Page) {
        return Vec::new();
    }
    let Some(source) = tree::source(db, file) else {
        return Vec::new();
    };
    let ownership = &location(db, project, file).ownership;
    let lookup = Lookup::within(db, project, ownership);
    let mut out = Vec::new();
    for item in items.items.iter().filter(|i| i.kind == ItemKind::Page) {
        let Some(Decl::PageDecl(decl)) = tree::decl_at(&source, item.index) else {
            continue;
        };
        let said = platforms::said(
            file.path(db),
            &item.name,
            platforms::Of::Page,
            decl.member_list(),
        );
        if !said.on.contains(&platform) {
            continue;
        }
        let mut reader = Reader {
            platform,
            changes: said.changes_on(platform),
            ..Reader::new(db, project, &lookup, file.path(db))
        };
        let mut read = reader.general(&decl, &item.name);
        read.model = read.model.filter(|_| reader.out.is_empty());
        read.leads = reader.leads;
        read.pictures = reader.pictures;
        read.problems = reader.out;
        out.push(read);
    }
    out
}

/// Every page of the project that reads, as each platform it is on has it.
pub fn models(db: &dyn Db, project: Project) -> impl Iterator<Item = &Arc<PageModel>> {
    let each = platforms::platforms(db, project).iter();
    each.flat_map(move |platform| models_on(db, project, *platform))
}

/// The same, as `platform` has them.
pub fn models_on(
    db: &dyn Db,
    project: Project,
    platform: Platform,
) -> impl Iterator<Item = &Arc<PageModel>> {
    project
        .files(db)
        .iter()
        .flat_map(move |file| pages_on(db, project, *file, platform))
        .filter_map(|read| read.model.as_ref())
}

/// The addresses pages lead to that no page of the app is at, or that a
/// row's field can't fill.
pub(super) fn link_problems(db: &dyn Db, project: Project, platform: Platform) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    // Each address, and the route that types its placeholders.
    let mut known: Vec<(&[Segment], Option<&str>)> = Vec::new();
    for file in project.files(db) {
        for read in journeys_on(db, project, *file, platform) {
            let Some((segments, _)) = &read.address else {
                continue;
            };
            let load = read.model.as_ref().map(|model| model.load.as_str());
            known.push((segments, load));
            if read.model.as_ref().is_none_or(|model| model.form.is_some()) {
                known.push((form_address(segments), None));
            }
        }
        for read in pages_on(db, project, *file, platform) {
            if let Some((segments, _)) = &read.address {
                known.push((
                    segments,
                    read.model.as_ref().and_then(|model| model.load.as_deref()),
                ));
            }
        }
    }
    let same = |a: &[Segment], b: &[Segment]| path_text(a) == path_text(b);
    let groups = crate::routes::groups(db, project);
    let asked = questions(db, project, platform);
    let leads = project.files(db).iter().flat_map(|file| {
        let journeys = journeys_on(db, project, *file, platform).iter();
        let pages = pages_on(db, project, *file, platform).iter();
        journeys
            .map(|read| &read.leads)
            .chain(pages.map(|read| &read.leads))
    });
    let every_page = super::every_page::site_on(db, project, platform)
        .iter()
        .map(|site| &site.leads);
    for leads in leads.chain(every_page) {
        for (opens, item, span) in leads {
            let Some((_, load)) = known
                .iter()
                .find(|(segments, _)| same(segments, &opens.segments))
            else {
                let written = path_text(&opens.segments);
                if let Some(name) = elsewhere(db, project, &opens.segments) {
                    out.push(
                        Diagnostic::new(
                            &rule::PAGE_LINK_INVALID,
                            format!("`{name}` isn't there to open"),
                        )
                        .at(span.clone(), "leads nowhere")
                        .reason("Someone who follows it would be told there is no such page.")
                        .next(format!("Change or remove it in `platform_overrides:`, or add the platform to `supported_platforms:` in `{name}`")),
                    );
                    continue;
                }
                let paths: Vec<String> = known.iter().map(|(held, _)| path_text(held)).collect();
                let near = nearest(&written, paths.iter().map(String::as_str));
                let problem = Diagnostic::new(
                    &rule::PAGE_LINK_INVALID,
                    format!("No page of the app is at `{written}`"),
                )
                .at(span.clone(), "leads nowhere")
                .reason("Someone who follows it would be told there is no such page.");
                out.push(match near {
                    Some(near) => problem
                        .next(format!("Use `{near}`"))
                        .edit(span.clone(), near),
                    None => problem
                        .next("Write the `path:` of a page or a journey, or a journey's form"),
                });
                continue;
            };
            for (name, by) in &opens.chosen {
                let asks = asked
                    .iter()
                    .filter(|(segments, _, _)| same(segments, &opens.segments));
                let question = asks.clone().find(|(_, _, field)| field.name == *name);
                let lookup = Lookup::new(db, project);
                let typed = |of: &str, name: &str| {
                    let fields = lookup.fields(of)?;
                    let field = fields.iter().find(|field| field.name == name)?;
                    Some(field.declared.clone())
                };
                let page = path_text(&opens.segments);
                let (title, label, next) = match question {
                    None => {
                        let names: Vec<String> = asks
                            .filter(|(_, _, field)| chosen_one(field))
                            .map(|(_, _, field)| format!("`{}`", field.name))
                            .collect();
                        (
                            format!("`{page}` doesn't ask for `{name}`"),
                            "not one of its questions",
                            match names.is_empty() {
                                true => format!("Remove `{name}` from `chosen:`"),
                                false => format!("Use {}", crate::or_list(&names)),
                            },
                        )
                    }
                    Some((_, _, field)) if !chosen_one(field) => (
                        format!("`{name}` isn't chosen from a list"),
                        "typed, or several at once",
                        format!("Remove `{name}` from `chosen:`"),
                    ),
                    Some((_, on, _)) => {
                        let route = groups.routes().find(|(_, route)| route.label() == **on);
                        let wanted = route
                            .and_then(|(_, route)| route.input.clone())
                            .and_then(|input| typed(&input, name));
                        let given = item.as_deref().and_then(|item| typed(item, by));
                        match (wanted, given) {
                            (Some(wanted), Some(given))
                                if !same_record(&lookup, &wanted, &given) =>
                            {
                                (
                                    format!("`{by}` isn't the `{name}` that `{page}` asks for"),
                                    "another kind of value",
                                    format!(
                                        "Add `{name}` to the record, with the type `{on}` takes"
                                    ),
                                )
                            }
                            _ => continue,
                        }
                    }
                };
                out.push(
                    Diagnostic::new(&rule::PAGE_LINK_INVALID, title)
                        .at(span.clone(), label)
                        .reason("`chosen:` names a question the page asks with one answer from a list, `from:`, so whoever opens it sees what was chosen.")
                        .next(next),
                );
            }
            let (Some(item), Some(load)) = (item, load) else {
                continue;
            };
            let Some((_, route)) = groups.routes().find(|(_, route)| route.label() == *load) else {
                continue;
            };
            let lookup = Lookup::new(db, project);
            for (name, field) in &opens.from {
                let wanted = route.segments.iter().find_map(|segment| match segment {
                    Segment::Param { name: held, ty } if held == name => Some(ty),
                    _ => None,
                });
                let given = lookup
                    .fields(item)
                    .and_then(|fields| fields.iter().find(|held| held.name == *field));
                if let (Some(wanted), Some(given)) = (wanted, given)
                    && !same_record(&lookup, wanted, &given.declared)
                    && *wanted != Ty::Error
                {
                    out.push(
                        Diagnostic::new(
                            &rule::PAGE_LINK_INVALID,
                            format!("`{item}.{field}` doesn't name what the page's `{{{name}}}` does"),
                        )
                        .at(span.clone(), "another kind of value")
                        .reason("The page a row opens reads its record by the value in its address, so both have the same type.")
                        .next(format!("Add `{name}` to `{item}`, with the type `{load}` takes")),
                    );
                }
            }
        }
    }
    out.extend(super::every_page::search_problem(db, project, platform));
    out
}

/// The page at `address` on some platform, for one it isn't on.
fn elsewhere<'db>(db: &'db dyn Db, project: Project, address: &[Segment]) -> Option<&'db String> {
    let at = path_text(address);
    platforms::platforms(db, project)
        .iter()
        .find_map(|platform| {
            project.files(db).iter().find_map(|file| {
                let journeys = journeys_on(db, project, *file, *platform).iter();
                let mut journeys = journeys.map(|read| {
                    let form = read
                        .model
                        .as_ref()
                        .is_some_and(|model| model.form.is_some());
                    (&read.name, &read.address, form)
                });
                let pages = pages_on(db, project, *file, *platform).iter();
                let mut pages = pages.map(|read| (&read.name, &read.address, false));
                let mut is = |(_, held, form): &(&String, &Option<(Vec<Segment>, Span)>, bool)| {
                    held.as_ref().is_some_and(|(held, _)| {
                        path_text(held) == at || *form && path_text(form_address(held)) == at
                    })
                };
                let found = journeys.find(&mut is).or_else(|| pages.find(&mut is))?;
                Some(found.0)
            })
        })
}

/// Whether two values name a record of the same entity: a field that points
/// at a record is what it points at.
pub(super) fn same_record(lookup: &Lookup<'_>, a: &Ty, b: &Ty) -> bool {
    let named = |ty: &Ty| {
        let mut held = ty.strip_nullable().clone();
        // An entity can point at itself, though not without end.
        for _ in 0..8 {
            let Ty::Field(entity, path) = &held else {
                break;
            };
            let [name] = path.as_slice() else { break };
            let fields = lookup.fields(entity).unwrap_or_default();
            let field = fields.iter().find(|field| field.name == *name);
            let to = field.map(|field| field.declared.strip_nullable());
            match to {
                Some(to @ Ty::Field(..)) if *to != held => held = to.clone(),
                _ => break,
            }
        }
        held
    };
    named(a) == named(b)
}

/// Whether `field` is answered with one of the records a route lists.
fn chosen_one(field: &FieldModel) -> bool {
    field.choices.is_some() && !field.many && field.rows.is_none()
}

/// Every question the pages of the app ask of someone on their own, by the
/// page's address, with the route it is an answer to.
fn questions(
    db: &dyn Db,
    project: Project,
    platform: Platform,
) -> Vec<(Vec<Segment>, &String, &FieldModel)> {
    let mut out = Vec::new();
    let files = project.files(db).iter();
    let journeys = files.flat_map(|file| journeys_on(db, project, *file, platform));
    for model in journeys.filter_map(|read| read.model.as_ref()) {
        if let Some(form) = &model.form {
            let at = form_address(&model.segments).to_vec();
            for field in form.steps.iter().flat_map(|step| &step.fields) {
                out.push((at.clone(), &form.on_submit, field));
            }
        }
        for button in model.stages.iter().flat_map(|stage| &stage.buttons) {
            let Some(on) = &button.on_press else { continue };
            out.extend(
                button
                    .fields
                    .iter()
                    .map(|field| (model.segments.clone(), on, field)),
            );
        }
    }
    for model in models_on(db, project, platform) {
        let Shows::Record { buttons, .. } = &model.shows else {
            continue;
        };
        for button in buttons {
            let Some(on) = &button.on_press else { continue };
            out.extend(
                button
                    .fields
                    .iter()
                    .map(|field| (model.segments.clone(), on, field)),
            );
        }
    }
    out
}

/// The questions of the page at `segments` that some row that opens it
/// answers.
pub fn chosen_at(db: &dyn Db, project: Project, segments: &[Segment]) -> Vec<String> {
    let files = project.files(db).iter();
    let leads = files.flat_map(|file| {
        let journeys = journeys_in(db, project, *file).iter();
        let pages = pages_in(db, project, *file).iter();
        let journeys = journeys.flat_map(|read| &read.leads);
        journeys.chain(pages.flat_map(|read| &read.leads))
    });
    let wanted = path_text(segments);
    let found: BTreeSet<&String> = leads
        .filter(|(opens, _, _)| !opens.chosen.is_empty() && path_text(&opens.segments) == wanted)
        .flat_map(|(opens, _, _)| opens.chosen.iter().map(|(name, _)| name))
        .collect();
    found.into_iter().cloned().collect()
}

/// Whether a page can show a field's value beside its name.
pub(super) fn shown(lookup: &Lookup<'_>, ty: &Ty) -> bool {
    let held = lookup.structure(ty);
    if let Ty::Named(name) = &held
        && let Some(Def::Enum { variants }) = lookup.def(name)
    {
        return variants
            .iter()
            .all(|variant| variant.fields.as_ref().is_none_or(Vec::is_empty));
    }
    // A time as a clock reads it, with no zone (area 19).
    if let Ty::Opaque(name, args) = &held
        && args.is_empty()
        && matches!(name.as_str(), "LocalTime" | "LocalDateTime")
    {
        return true;
    }
    matches!(
        lookup.representation(ty),
        Some(
            Prim::Text
                | Prim::PresentationText
                | Prim::Int
                | Prim::Decimal
                | Prim::Money
                | Prim::Bool
                | Prim::CalendarDate
                | Prim::Instant
                | Prim::Duration
        )
    )
}

/// What a page has a link to in place of a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeadsOut {
    /// A `File`, or a `List` of them.
    File,
    /// A `Point`, on a map.
    Map,
}

/// What a page leads to for a value of `ty`, when it isn't one people read.
pub fn leads_out(lookup: &Lookup<'_>, ty: &Ty) -> Option<LeadsOut> {
    let mut held = lookup.structure(ty.strip_nullable());
    if let Ty::List(item) = &held {
        held = lookup.structure(item);
        if !matches!(&held, Ty::Opaque(name, _) if name == jadpo_std::files::FILE) {
            return None;
        }
    }
    match held {
        Ty::Opaque(name, args) if args.is_empty() => match name.as_str() {
            jadpo_std::files::FILE => Some(LeadsOut::File),
            "Point" => Some(LeadsOut::Map),
            _ => None,
        },
        _ => None,
    }
}

impl<'a> Reader<'a> {
    fn general(&mut self, decl: &ast::PageDecl, name: &str) -> PageRead {
        let at = decl
            .name()
            .map_or_else(|| self.span(decl), |name| self.span(&name));
        let mut read = PageRead {
            name: name.to_string(),
            model: None,
            address: None,
            at: at.clone(),
            leads: Vec::new(),
            uses: None,
            pictures: Vec::new(),
            problems: Vec::new(),
        };
        let boards = decl.kind().is_some_and(|word| word.text() == "board");
        let items = match boards {
            true => self.items(decl.member_list(), "a board", &board::ITEMS, &board::LATER),
            false => self.items(decl.member_list(), "a page", &ITEMS, &[]),
        };
        let get = |item: &str| {
            items
                .iter()
                .find(|(held, _, _)| *held == item)
                .map(|(_, member, span)| (member, span.clone()))
        };
        for (item, why, next) in [
            (
                "path",
                "A page has an address people can open, share and come back to.",
                "Add `path: /<name>`",
            ),
            (
                "load",
                "A page shows what one of the app's routes returns, so the route's checks always apply.",
                "Add `load: GET /<path>`",
            ),
        ] {
            // A page of words alone loads nothing.
            let plain = item == "load" && !boards && LOADED.iter().all(|item| get(item).is_none());
            if get(item).is_none() && !plain {
                self.report(
                    &rule::JOURNEY_ITEM_INVALID,
                    format!("`{name}` has no `{item}:`"),
                    (at.clone(), "not given"),
                    why,
                    next,
                );
            }
        }
        read.address = get("path").and_then(|(member, _)| self.address(member));
        let Some((member, key)) = get("load") else {
            let links = match get("links") {
                Some((member, _)) => self.links(member, false, None),
                None => Vec::new(),
            };
            let picture = get("picture").and_then(|(member, key)| self.picture(member, key));
            let sections = match get("sections") {
                Some((member, _)) => self.sections(member),
                None => Vec::new(),
            };
            let layout = self.layout(get("layout"), sections.len(), "sections", None);
            let layout = layout.map(|(layout, _)| layout);
            if let Some((segments, span)) = read.address.clone() {
                if let Some(param) = params(&segments).first() {
                    self.report(
                        &rule::JOURNEY_ROUTE_INVALID,
                        format!("Nothing uses `{{{param}}}` in the path of `{name}`"),
                        (span, "the page loads nothing"),
                        "A page with no `load:` says the same whatever its address holds, so an address that names nothing would look like a page.",
                        format!("Remove `{{{param}}}`, or add the `load:` that needs it"),
                    );
                }
                read.model = Some(Arc::new(PageModel {
                    name: name.to_string(),
                    segments,
                    load: None,
                    refresh_on: None,
                    input: None,
                    find_by: Vec::new(),
                    found: None,
                    keeps: false,
                    sort: Vec::new(),
                    shows: Shows::Words { sections },
                    picture,
                    timeline: None,
                    chart: None,
                    component: None,
                    links,
                    layout,
                    written_by: None,
                }));
            }
            return read;
        };
        if let Some((_, span)) = get("sections") {
            self.report(
                &rule::PAGE_PART_INVALID,
                "`sections:` is for a page that loads nothing",
                (span, "this page has a `load:`"),
                "Sections are the app's own words, and a page with a `load:` shows what its route returns.",
                "Remove `sections:`, or put them on a page of their own and link to it",
            );
        }
        read.at = member
            .value()
            .map_or_else(|| key.clone(), |value| self.span(&value));
        let load_at = read.at.clone();
        let Some((load, route)) = self.route(member, key, &LOAD) else {
            return read;
        };
        let record = match &route.output {
            Some(Ty::Named(output)) => Some(output.as_str()),
            _ => None,
        };
        let links = match get("links") {
            Some((member, _)) => self.links(member, false, record),
            None => Vec::new(),
        };
        let has = read
            .address
            .as_ref()
            .map(|(segments, _)| params(segments))
            .unwrap_or_default();
        let kept = super::kept_records(self.db, self.project);
        let mut keeps = false;
        let mut missing = None;
        for name in params(&route.segments) {
            if has.contains(&name) {
                continue;
            }
            if kept.fills(route, name) {
                keeps = true;
            } else {
                missing = missing.or(Some(name));
            }
        }
        if let Some(missing) = missing.filter(|_| read.address.is_some()) {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("Nothing gives `load:` its `{{{missing}}}`"),
                (load_at, "needs a value"),
                "What a route needs in its path comes from the page's own address, or from what the browser keeps.",
                format!("Put `{{{missing}}}` in the page's `path:`, or in `keeps:` in `application {{ }}`"),
            );
            return read;
        }
        let path: Vec<Segment> = read
            .address
            .iter()
            .flat_map(|(segments, _)| segments.clone())
            .collect();
        let refresh_on =
            get("refresh_on").and_then(|(member, key)| self.refresh_on(member, key, Some(&path)));
        let find_by = self.find_by(get("find_by"), route, load_at.clone());
        let listed = match &route.output {
            Some(Ty::List(item)) => Some((item.as_ref(), false)),
            Some(Ty::Opaque(name, args)) if name == "Page" && args.len() == 1 => {
                Some((&args[0], true))
            }
            _ => None,
        };
        let component = match get("component") {
            Some((member, key)) => {
                if let Some((_, span)) = get("each") {
                    self.report(
                        &rule::COMPONENT_USE_INVALID,
                        "A page has `each:` or `component:`, not both",
                        (span, "the component draws the list"),
                        "Both say what the list the page loads looks like.",
                        "Remove `each:`, and link to a row's page from the component's template",
                    );
                }
                read.uses = used(member);
                let page = Page {
                    segments: read
                        .address
                        .as_ref()
                        .map(|(segments, _)| segments.as_slice())
                        .unwrap_or_default(),
                    route,
                };
                let found = self.uses(member, key, &page);
                // What is wrong with it is told here, or where it is
                // declared.
                let Some(found) = found else {
                    return read;
                };
                Some(found)
            }
            None => None,
        };
        let shows = match (listed, &route.output) {
            (Some((Ty::Named(item), paged)), _) if boards => {
                let after = match paged {
                    true => self.after(route, load_at),
                    false => None,
                };
                Shows::Board(self.board(&get, item, &path, &load, (paged, after)))
            }
            _ if boards => {
                self.report(
                    &rule::JOURNEY_ROUTE_INVALID,
                    format!("`{load}` doesn't return a list"),
                    (load_at, "nothing to make cards of"),
                    "A board shows a card for each record its route returns.",
                    "Name a route whose `output:` is a `List` of an `Output`, or write a `page`",
                );
                return read;
            }
            (Some((Ty::Named(item), paged)), _) if component.is_some() => {
                self.about_one(&get, &load);
                Shows::Drawn {
                    item: item.clone(),
                    after: match paged {
                        true => self.after(route, load_at),
                        false => None,
                    },
                }
            }
            (Some((Ty::Named(item), paged)), _) => {
                self.about_one(&get, &load);
                let after = match paged {
                    true => self.after(route, load_at),
                    false => None,
                };
                Shows::List {
                    rows: self.each(get("each"), None, item, (&path, None, true)),
                    after,
                }
            }
            (None, Some(Ty::Named(output))) => {
                let rows = get("rows")
                    .and_then(|(member, key)| self.rows(member, key, output))
                    .map(|(field, item)| {
                        self.each(get("each"), Some(field), &item, (&path, None, true))
                    });
                if let Some((_, span)) = get("each")
                    && get("rows").is_none()
                {
                    self.report(
                        &rule::PAGE_PART_INVALID,
                        format!("`each:` is about a list's rows, and `{load}` returns one record"),
                        (span, "no rows"),
                        "`each:` says what a row of a list opens, and what can be done with it.",
                        format!("Add `rows: {output}.<field>` to list one of its fields, or load a route that returns a `List` or a `Page`"),
                    );
                }
                let facts = match get("show") {
                    Some((member, _)) => self.facts(member, output),
                    None => Vec::new(),
                };
                let page = button::Page {
                    segments: &path,
                    load: Some(&load),
                    output,
                    moving: None,
                    row: false,
                    card: None,
                };
                let before = self.out.len();
                let buttons = get("actions")
                    .map(|(member, _)| self.buttons("", member, &page))
                    .unwrap_or_default();
                let read = self.out.len() == before;
                let photo = get("photo").and_then(|(member, key)| {
                    let (value, held) = opened(member);
                    let field = self.photo_of(value.as_ref(), key, output)?;
                    let (mut follows, mut more) = (None, None);
                    for (what, member, key) in
                        self.items(held, "a photo", &["follows", "more"], &[])
                    {
                        match what {
                            "follows" => follows = self.follows(&member, key, &buttons, read),
                            _ => more = self.more_photos(&member, key, output),
                        }
                    }
                    Some((field, (follows, more)))
                });
                let (photo, besides) = photo.unzip();
                let (follows, more) = besides.unwrap_or_default();
                let price = get("price").and_then(|(member, key)| self.price(member, key, output));
                let map = get("map").and_then(|(member, key)| self.map(member, key, output));
                Shows::Record {
                    output: output.clone(),
                    photo,
                    follows,
                    more,
                    price,
                    map,
                    facts,
                    buttons,
                    rows,
                }
            }
            _ => {
                self.report(
                    &rule::JOURNEY_ROUTE_INVALID,
                    format!("`{load}` returns nothing a page can show"),
                    (load_at, "not a record or a list of them"),
                    "A page shows the fields of an `Output`, or a `List` or a `Page` of them.",
                    "Name a route whose `output:` is one of those",
                );
                return read;
            }
        };
        let timeline = match (&shows, get("timeline")) {
            (Shows::Record { output, .. }, Some((member, key))) => {
                self.timeline(member, key, output)
            }
            _ => None,
        };
        let chart = get("chart").and_then(|(member, key)| {
            let item = match &shows {
                Shows::List { rows, after: None }
                | Shows::Record {
                    rows: Some(rows), ..
                } => Some(rows.item.as_str()),
                _ => None,
            };
            self.chart(member, key, item)
        });
        let layout = match &shows {
            Shows::Record {
                output,
                facts,
                rows,
                ..
            } => {
                let texts = facts
                    .iter()
                    .filter(|name| is_text(self.lookup, output, name))
                    .count();
                let item = rows.as_ref().map(|rows| rows.item.as_str());
                self.layout(get("layout"), texts, "show", item)
            }
            Shows::List { rows, .. } => self.layout(get("layout"), 0, "show", Some(&rows.item)),
            _ => {
                if let Some((_, span)) = get("layout") {
                    self.report(
                        &rule::PAGE_PART_INVALID,
                        "`layout:` has nothing to lay out",
                        (span, "a board or a component is laid out already"),
                        "`layout:` says how a page's sections, the texts it shows of a record, or the rows of a list are laid out.",
                        "Remove `layout:`",
                    );
                }
                None
            }
        };
        let sort = match (&shows, listed) {
            (Shows::Record { .. } | Shows::Words { .. }, _) | (_, None) => {
                if let Some((_, span)) = get("sort") {
                    self.report(
                        &rule::PAGE_PART_INVALID,
                        format!("`sort:` is about a list, and `{load}` returns one record"),
                        (span, "nothing to put in order"),
                        "`sort:` names the orders people can put a page's list in.",
                        "Remove `sort:`, or load a route that returns a `List`",
                    );
                }
                Vec::new()
            }
            (
                Shows::Board(Board { item, .. })
                | Shows::Drawn { item, .. }
                | Shows::List {
                    rows: Listing { item, .. },
                    ..
                },
                Some((_, paged)),
            ) => {
                let each = if boards { "cards" } else { "rows" };
                self.sorts(&get, (item, each), &load, paged)
            }
        };
        let listed = matches!(shows, Shows::List { .. } | Shows::Drawn { .. });
        let picture = match get("picture") {
            Some((_, span)) if !listed => {
                self.report(
                    &rule::PAGE_PART_INVALID,
                    "`picture:` is for a list, or a page that loads nothing",
                    (span, if boards { "a board" } else { "this page shows one record" }),
                    "`picture:` is the app's own, the same for everyone, beside the title of a page of words or of a list.",
                    "Write `photo:` to show a `File` its route returns, or remove `picture:`",
                );
                None
            }
            Some((member, key)) => self.picture(member, key),
            None => None,
        };
        let found = match get("found") {
            Some((_, span)) if !listed => {
                self.report(
                    &rule::PAGE_PART_INVALID,
                    format!("`found:` is about a list, and `{load}` returns one record"),
                    (span, "nothing to count"),
                    "`found:` says how many there are of what a page lists.",
                    "Remove `found:`, or load a route that returns a `List` or a `Page`",
                );
                None
            }
            Some((member, key)) => self.counted(member, key, &path, &find_by),
            None => None,
        };
        if let Some((segments, _)) = &read.address {
            read.model = Some(Arc::new(PageModel {
                name: name.to_string(),
                segments: segments.clone(),
                load: Some(load),
                refresh_on,
                input: route.input.clone(),
                find_by,
                found,
                keeps,
                shows,
                picture,
                timeline,
                chart,
                sort,
                component,
                links,
                layout: layout.as_ref().map(|(layout, _)| *layout),
                written_by: layout.and_then(|(_, by)| by),
            }));
        }
        read
    }

    /// `layout: Layout.tabs`, for `parts` of what `item` lists, or for rows
    /// that are each a `row`; with the field that says who wrote each, for
    /// messages.
    fn layout(
        &mut self,
        written: Option<(&ast::Member, Span)>,
        parts: usize,
        item: &str,
        row: Option<&str>,
    ) -> Option<(Layout, Option<String>)> {
        let (member, key) = written?;
        let layout = self.one_of(member, key.clone(), &LAYOUT)?;
        let needs = match (layout, row) {
            (Layout::Grid | Layout::Row, Some(_)) => return Some((layout, None)),
            (Layout::Messages, Some(row)) => {
                return Some((layout, Some(self.written_by(key, row)?)));
            }
            (Layout::Grid | Layout::Row | Layout::Messages, None) => {
                let written = layout.written();
                self.report(
                    &rule::PAGE_PART_INVALID,
                    format!("`{written}` is for a list, and this page has none"),
                    (key, "no rows to lay out"),
                    "It lays out the rows of a page whose route returns a list, or those a record's page has under `rows:`.",
                    "Remove `layout:`, or write `Layout.columns`, `Layout.tabs` or `Layout.accordion`",
                );
                return None;
            }
            (_, Some(_)) if parts == 0 => {
                let written = layout.written();
                self.report(
                    &rule::PAGE_PART_INVALID,
                    format!("`{written}` is for words, and this page is a list"),
                    (key, "not how rows are laid out"),
                    "A list's rows can be `Layout.grid`, cards side by side, `Layout.row`, one row of them that slides, or `Layout.messages`, what people wrote to each other.",
                    "Write `layout: Layout.grid`, or remove it",
                );
                return None;
            }
            (Layout::Accordion, _) => 1,
            (Layout::Tabs | Layout::Columns, _) => 2,
        };
        if parts < needs {
            let kind = if item == "show" { " `Text` field" } else { "" };
            self.report(
                &rule::PAGE_PART_INVALID,
                "`layout:` has too little to lay out",
                (key, "nothing to move between"),
                "`layout:` is for the sections of a page of words, or for the texts a page shows of a record. An accordion needs one of them, and tabs and columns need two.",
                format!("Add another{kind} to `{item}:`, or remove `layout:`"),
            );
            return None;
        }
        Some((layout, None))
    }

    /// The field of `row` that says who wrote it: the one that is the `id`
    /// of someone who can sign in.
    fn written_by(&mut self, key: Span, row: &str) -> Option<String> {
        let callers = &crate::identity::identity(self.db, self.project).variants;
        let user = callers
            .iter()
            .find(|caller| caller.kind == jadpo_std::http::PrincipalKind::User)
            .map(|caller| caller.entity.clone());
        let fields = self.lookup.fields(row).unwrap_or_default();
        let by: Vec<String> = fields
            .iter()
            .filter(|field| {
                matches!(
                    field.declared.strip_nullable(),
                    Ty::Field(entity, named) if Some(entity) == user.as_ref() && *named == ["id"]
                )
            })
            .map(|field| field.name.clone())
            .collect();
        if let [by] = by.as_slice() {
            return Some(by.clone());
        }
        let who = user.map_or_else(
            || "the `id` of whoever `principal { user: }` names".to_string(),
            |user| format!("`{user}.id`"),
        );
        self.report(
            &rule::PAGE_PART_INVALID,
            format!("`Layout.messages` can't tell who wrote each `{row}`"),
            (
                key,
                match by.is_empty() {
                    true => "nothing says whose each is",
                    false => "more than one field could say it",
                },
            ),
            "Someone's own messages are on the other side from everyone else's. Jadpo tells by the one field of each row that is the `id` of someone who can sign in.",
            match by.is_empty() {
                true => format!("Add a field to `{row}` that is {who}"),
                false => format!("Leave one field of `{row}` that is {who}"),
            },
        );
        None
    }

    /// What a page that loads a list can't have.
    fn about_one<'m>(
        &mut self,
        get: &impl Fn(&str) -> Option<(&'m ast::Member, Span)>,
        load: &str,
    ) {
        for item in [
            "photo", "price", "map", "show", "timeline", "actions", "rows",
        ] {
            if let Some((_, span)) = get(item) {
                self.report(
                    &rule::PAGE_PART_INVALID,
                    format!("`{item}:` is about one record, and `{load}` returns a list"),
                    (span, "not for a list"),
                    "A list's page says what each row is in its words, and `each:` says what a row opens and what can be done with it.",
                    match item {
                        "actions" | "photo" | "price" | "map" => format!("Put `{item}:` in `each:`"),
                        _ => format!("Remove `{item}:`, or put it on the page a row opens"),
                    },
                );
            }
        }
    }

    /// `find_by:`, held to the route's input, and whatever that needs which
    /// nobody is asked.
    pub(super) fn find_by(
        &mut self,
        given: Option<(&ast::Member, Span)>,
        route: &RouteModel,
        load: Span,
    ) -> Vec<FieldModel> {
        let before = self.out.len();
        let empty: Vec<FieldDef> = Vec::new();
        let input = route.input.as_deref();
        let takes = input
            .and_then(|input| self.lookup.fields(input))
            .unwrap_or(&empty);
        let mut asked = Vec::new();
        let found = match (given, input) {
            (None, _) => Vec::new(),
            (Some((_, key)), None) => {
                self.report(
                    &rule::PAGE_PART_INVALID,
                    format!("`{}` can't be searched", route.label()),
                    (key, "nothing takes these"),
                    "A page is searched by what its route's input takes.",
                    "Give the route an `input:`, or remove `find_by:`",
                );
                return Vec::new();
            }
            (Some((member, key)), Some(input)) => {
                let found = self.fields(member, input, takes, &mut asked, None);
                if found.is_empty() && self.out.len() == before {
                    self.report(
                        &rule::PAGE_PART_INVALID,
                        "`find_by:` asks for nothing",
                        (key.clone(), "no fields"),
                        "`find_by:` lists what people can narrow the page down by.",
                        "Write `find_by: [<field>]`, or remove it",
                    );
                }
                if let Some(many) = found.iter().find(|field| field.rows.is_some()) {
                    self.report(
                        &rule::PAGE_PART_INVALID,
                        format!("`{}` asks how many of each", many.name),
                        (key, "a basket"),
                        "A page is searched by what is picked, one or several, and not by how many of each.",
                        format!(
                            "Give the route a list of ids or of an enum's values, or leave out `{}`",
                            many.name
                        ),
                    );
                }
                found
            }
        };
        let missing: Vec<String> = takes
            .iter()
            .filter(|field| required(field))
            .filter(|field| !asked.iter().any(|(held, _)| *held == field.name))
            .map(|field| format!("`{}`", field.name))
            .collect();
        if !missing.is_empty() && self.out.len() == before {
            let list = crate::and_list(&missing);
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("Nothing gives `load:` its {list}"),
                (load, "needs a value"),
                "The page is opened before anyone has filled anything in, so its route has to answer without.",
                format!("Make {list} `optional: true` or give it a `default:`"),
            );
        }
        // An answer nobody has given yet can't be needed either.
        let needed = takes
            .iter()
            .find(|field| required(field) && found.iter().any(|held| held.name == field.name));
        if let (Some(needed), Some((_, at))) = (needed, asked.first()) {
            self.report(
                &rule::PAGE_PART_INVALID,
                format!("The page can't open before `{}` is given", needed.name),
                (at.clone(), "always needed"),
                "Someone who opens the page hasn't searched yet, so the route has to answer without it.",
                format!("Make `{}` `optional: true`", needed.name),
            );
        }
        found
    }

    /// `found: GET /clothes/count`: a route that counts what the page lists,
    /// searched by all the page is.
    fn counted(
        &mut self,
        member: &ast::Member,
        key: Span,
        path: &[Segment],
        find_by: &[FieldModel],
    ) -> Option<Found> {
        let at = member
            .value()
            .map_or_else(|| key.clone(), |value| self.span(&value));
        let (load, route) = self.route(member, key, &FOUND)?;
        let has = params(path);
        if let Some(missing) = params(&route.segments)
            .into_iter()
            .find(|name| !has.contains(name))
        {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("Nothing gives `found:` its `{{{missing}}}`"),
                (at, "needs a value"),
                "What the route that counts needs in its path comes from the page's own address.",
                format!("Put `{{{missing}}}` in the page's `path:`, or count with a route that doesn't need it"),
            );
            return None;
        }
        let output = match &route.output {
            Some(Ty::Named(output)) if self.lookup.fields(output).is_some() => output.clone(),
            _ => {
                self.report(
                    &rule::JOURNEY_ROUTE_INVALID,
                    format!("`{load}` doesn't return one record"),
                    (at, "nothing to say how many"),
                    FOUND.reason,
                    "Name a route whose `output:` is an `Output` with the number in a field",
                );
                return None;
            }
        };
        let takes = route
            .input
            .as_deref()
            .and_then(|input| self.lookup.fields(input))
            .unwrap_or_default();
        // A filter it doesn't know would leave it counting others too.
        let ignored = find_by.iter().find(|asked| {
            !takes
                .iter()
                .any(|field| field.name == asked.name && field.header.is_none())
        });
        if let Some(ignored) = ignored {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("`{load}` doesn't take `{}`", ignored.name),
                (at, "would count others too"),
                "The page is searched by it, so a count that leaves it out isn't of what the page shows.",
                format!("Add `{}` to the input of `{load}`", ignored.name),
            );
            return None;
        }
        if let Some(needed) = takes.iter().find(|field| required(field)) {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("Nothing gives `found:` its `{}`", needed.name),
                (at, "needs a value"),
                "The page is opened before anyone has searched it, so the route has to answer without.",
                format!("Make `{}` `optional: true` or give it a `default:`", needed.name),
            );
            return None;
        }
        Some(Found { load, output })
    }

    /// The field of a `Page` route's input that asks for the rows after.
    fn after(&mut self, route: &RouteModel, load: Span) -> Option<String> {
        let found = route
            .input
            .as_deref()
            .and_then(|input| self.lookup.fields(input))
            .into_iter()
            .flatten()
            .find(|field| {
                let ty = match &field.declared {
                    Ty::Nullable(inner) => inner.as_ref(),
                    ty => ty,
                };
                *ty == Ty::Prim(Prim::PageCursor)
                    || self.lookup.base_prim(ty) == Some(Prim::PageCursor)
            })
            .map(|field| field.name.clone());
        if found.is_none() {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("`{}` can't be asked for more rows", route.label()),
                (load, "no `PageCursor` in its input"),
                "It returns a `Page`, so there can be more rows than are shown, and nobody could reach them.",
                "Give its `Input` a field such as `after: PageCursor { optional: true }`",
            );
        }
        found
    }

    /// `photo: StyleView.picture`: the field of `of` that holds the picture
    /// shown of it.
    pub(super) fn photo(&mut self, member: &ast::Member, key: Span, of: &str) -> Option<String> {
        let (value, held) = opened(member);
        if held.is_some() {
            self.report(
                &rule::PAGE_PART_INVALID,
                "`photo:` holds nothing here",
                (key.clone(), "a field alone"),
                "Only the photo of a page about one record can follow what someone chooses on it, or have more after it.",
                format!("Write `photo: {of}.<field>` alone"),
            );
        }
        self.photo_of(value.as_ref(), key, of)
    }

    /// `photo: GarmentView.photo { follows: colour_id }`: the answer that
    /// one of the page's own `buttons` asks for, whose choices have pictures
    /// of their own. `read` is whether the buttons had nothing wrong.
    fn follows(
        &mut self,
        held: &ast::Member,
        key: Span,
        buttons: &[ButtonModel],
        read: bool,
    ) -> Option<String> {
        let value = held.value();
        let span = value.as_ref().map_or(key, |value| self.span(value));
        let named = value
            .as_ref()
            .and_then(tree::dotted)
            .filter(|(_, rest)| rest.is_empty())
            .and_then(|(name, _)| tree::name_ref_text(&name));
        let mut fields = buttons.iter().flat_map(|button| &button.fields);
        let pictured = |field: &FieldModel| {
            !field.many
                && field.rows.is_none()
                && field
                    .choices
                    .as_ref()
                    .is_some_and(|held| held.photo.is_some())
        };
        let Some(named) = named else {
            self.report(
                &rule::PAGE_PART_INVALID,
                "`follows:` doesn't name an answer",
                (span, "not an answer"),
                "The photo gives way to the picture of what someone chooses for one of the page's buttons.",
                "Write `follows: <field>`, a field one of the page's buttons asks for",
            );
            return None;
        };
        if fields
            .clone()
            .any(|field| field.name == named && pictured(field))
        {
            return Some(named);
        }
        if !read {
            return None;
        }
        match fields.any(|field| field.name == named) {
            true => self.report(
                &rule::PAGE_PART_INVALID,
                format!("`{named}` has no pictures to follow"),
                (span, "no `photo:` of its own"),
                "The photo gives way to the picture of the one choice someone makes.",
                format!("Give `{named}` a `photo:` where the button asks for it, and one answer only"),
            ),
            false => self.report(
                &rule::PAGE_PART_INVALID,
                format!("Nothing on the page asks for `{named}`"),
                (span, "not asked for"),
                "The photo gives way to the picture of what someone chooses for one of the page's buttons.",
                "Name a field in the `fields:` of one of the page's `actions:`",
            ),
        }
        None
    }

    /// The field of `of` that `value` names, which holds a file.
    fn photo_of(&mut self, value: Option<&Expr>, key: Span, of: &str) -> Option<String> {
        let span = value.map_or(key, |value| self.span(value));
        let named = value.and_then(tree::dotted).and_then(|(first, rest)| {
            let [field] = rest.as_slice() else {
                return None;
            };
            (self.lookup.canonical_name(&tree::name_ref_text(&first)?) == of)
                .then(|| tree::name_ref_text(field))?
        });
        let files: Vec<String> = self
            .lookup
            .fields(of)
            .unwrap_or_default()
            .iter()
            .filter(|field| {
                matches!(
                    self.lookup.structure(field.declared.strip_nullable()),
                    Ty::Opaque(held, args) if args.is_empty() && held == jadpo_std::files::FILE
                )
            })
            .map(|field| field.name.clone())
            .collect();
        let found = files.iter().find(|file| named.as_ref() == Some(file));
        if found.is_none() {
            let all: Vec<String> = files.iter().map(|file| format!("`{of}.{file}`")).collect();
            self.report(
                &rule::PAGE_PART_INVALID,
                "`photo:` isn't a file the page is given",
                (span, "not a file its route returns"),
                "A page shows a picture from a `File` field of what its route returns.",
                match all.is_empty() {
                    true => format!("Pick a `File` field into `{of}`, and name it here"),
                    false => format!("Use {}", crate::or_list(&all)),
                },
            );
        }
        found.cloned()
    }

    /// `more: GarmentView.others { photo: PhotoView.file }`: the pictures
    /// after the first.
    fn more_photos(&mut self, member: &ast::Member, key: Span, output: &str) -> Option<Photos> {
        let (value, held) = opened(member);
        let (field, item) = self.listed("more", value.as_ref(), key.clone(), output)?;
        let items = self.items(held, "more photos", &["photo"], &[]);
        let Some((_, member, key)) = items.first() else {
            self.report(
                &rule::PAGE_PART_INVALID,
                "`more:` doesn't say where each picture is",
                (key, "no `photo:`"),
                "Each of them is a record, and one of its fields holds the file.",
                format!("Write `more: {output}.{field} {{ photo: {item}.<field> }}`"),
            );
            return None;
        };
        let photo = self.photo_of(member.value().as_ref(), key.clone(), &item)?;
        Some(Photos { field, item, photo })
    }

    /// `price: GarmentView.price { was: GarmentView.was_price }`.
    fn price(&mut self, member: &ast::Member, key: Span, of: &str) -> Option<Price> {
        let (value, held) = opened(member);
        let field = self.money("price", value.as_ref(), key, of)?;
        let items = self.items(held, "a price", &["was"], &[]);
        let was = match items.first() {
            Some((_, member, key)) => {
                Some(self.money("was", member.value().as_ref(), key.clone(), of)?)
            }
            None => None,
        };
        Some(Price { field, was })
    }

    /// `map: ShopView.place`: where it is.
    pub(super) fn map(&mut self, member: &ast::Member, key: Span, of: &str) -> Option<String> {
        let value = member.value();
        let span = value.as_ref().map_or(key, |value| self.span(value));
        let named = self.field_of(value.as_ref(), of);
        let fields = self.lookup.fields(of).unwrap_or_default().iter();
        let all: Vec<String> = fields
            .filter(|field| leads_out(self.lookup, &field.declared) == Some(LeadsOut::Map))
            .map(|field| field.name.clone())
            .collect();
        let found = named.filter(|named| all.contains(named));
        if found.is_none() {
            let all: Vec<String> = all.iter().map(|held| format!("`{of}.{held}`")).collect();
            self.report(
                &rule::PAGE_PART_INVALID,
                "`map:` isn't a place the page is given",
                (span, "not a `Point` its route returns"),
                "A page puts a pin on its map where a `Point` field of what its route returns says.",
                match all.is_empty() {
                    true => format!("Give `{of}` a `Point` field, and name it here"),
                    false => format!("Use {}", crate::or_list(&all)),
                },
            );
        }
        found
    }

    /// The field of `of` that `value` names, which holds money.
    fn money(&mut self, item: &str, value: Option<&Expr>, key: Span, of: &str) -> Option<String> {
        let span = value.map_or(key, |value| self.span(value));
        let named = self.field_of(value, of);
        let all: Vec<String> = self
            .lookup
            .fields(of)
            .unwrap_or_default()
            .iter()
            .filter(|field| {
                matches!(
                    self.lookup.structure(field.declared.strip_nullable()),
                    Ty::Prim(Prim::Money)
                )
            })
            .map(|field| field.name.clone())
            .collect();
        let found = named.filter(|named| all.contains(named));
        if found.is_none() {
            let all: Vec<String> = all.iter().map(|held| format!("`{of}.{held}`")).collect();
            self.report(
                &rule::PAGE_PART_INVALID,
                format!("`{item}:` isn't money the page is given"),
                (span, "not money its route returns"),
                "A page says what a record costs from a `Money` field of what its route returns.",
                match all.is_empty() {
                    true => format!("Give `{of}` a `Money` field, and name it here"),
                    false => format!("Use {}", crate::or_list(&all)),
                },
            );
        }
        found
    }

    /// The field `value` names, when it is one of `of`: `GarmentView.price`.
    pub(super) fn field_of(&self, value: Option<&Expr>, of: &str) -> Option<String> {
        let (first, rest) = value.and_then(tree::dotted)?;
        let [field] = rest.as_slice() else {
            return None;
        };
        (self.lookup.canonical_name(&tree::name_ref_text(&first)?) == of)
            .then(|| tree::name_ref_text(field))?
    }

    /// `rows: BasketView.lines`: the list the page's record holds, as its
    /// field and what each row is.
    pub(super) fn rows(
        &mut self,
        member: &ast::Member,
        key: Span,
        output: &str,
    ) -> Option<(String, String)> {
        self.listed("rows", member.value().as_ref(), key, output)
    }

    /// The field of `output` that `value` names, which holds a list, and
    /// what each in it is.
    pub(super) fn listed(
        &mut self,
        what: &str,
        value: Option<&Expr>,
        key: Span,
        output: &str,
    ) -> Option<(String, String)> {
        let span = value.map_or(key, |value| self.span(value));
        let named = value.and_then(tree::dotted).and_then(|(first, rest)| {
            let [field] = rest.as_slice() else {
                return None;
            };
            (self.lookup.canonical_name(&tree::name_ref_text(&first)?) == output)
                .then(|| tree::name_ref_text(field))?
        });
        let lists: Vec<(String, String)> = self
            .lookup
            .fields(output)
            .unwrap_or_default()
            .iter()
            .filter_map(|field| match self.lookup.structure(&field.declared) {
                Ty::List(item) => match *item {
                    Ty::Named(item) if self.lookup.fields(&item).is_some() => {
                        Some((field.name.clone(), item))
                    }
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let found = lists
            .iter()
            .find(|(field, _)| named.as_ref() == Some(field))
            .cloned();
        if found.is_none() {
            let all: Vec<String> = lists
                .iter()
                .map(|(field, _)| format!("`{output}.{field}`"))
                .collect();
            self.report(
                &rule::PAGE_PART_INVALID,
                format!("`{what}:` isn't a list the page is given"),
                (span, "not a list of what its route returns"),
                match what {
                    "timeline" => "A timeline shows the stages one of the record's fields lists.",
                    "rows" => {
                        "A page that shows one record can list the rows one of its fields holds."
                    }
                    _ => "A page about one record can show the pictures one of its fields lists.",
                },
                match all.is_empty() {
                    true => format!("Give `{output}` a field that is a `List` of an `Output`"),
                    false => format!("Use {}", crate::or_list(&all)),
                },
            );
        }
        found
    }

    /// `each: { goes_to: /styles/{style_id} actions: { } }`: the page a row
    /// opens, what it shows and what can be done with it. `card` is the
    /// board's card that holds the list, and `maps` whether there is a place
    /// for a map of them.
    pub(super) fn each(
        &mut self,
        given: Option<(&ast::Member, Span)>,
        field: Option<String>,
        item: &str,
        (path, card, maps): (&[Segment], Option<&str>, bool),
    ) -> Listing {
        let mut out = Listing {
            field,
            item: item.to_string(),
            opens: None,
            photo: None,
            price: None,
            map: None,
            facts: Vec::new(),
            buttons: Vec::new(),
        };
        let Some((member, _)) = given else {
            return out;
        };
        let mut chosen = None;
        let all = [
            "goes_to", "chosen", "photo", "price", "show", "actions", "map",
        ];
        let known = match maps {
            true => all.as_slice(),
            false => &all[..all.len() - 1],
        };
        for (what, entry, key) in self.items(member.block(), "a list's `each:`", known, &[]) {
            if what == "goes_to" {
                out.opens = self.opened("goes_to", &entry, key, item);
                continue;
            }
            if what == "chosen" {
                chosen = Some((entry, key));
                continue;
            }
            if what == "photo" {
                out.photo = self.photo(&entry, key, item);
                continue;
            }
            if what == "price" {
                out.price = self.price(&entry, key, item);
                continue;
            }
            if what == "map" {
                out.map = self.map(&entry, key, item);
                continue;
            }
            if what == "show" {
                out.facts = self.facts(&entry, item);
                continue;
            }
            let page = button::Page {
                segments: path,
                load: None,
                output: item,
                moving: None,
                row: true,
                card,
            };
            out.buttons = self.buttons("", &entry, &page);
        }
        if let Some((entry, key)) = chosen {
            self.already(&entry, key, item, &mut out.opens);
        }
        out
    }

    /// `chosen: [dye_id]`: the questions of the page a row `opens` that the
    /// row answers.
    fn already(&mut self, member: &ast::Member, key: Span, item: &str, opens: &mut Option<Opens>) {
        const REASON: &str = "The page it opens can start with something chosen already, which the record's field of the same name says, or its `id`.";
        let Some(opens) = opens else {
            self.report(
                &rule::PAGE_LINK_INVALID,
                "`chosen:` is for a row that opens a page",
                (key, "no `goes_to:`"),
                REASON,
                "Add `goes_to: /<path>`, or remove `chosen:`",
            );
            return;
        };
        let names: Vec<(String, Span)> = match member.value() {
            Some(Expr::ListExpr(list)) => list
                .exprs()
                .map(|name| (tree::written(ast::AstNode::syntax(&name)), self.span(&name)))
                .collect(),
            _ => Vec::new(),
        };
        if names.is_empty() {
            self.report(
                &rule::PAGE_LINK_INVALID,
                "`chosen:` doesn't list what is chosen",
                (key, "not a list of questions"),
                REASON,
                "Write `chosen: [<question>]`",
            );
            return;
        }
        for (name, span) in names {
            let Some(by) = self.filled(item, &name) else {
                self.report(
                    &rule::PAGE_LINK_INVALID,
                    format!("`{item}` doesn't say its `{name}`"),
                    (span, "nothing to choose it by"),
                    REASON,
                    format!("Add `{name}` or `id` to `{item}`, or remove it from `chosen:`"),
                );
                continue;
            };
            if !opens.chosen.iter().any(|(held, _)| *held == name) {
                opens.chosen.push((name, by));
            }
        }
        if let Some((held, _, _)) = self
            .leads
            .iter_mut()
            .rev()
            .find(|(held, _, _)| held.segments == opens.segments && held.from == opens.from)
        {
            held.chosen.clone_from(&opens.chosen);
        }
    }

    /// The page `named:` opens, its address filled in from `item`.
    pub(super) fn opened(
        &mut self,
        named: &str,
        member: &ast::Member,
        key: Span,
        item: &str,
    ) -> Option<Opens> {
        let (segments, span) = self.leads_to(named, member, key)?;
        let mut from = Vec::new();
        for name in params(&segments) {
            let Some(found) = self.filled(item, name) else {
                self.report(
                    &rule::PAGE_LINK_INVALID,
                    format!("`{item}` doesn't say its `{{{name}}}`"),
                    (span, "nothing to fill it with"),
                    "The address is filled in from the record: a row of a list, or what the page is about.",
                    format!("Add `{name}` or `id` to `{item}`"),
                );
                return None;
            };
            from.push((name.to_string(), found));
        }
        let opens = Opens {
            segments,
            from,
            chosen: Vec::new(),
        };
        self.leads
            .push((opens.clone(), Some(item.to_string()), span));
        Some(opens)
    }

    /// The field of a row that fills the placeholder `name`: the one called
    /// that, or its `id`.
    pub(super) fn filled(&self, item: &str, name: &str) -> Option<String> {
        let fields = self.lookup.fields(item).unwrap_or_default();
        [name, "id"]
            .into_iter()
            .find(|wanted| fields.iter().any(|field| field.name == *wanted))
            .map(ToString::to_string)
    }

    /// `links: { book: /repairs }`: other pages, whose address is always
    /// the same. One that looks like a button is written
    /// `book: { goes_to: /repairs button: Button.primary }`.
    ///
    /// One on `every_page` may say how many there are of what it leads to. One
    /// on the page of one `record` may lead to another the record names.
    pub(super) fn links(
        &mut self,
        member: &ast::Member,
        every_page: bool,
        record: Option<&str>,
    ) -> Vec<Link> {
        let known: &[&'static str] = match (every_page, record) {
            (true, _) => &["goes_to", "button", "count", "on_press", "shown_to", "icon"],
            (false, Some(_)) => &["goes_to", "chosen", "button"],
            (false, None) => &["goes_to", "button"],
        };
        let mut out: Vec<Link> = Vec::new();
        for (name, entry) in self.members(member.block()) {
            let Some(text) = tree::name_text(&name) else {
                continue;
            };
            let key = self.span(&name);
            // A heading in the footer, whose links are read on their own.
            if every_page && super::every_page::held(&entry).is_some() {
                continue;
            }
            if out.iter().any(|held| held.name == text) {
                self.report(
                    &rule::PAGE_LINK_INVALID,
                    format!("`{text}` is given twice"),
                    (key, "given again"),
                    "Each link has its own name, which its words are kept under.",
                    format!("Rename one `{text}`"),
                );
                continue;
            }
            let (mut look, mut goes_to, mut count) = (None, None, None);
            let (mut on_press, mut shown_to, mut chosen) = (None, None, None);
            let mut icon = None;
            if entry.block().is_some() {
                let held = self.items(entry.block(), "a link", known, &[]);
                for (what, member, key) in held {
                    match what {
                        "goes_to" => goes_to = Some((member, key)),
                        "chosen" => chosen = Some((member, key)),
                        "count" => count = self.link_count(&text, &member, key),
                        "on_press" => on_press = Some((member, key)),
                        "shown_to" => shown_to = self.shown_to(&member, key),
                        "icon" => icon = self.icon(&member, key),
                        _ => look = Some((member, key)),
                    }
                }
            }
            let look = look.and_then(|(member, key)| match on_press {
                Some(_) => self.look(&member, key),
                None => self.link_look(&text, &member, key),
            });
            let on_press = match on_press {
                Some((member, pressed)) => {
                    let label = self.link_press(&text, &member, pressed.clone());
                    if goes_to.is_none() || count.is_some() {
                        let (message, label, next) = match count.is_some() {
                            true => (
                                format!("`{text}` is a button, and counts something"),
                                "a button",
                                "Remove `count:`, or give the count to a link of its own",
                            ),
                            false => (
                                format!("`{text}` doesn't say which page comes next"),
                                "needs `goes_to:`",
                                "Add `goes_to: /<path>`, such as `goes_to: /`",
                            ),
                        };
                        self.report(
                            &rule::PAGE_LINK_INVALID,
                            message,
                            (pressed, label),
                            "A button on every page is pressed from any of them, so it says itself where whoever pressed it is taken.",
                            next,
                        );
                        continue;
                    }
                    if label.is_none() {
                        continue;
                    }
                    label
                }
                None => None,
            };
            let about = record.filter(|_| {
                let to = goes_to.as_ref().map_or(&entry, |(member, _)| member);
                chosen.is_some()
                    || matches!(to.value(), Some(Expr::RoutePathExpr(path))
                    if self.segments(path.route_path()).is_ok_and(|path| !params(&path).is_empty()))
            });
            if let Some(item) = about {
                let mut opens = match goes_to {
                    Some((member, key)) => self.opened("goes_to", &member, key, item),
                    None => self.opened(&text, &entry, key.clone(), item),
                };
                if let Some((entry, key)) = chosen
                    && opens.is_some()
                {
                    self.already(&entry, key, item, &mut opens);
                }
                if let Some(opens) = opens {
                    out.push(Link {
                        name: text,
                        segments: opens.segments.clone(),
                        away: None,
                        opens: Some(opens),
                        look,
                        count: None,
                        on_press: None,
                        shown_to: None,
                        icon: None,
                    });
                }
                continue;
            }
            let (named, entry, key) = match goes_to {
                Some((member, key)) => ("goes_to", member, key),
                None => (text.as_str(), entry, key),
            };
            if every_page
                && on_press.is_none()
                && let Some(away) = away(&entry)
            {
                if count.is_some() {
                    self.report(
                        &rule::PAGE_LINK_INVALID,
                        format!("`{text}` leads to another site, and counts something"),
                        (key, "another site"),
                        "`count:` says how many there are of what one of the app's own pages shows.",
                        "Remove `count:`",
                    );
                    continue;
                }
                out.push(Link {
                    name: text,
                    segments: Vec::new(),
                    away: Some(away),
                    opens: None,
                    look,
                    count: None,
                    on_press: None,
                    shown_to,
                    icon,
                });
                continue;
            }
            let Some((segments, span)) = self.leads_to(named, &entry, key) else {
                continue;
            };
            if let Some(needs) = params(&segments).first() {
                self.report(
                    &rule::PAGE_LINK_INVALID,
                    format!("Nothing gives `{text}` its `{{{needs}}}`"),
                    (span, "needs a value"),
                    "This link leads to the same page for everyone. A page about one record is opened from its row in a list, or from the page of a record that names it.",
                    "Link to a page whose `path:` has no placeholder",
                );
                continue;
            }
            self.leads.push((
                Opens {
                    segments: segments.clone(),
                    from: Vec::new(),
                    chosen: Vec::new(),
                },
                None,
                span,
            ));
            out.push(Link {
                name: text,
                segments,
                away: None,
                opens: None,
                look,
                count,
                on_press,
                shown_to,
                icon,
            });
        }
        out
    }

    /// How the link `name` looks: any button but one that deletes, which a
    /// link never does.
    fn link_look(&mut self, name: &str, member: &ast::Member, key: Span) -> Option<Look> {
        let look = self.look(member, key.clone())?;
        if look == Look::Destructive {
            self.report(
                &rule::PAGE_LINK_INVALID,
                format!("`{name}` only opens a page, so it can't look like it deletes something"),
                (key, "for a button"),
                "`Button.destructive` is for a button whose route deletes or cancels, and a link calls no route.",
                "Write `button: Button.secondary`",
            );
            return None;
        }
        Some(look)
    }

    /// `on_press: DELETE /api/session`, for a button on every page. No page
    /// says what its route is about, so it is one that needs nothing.
    fn link_press(&mut self, link: &str, member: &ast::Member, key: Span) -> Option<String> {
        let at = member
            .value()
            .map_or_else(|| key.clone(), |value| self.span(&value));
        let (label, route) = self.route(member, key, &button::ON_PRESS)?;
        let asks = route
            .input
            .as_deref()
            .and_then(|input| self.lookup.fields(input))
            .and_then(|fields| fields.iter().find(|field| required(field)));
        let needs = params(&route.segments)
            .first()
            .map(ToString::to_string)
            .or_else(|| asks.map(|field| field.name.clone()));
        if let Some(needs) = needs {
            self.report(
                &rule::PAGE_LINK_INVALID,
                format!("Nothing gives `{link}` its `{needs}`"),
                (at, "needs a value"),
                "The same button is on every page, so it can only do what needs nothing said, such as signing out.",
                "Name a route that needs nothing, or put the button on the page it is about",
            );
            return None;
        }
        Some(label)
    }

    /// `shown_to: Viewer.signed_in`: who sees a link on every page.
    fn shown_to(&mut self, member: &ast::Member, key: Span) -> Option<Viewer> {
        let value = member.value();
        let written = value
            .as_ref()
            .and_then(tree::dotted)
            .and_then(|(first, rest)| {
                let [variant] = rest.as_slice() else {
                    return None;
                };
                (tree::name_ref_text(&first)? == VIEWER).then(|| tree::name_ref_text(variant))?
            });
        let found = Viewer::NAMES
            .iter()
            .find(|(name, _)| written.as_deref() == Some(*name));
        let span = value.map_or(key, |value| self.span(&value));
        let Some((_, visitor)) = found else {
            self.report(
                &rule::PAGE_LINK_INVALID,
                "`shown_to:` doesn't say who sees it",
                (span, "neither signed in nor signed out"),
                "A link on every page is for everyone unless it says otherwise. What a page itself holds is kept by its route's policy, whoever sees a link to it.",
                "Write `shown_to: Viewer.signed_in` or `shown_to: Viewer.signed_out`",
            );
            return None;
        };
        if crate::identity::identity(self.db, self.project)
            .cookie()
            .is_none()
        {
            self.report(
                &rule::PAGE_LINK_INVALID,
                "Nobody is signed in on this app's pages",
                (span, "always the same"),
                "A page knows who is signed in by the browser session, and the app has none.",
                "Remove `shown_to:`, or add `browser_session:` to the app's `authentication`",
            );
            return None;
        }
        Some(*visitor)
    }

    /// `count: { from: GET /api/baskets/{basket_id} name: BasketView.lines }`:
    /// how many there are of what the link `name` leads to. Its route is
    /// read for every page, so nothing but what the browser keeps can fill
    /// its placeholders.
    fn link_count(&mut self, link: &str, member: &ast::Member, key: Span) -> Option<Count> {
        let items = self.items(member.block(), "a count", &["from", "name"], &[]);
        let get = |item: &str| items.iter().find(|(held, _, _)| *held == item);
        let (Some((_, from, from_key)), Some((_, shows, shows_key))) = (get("from"), get("name"))
        else {
            self.report(
                &rule::PAGE_LINK_INVALID,
                "`count:` doesn't say what is counted",
                (key, "needs `from:` and `name:`"),
                COUNTED.reason,
                "Write `count: { from: GET /<path> name: <Output>.<field> }`",
            );
            return None;
        };
        let at = |member: &ast::Member, key: &Span, reader: &Self| {
            let value = member.value();
            value.map_or_else(|| key.clone(), |value| reader.span(&value))
        };
        let from_at = at(from, from_key, self);
        let (label, route) = self.route(from, from_key.clone(), &COUNTED)?;
        let kept = super::kept_records(self.db, self.project);
        if let Some(needs) = params(&route.segments)
            .into_iter()
            .find(|name| !kept.fills(route, name))
        {
            self.report(
                &rule::PAGE_LINK_INVALID,
                format!("Nothing gives `{link}` its `{{{needs}}}`"),
                (from_at, "needs a value"),
                "The same count is on every page, so only something the browser keeps can say whose it is.",
                format!("Name a route with no placeholder, or keep `{needs}` under `keeps:`"),
            );
            return None;
        }
        let output = match &route.output {
            Some(Ty::Named(output)) if self.lookup.fields(output).is_some() => output.clone(),
            _ => {
                self.report(
                    &rule::JOURNEY_ROUTE_INVALID,
                    format!("`{label}` doesn't return one record"),
                    (from_at, "nothing to count by"),
                    COUNTED.reason,
                    "Name a route whose output is one type with fields",
                );
                return None;
            }
        };
        let shows_at = at(shows, shows_key, self);
        let numbers: Vec<String> = self
            .lookup
            .fields(&output)
            .unwrap_or_default()
            .iter()
            .filter(|field| self.lookup.representation(&field.declared) == Some(Prim::Int))
            .map(|field| field.name.clone())
            .collect();
        let named = shows
            .value()
            .as_ref()
            .and_then(tree::dotted)
            .and_then(|(first, rest)| {
                let [field] = rest.as_slice() else {
                    return None;
                };
                (self.lookup.canonical_name(&tree::name_ref_text(&first)?) == output)
                    .then(|| tree::name_ref_text(field))?
            });
        let found = numbers.iter().find(|name| named.as_ref() == Some(name));
        if found.is_none() {
            let all: Vec<String> = numbers
                .iter()
                .map(|name| format!("`{output}.{name}`"))
                .collect();
            self.report(
                &rule::PAGE_LINK_INVALID,
                "`count:` isn't a number",
                (shows_at, "not a number its route returns"),
                "A count is an `Int` field of what its route returns.",
                match all.is_empty() {
                    true => format!("Add an `Int` field to `{output}`, and name it here"),
                    false => format!("Use {}", crate::or_list(&all)),
                },
            );
        }
        Some(Count {
            from: label,
            output,
            shows: found.cloned()?,
        })
    }

    pub(super) fn leads_to(
        &mut self,
        item: &str,
        member: &ast::Member,
        key: Span,
    ) -> Option<(Vec<Segment>, Span)> {
        let value = member.value();
        let span = value.as_ref().map_or(key, |value| self.span(value));
        let segments = match value {
            Some(Expr::RoutePathExpr(path)) => self.segments(path.route_path()).ok(),
            _ => None,
        };
        let Some(segments) = segments else {
            self.report(
                &rule::PAGE_LINK_INVALID,
                format!("`{item}:` doesn't say which page"),
                (span, "not a page's address"),
                "A page is named by its address, as its `path:` writes it.",
                format!("Write `{item}: /<path>`, with each placeholder as `{{<name>}}`"),
            );
            return None;
        };
        Some((segments, span))
    }

    /// `show: [price, about]`: fields of the record, each beside its name.
    pub(super) fn facts(&mut self, member: &ast::Member, output: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let fields = self.lookup.fields(output).unwrap_or_default();
        let Some(Expr::ListExpr(list)) = member.value() else {
            let span = self.span(member);
            self.report(
                &rule::PAGE_PART_INVALID,
                "`show:` doesn't list what to show",
                (span, "not a list of fields"),
                "A page shows fields its route returns, each beside the name its words give it.",
                "Write `show: [<field>]`",
            );
            return out;
        };
        for name in list.exprs() {
            let written = tree::written(jadpo_syntax::ast::AstNode::syntax(&name));
            let span = self.span(&name);
            let field = fields.iter().find(|field| field.name == written);
            let problem = match field {
                Some(_) if out.contains(&written) => {
                    self.report(
                        &rule::PAGE_PART_INVALID,
                        format!("`{written}` is shown twice"),
                        (span, "shown again"),
                        "Each field is shown once.",
                        format!("Remove one `{written}`"),
                    );
                    continue;
                }
                Some(field)
                    if shown(self.lookup, &field.declared)
                        || leads_out(self.lookup, &field.declared).is_some() =>
                {
                    out.push(written);
                    continue;
                }
                Some(_) => Diagnostic::new(
                    &rule::PAGE_PART_INVALID,
                    format!("A page can't show `{output}.{written}` yet"),
                )
                .at(span.clone(), "not a single value people read")
                .reason("`show:` takes text, numbers, money, dates, times, yes or no, an enum whose values hold nothing, a `Point`, and a `File` or a `List` of them."),
                None => Diagnostic::new(
                    &rule::PAGE_PART_INVALID,
                    format!("`{output}` has no field `{written}`"),
                )
                .at(span.clone(), "the page isn't given it")
                .reason("A page shows only what its route returns."),
            };
            let near = nearest(&written, fields.iter().map(|field| field.name.as_str()))
                .filter(|_| field.is_none());
            self.out.push(match near {
                Some(near) => problem
                    .next(format!("Use `{near}` instead of `{written}`"))
                    .edit(span, near),
                None if field.is_none() => {
                    problem.next(format!("Add `{written}` to `{output}`, or remove it"))
                }
                None => problem.next(format!(
                    "Remove `{written}`, or write it into the page's words"
                )),
            });
        }
        out
    }
}

/// What `member` is and what it holds besides: `GarmentView.photo` and the
/// block after it.
fn opened(member: &ast::Member) -> (Option<Expr>, Option<ast::MemberList>) {
    match member.value() {
        Some(Expr::RecordExpr(record)) => (record.expr(), record.member_list()),
        value => (value, member.block()),
    }
}

/// Whether the field `name` of `output` is text, which may be long.
pub fn is_text(lookup: &Lookup<'_>, output: &str, name: &str) -> bool {
    super::asked_type(lookup, output, name)
        .is_some_and(|ty| lookup.structure(&ty) == Ty::Prim(Prim::Text))
}
