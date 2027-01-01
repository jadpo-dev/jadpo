//! Area 22's journeys ("Journeys"): each `journey` read into a
//! [`JourneyModel`], its address, the route it reads and what happens at
//! each stage of the record it follows, with the problems found on the
//! way; and the project's addresses checked together ([`table_problems`]).
//!
//! A page reaches the app only through its routes, so `load:` is held to
//! the project's `GET` routes, and the stages to the entity's own enum and
//! lifecycle: a stage the app gains later is an error here until the page
//! covers it.

mod at_once;
mod board;
mod button;
pub mod components;
mod every_page;
mod form;
mod front;
mod general;
mod kept;
mod leave;
mod people;
pub mod platforms;
mod records;

use std::sync::Arc;

use jadpo_db::{Db, File, ItemKind, Project, item_tree, location};
use jadpo_diag::{Diagnostic, Rule, Span, nearest, rule};
use jadpo_std::{Ending, HttpMethod};
use jadpo_syntax::ast::{self, AstNode, Decl, Expr, MemberItem};

use crate::case::is_lower_snake;
use crate::data::lifecycle::{LifecycleModel, TransitionModel};
use crate::data::queries::{Compare, Condition, Value};
use crate::lookups::{Lookup, Name};
use crate::routes::{RouteModel, Segment, path_text};
use crate::tree::{self, node_span};
use crate::types::{Const, Def, Ty, TypeView};

/// What a `journey` holds.
pub const ITEMS: [&str; 17] = [
    "path",
    "load",
    "refresh_on",
    "only",
    "made_for",
    "form",
    "component",
    "photo",
    "map",
    "show",
    "timeline",
    "rows",
    "each",
    "links",
    "stages",
    platforms::SUPPORTED,
    platforms::OVERRIDES,
];

pub use self::kept::{KeptModel, kept_records};
pub use at_once::{AtOnce, Becomes};
pub use board::{Board, SortModel};
pub use button::{ButtonModel, DialogPlace, Look, Moves, moves};
pub use components::{ComponentModel, ComponentRead, SettingValue, components_in};
pub use every_page::{PLACES, Site, has_site, searched_on, site, site_on, site_problems};
pub use form::{Choices, FieldModel, FileModel, FormModel, Rows, StepModel};
pub use front::{Drawing, Picture, Section, drawing, picture, served_picture, unused_pictures};
pub use general::{
    Count, Layout, LeadsOut, Link, Listing, Opens, PageModel, PageRead, Photos, Price, Shows,
    Viewer, chosen_at, is_text, leads_out, models, models_on, pages_in, pages_on,
};
pub use leave::LeaveModel;
pub use people::{People, Person, Pressers};
pub use platforms::Platform;
use platforms::{Change, merged};
pub use records::{Chart, Timeline};

/// What a stage holds.
const STAGE_ITEMS: [&str; 4] = ["waits_for", "ends", "map", "actions"];

/// What happens at one stage.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Next {
    /// Who the record waits for, and how long is normal, in milliseconds.
    Waits(Vec<(String, u64)>),
    Ends(Ending),
}

/// One stage a journey covers.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StageModel {
    pub name: String,
    pub next: Next,
    /// The field that says where its record is there, in place of the
    /// journey's own.
    pub map: Option<String>,
    /// What can be done there, in the order written.
    pub buttons: Vec<ButtonModel>,
}

/// The entity a journey follows, its stage field, and each stage with what
/// happens at it.
struct Followed {
    entity: String,
    field: String,
    stages: Vec<(String, Next)>,
    /// Each stage as written.
    written: Vec<(String, ast::Member)>,
    lifecycle: LifecycleModel,
}

/// One journey, without positions.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JourneyModel {
    pub name: String,
    /// Its page's address.
    pub segments: Vec<Segment>,
    /// The route it reads, as `jadpo routes` prints it.
    pub load: String,
    /// The `WEBSOCKET` route whose messages bring its page up to date.
    pub refresh_on: Option<Vec<Segment>>,
    /// What the route returns, which is all the page can show.
    pub output: String,
    /// What it asks before there is a record, when it asks anything.
    pub form: Option<FormModel>,
    /// The app's own component it is drawn with at every stage, given what
    /// it loads.
    pub component: Option<components::uses::UseModel>,
    /// The field its record has a picture in, shown at every stage.
    pub photo: Option<String>,
    /// The field that says where its record is, on a map at every stage with
    /// none of its own.
    pub map: Option<String>,
    /// The fields it shows at every stage, each beside its name.
    pub facts: Vec<String>,
    /// The stages its record has been through, shown at every stage.
    pub timeline: Option<Timeline>,
    /// Where else its page leads, in the order written.
    pub links: Vec<Link>,
    /// The list it shows at every stage, a field of its record.
    pub rows: Option<Listing>,
    /// The entity it follows, and the field that holds the stage.
    pub entity: String,
    pub field: String,
    /// Each stage, in the enum's order.
    pub stages: Vec<StageModel>,
    /// Who may open it, and whom its words speak to.
    pub people: People,
}

/// One journey read from its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JourneyRead {
    pub name: String,
    /// `None` when anything in it is wrong.
    pub model: Option<Arc<JourneyModel>>,
    /// Its page's address and where it is written, when it reads.
    pub address: Option<(Vec<Segment>, Span)>,
    /// Where its stages are, or its name when it has none.
    pub stages_span: Span,
    /// Every address it leads to and where that is written.
    pub leads: Vec<(Opens, Option<String>, Span)>,
    /// The component its `component:` names.
    pub uses: Option<String>,
    pub problems: Vec<Diagnostic>,
}

/// The journeys one file declares, as the web has them.
pub fn journeys_in(db: &dyn Db, project: Project, file: File) -> &Vec<JourneyRead> {
    journeys_on(db, project, file, Platform::Web)
}

/// The journeys one file declares, as `platform` has them.
#[salsa::tracked(returns(ref))]
pub fn journeys_on(
    db: &dyn Db,
    project: Project,
    file: File,
    platform: Platform,
) -> Vec<JourneyRead> {
    let items = item_tree(db, file);
    if !items.items.iter().any(|i| i.kind == ItemKind::Journey) {
        return Vec::new();
    }
    let Some(source) = tree::source(db, file) else {
        return Vec::new();
    };
    let ownership = &location(db, project, file).ownership;
    let lookup = Lookup::within(db, project, ownership);
    let mut out = Vec::new();
    for item in &items.items {
        if item.kind != ItemKind::Journey {
            continue;
        }
        let Some(Decl::JourneyDecl(decl)) = tree::decl_at(&source, item.index) else {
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
        let stages_span = tree::members(decl.member_list())
            .into_iter()
            .find(|(key, _)| tree::name_text(key).as_deref() == Some("stages"))
            .map(|(key, _)| node_span(file.path(db), key.syntax()))
            .or_else(|| Some(node_span(file.path(db), decl.name()?.syntax())))
            .unwrap_or_else(|| node_span(file.path(db), decl.syntax()));
        let uses = reader
            .members(decl.member_list())
            .into_iter()
            .find(|(key, _)| tree::name_text(key).as_deref() == Some("component"))
            .and_then(|(_, member)| components::uses::used(&member));
        let (address, model) = reader.journey(&decl, &item.name);
        out.push(JourneyRead {
            name: item.name.clone(),
            model: model.filter(|_| reader.out.is_empty()).map(Arc::new),
            address,
            stages_span,
            leads: reader.leads,
            uses,
            problems: reader.out,
        });
    }
    out
}

/// Area 22's problems in one file.
#[salsa::tracked(returns(ref))]
pub fn journey_problems(db: &dyn Db, project: Project, file: File) -> Vec<Diagnostic> {
    let mut out = merged(db, project, |platform| {
        let journeys = journeys_on(db, project, file, platform).iter();
        let pages = general::pages_on(db, project, file, platform).iter();
        journeys
            .flat_map(|read| &read.problems)
            .chain(pages.flat_map(|read| &read.problems))
            .cloned()
            .collect()
    });
    let components = components_in(db, project, file).iter();
    out.extend(components.flat_map(|read| read.problems.iter().cloned()));
    out.extend(platforms::file_problems(db, project, file).iter().cloned());
    out
}

impl JourneyModel {
    /// Whether it has a map, of its record at any stage or of its rows.
    pub fn has_map(&self) -> bool {
        self.map.is_some()
            || self.stages.iter().any(|stage| stage.map.is_some())
            || self.rows.as_ref().is_some_and(|rows| rows.map.is_some())
    }

    /// Every answer it asks for: the route's input that takes it, and the
    /// field.
    fn asked<'m>(&'m self, db: &'m dyn Db, project: Project) -> Vec<(&'m str, &'m FieldModel)> {
        let input = |label: &str| input_of(db, project, label);
        let form = self.form.iter().flat_map(|form| {
            let input = input(&form.on_submit);
            form.steps
                .iter()
                .flat_map(|step| &step.fields)
                .filter_map(move |field| Some((input?, field)))
        });
        let buttons = self.stages.iter().flat_map(|stage| &stage.buttons);
        form.chain(buttons.flat_map(|button| {
            let input = button.on_press.as_deref().and_then(input);
            button
                .fields
                .iter()
                .filter_map(move |field| Some((input?, field)))
        }))
        .collect()
    }
}

/// The input of the route `label` names.
fn input_of<'d>(db: &'d dyn Db, project: Project, label: &str) -> Option<&'d str> {
    crate::routes::groups(db, project)
        .routes()
        .find(|(_, route)| route.label() == label)
        .and_then(|(_, route)| route.input.as_deref())
}

impl PageModel {
    /// Whether any of its rows slide sideways.
    pub fn slides(&self) -> bool {
        self.layout == Some(Layout::Row)
            || matches!(&self.shows, Shows::Words { sections } if sections.iter().any(|held| held.row))
    }

    /// Whether it has a map: of its record, of its rows or its cards, or of
    /// what one of its sections lists.
    pub fn has_map(&self) -> bool {
        let own = match &self.shows {
            Shows::Record { map, .. } => map.is_some(),
            Shows::Board(board) => board.map.is_some(),
            Shows::Words { sections } => sections
                .iter()
                .filter_map(|section| section.list.as_ref())
                .any(|(_, rows)| rows.map.is_some()),
            Shows::List { .. } | Shows::Drawn { .. } => false,
        };
        own || self.rows().is_some_and(|rows| rows.map.is_some())
    }

    /// The rows it lists.
    pub fn rows(&self) -> Option<&Listing> {
        match &self.shows {
            Shows::Record { rows, .. } => rows.as_ref(),
            Shows::List { rows, .. } => Some(rows),
            Shows::Board(board) => board.rows.as_ref(),
            Shows::Drawn { .. } | Shows::Words { .. } => None,
        }
    }

    /// What can be done with its record, and with each of its rows.
    pub fn buttons(&self) -> impl Iterator<Item = &ButtonModel> {
        let own: &[ButtonModel] = match &self.shows {
            Shows::Record { buttons, .. } => buttons,
            Shows::List { .. } | Shows::Drawn { .. } | Shows::Words { .. } => &[],
            Shows::Board(board) => &board.buttons,
        };
        own.iter()
            .chain(self.rows().into_iter().flat_map(|rows| &rows.buttons))
    }

    fn asked<'m>(&'m self, db: &'m dyn Db, project: Project) -> Vec<(&'m str, &'m FieldModel)> {
        let mut out = Vec::new();
        if let Some(input) = self.input.as_deref() {
            out.extend(self.find_by.iter().map(|field| (input, field)));
        }
        for button in self.buttons() {
            let input = button.on_press.as_deref();
            if let Some(input) = input.and_then(|route| input_of(db, project, route)) {
                out.extend(button.fields.iter().map(|field| (input, field)));
            }
        }
        out
    }

    /// The fields it shows beside their names or counts by, and of what.
    pub(crate) fn facts(&self) -> Vec<(&str, &str)> {
        let mut out: Vec<(&str, &str)> = Vec::new();
        let (own, facts, count) = match &self.shows {
            Shows::Record { output, facts, .. } => (output.as_str(), facts.as_slice(), None),
            Shows::List { rows, .. } => (rows.item.as_str(), [].as_slice(), None),
            Shows::Drawn { item, .. } => (item.as_str(), [].as_slice(), None),
            Shows::Words { sections, .. } => {
                for (_, rows) in sections.iter().filter_map(|section| section.list.as_ref()) {
                    let facts = rows.facts.iter();
                    out.extend(facts.map(|name| (rows.item.as_str(), name.as_str())));
                }
                return out;
            }
            Shows::Board(board) => (
                board.item.as_str(),
                board.facts.as_slice(),
                board.count.as_ref(),
            ),
        };
        out.extend(facts.iter().map(|name| (own, name.as_str())));
        if let Some(count) = count.filter(|count| !facts.contains(count)) {
            out.push((own, count));
        }
        if let Some(rows) = self.rows() {
            let facts = rows.facts.iter();
            out.extend(facts.map(|name| (rows.item.as_str(), name.as_str())));
        }
        out
    }
}

/// Where a journey's form is asked: its page's address up to the first
/// placeholder, which names a record there isn't one of yet.
pub fn form_address(segments: &[Segment]) -> &[Segment] {
    let fixed = segments
        .iter()
        .take_while(|segment| matches!(segment, Segment::Fixed(_)))
        .count();
    segments.get(..fixed).unwrap_or_default()
}

/// Whether any page leads to `what` in place of showing a value.
pub fn any_leads_out(db: &dyn Db, project: Project, what: LeadsOut) -> bool {
    let lookup = Lookup::new(db, project);
    let leads = |of: &str, name: &str| {
        let fields = lookup.fields(of).unwrap_or_default();
        let mut fields = fields.iter().filter(|field| field.name == name);
        fields.any(|field| general::leads_out(&lookup, &field.declared) == Some(what))
    };
    models(db, project).any(|page| page.facts().iter().any(|(of, name)| leads(of, name)))
        || every_journey(db, project).any(|model| {
            model.facts.iter().any(|name| leads(&model.output, name))
                || model
                    .rows
                    .as_ref()
                    .is_some_and(|rows| rows.facts.iter().any(|name| leads(&rows.item, name)))
        })
}

/// Every journey of the project that reads, as each platform it is on has it.
pub fn every_journey(db: &dyn Db, project: Project) -> impl Iterator<Item = &JourneyModel> {
    let each = platforms::platforms(db, project).iter();
    each.flat_map(move |platform| {
        let files = project.files(db).iter();
        files.flat_map(move |file| journeys_on(db, project, *file, *platform))
    })
    .filter_map(|read| read.model.as_deref())
}

/// Whether any page or journey has a map.
pub fn any_map(db: &dyn Db, project: Project) -> bool {
    models(db, project).any(|page| page.has_map())
        || every_journey(db, project).any(JourneyModel::has_map)
}

/// Whether any page asks for something, or answers yes or no, which Jadpo
/// has the words for.
pub fn any_asks(db: &dyn Db, project: Project) -> bool {
    let lookup = Lookup::new(db, project);
    let says_yes = |of: &str, name: &str| {
        asked_type(&lookup, of, name)
            .is_some_and(|ty| lookup.representation(&ty) == Some(crate::types::Prim::Bool))
    };
    if models(db, project).any(|page| {
        !page.find_by.is_empty()
            || page.buttons().any(|button| !button.fields.is_empty())
            || page.facts().iter().any(|(of, name)| says_yes(of, name))
    }) {
        return true;
    }
    project.files(db).iter().any(|file| {
        journeys_in(db, project, *file).iter().any(|read| {
            read.model.as_ref().is_some_and(|model| {
                model.form.is_some()
                    || model.facts.iter().any(|name| says_yes(&model.output, name))
                    || model
                        .stages
                        .iter()
                        .flat_map(|stage| &stage.buttons)
                        .any(|button| !button.fields.is_empty())
            })
        })
    })
}

/// Whether a journey's page can ask someone to sign in without a script:
/// by an email link, or through a provider (area 22, "Signing in from a
/// page").
#[salsa::tracked]
pub fn signs_in(db: &dyn Db, project: Project) -> bool {
    let identity = crate::identity::identity(db, project);
    (identity.magic_link_routes().is_some() || !identity.providers.is_empty())
        && (models(db, project).next().is_some() || every_journey(db, project).next().is_some())
}

/// Whether any page has a button that leaves for another site.
pub fn any_leaves(db: &dyn Db, project: Project) -> bool {
    any_button(db, project, |button| button.leaves_for.is_some())
}

/// Whether any page has a button that asks in a dialog.
pub fn any_dialogs(db: &dyn Db, project: Project) -> bool {
    any_button(db, project, |button| button.dialog.is_some())
}

/// Whether any row or card has more buttons than fit beside each other.
pub fn any_others(db: &dyn Db, project: Project) -> bool {
    models(db, project).any(|page| {
        let cards: &[ButtonModel] = match &page.shows {
            Shows::Board(board) => &board.buttons,
            _ => &[],
        };
        let rows = page.rows().map_or(0, |rows| rows.buttons.len());
        cards.len().max(rows) > jadpo_std::pages::BESIDE
    })
}

/// Whether any page is searched by enough to fold away on a phone.
pub fn any_filters(db: &dyn Db, project: Project) -> bool {
    models(db, project).any(|page| page.find_by.len() >= jadpo_std::pages::FOLDED)
}

fn any_button(db: &dyn Db, project: Project, is: impl Fn(&ButtonModel) -> bool) -> bool {
    models(db, project).any(|page| page.buttons().any(&is))
        || every_journey(db, project).any(|model| {
            let mut buttons = model.stages.iter().flat_map(|stage| &stage.buttons);
            buttons.any(&is)
        })
}

/// The addresses checked together: a page never shares one with a route or
/// with another page, nor does its form; and the choices of each enum a
/// page asks for have words.
#[salsa::tracked(returns(ref))]
pub fn table_problems(db: &dyn Db, project: Project) -> Vec<Diagnostic> {
    merged(db, project, |platform| table_on(db, project, platform))
}

fn table_on(db: &dyn Db, project: Project, platform: Platform) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    // Each address, what is there, and where it is written.
    let mut taken: Vec<(String, &[Segment], &Span)> = Vec::new();
    for file in project.files(db) {
        for read in journeys_on(db, project, *file, platform) {
            let Some((segments, span)) = &read.address else {
                continue;
            };
            let mut here = vec![(format!("`{}`", read.name), segments.as_slice())];
            if read
                .model
                .as_ref()
                .is_some_and(|model| model.form.is_some())
            {
                here.push((format!("`{}`'s form", read.name), form_address(segments)));
            }
            for (what, segments) in here {
                clash(db, project, &mut taken, (what, segments, span), &mut out);
            }
            if let Some(model) = &read.model {
                let asked = model.asked(db, project);
                let facts = model.facts.iter();
                let facts = facts
                    .map(|name| (model.output.as_str(), name.as_str()))
                    .collect();
                let page = (read.name.as_str(), &read.stages_span);
                out.extend(unworded(db, project, page, asked, facts));
            }
        }
        for read in general::pages_on(db, project, *file, platform) {
            if let Some((segments, span)) = &read.address {
                let what = format!("`{}`", read.name);
                clash(db, project, &mut taken, (what, segments, span), &mut out);
            }
            if let Some(model) = &read.model {
                let asked = model.asked(db, project);
                out.extend(unworded(
                    db,
                    project,
                    (&read.name, &read.at),
                    asked,
                    model.facts(),
                ));
            }
        }
    }
    out.extend(general::link_problems(db, project, platform));
    out
}

fn clash<'r>(
    db: &dyn Db,
    project: Project,
    taken: &mut Vec<(String, &'r [Segment], &'r Span)>,
    (what, segments, span): (String, &'r [Segment], &'r Span),
    out: &mut Vec<Diagnostic>,
) {
    if let Some((other, _, first)) = taken
        .iter()
        .find(|(_, held, _)| crate::routes::overlaps(held, segments))
    {
        out.push(
            Diagnostic::new(
                &rule::JOURNEY_PATH_TAKEN,
                format!("{what} and {other} have the same address"),
            )
            .at(span.clone(), "the same address")
            .also((*first).clone(), format!("{other} is here"))
            .reason("One address opens one page, so nobody is shown a page they didn't ask for.")
            .next(format!(
                "Give {} another `path:`",
                what.trim_end_matches("'s form")
            )),
        );
        return;
    }
    let routes = crate::routes::groups(db, project);
    if let Some((_, route)) = routes
        .routes()
        .find(|(_, route)| crate::routes::overlaps(&route.segments, segments))
    {
        out.push(
            Diagnostic::new(
                &rule::JOURNEY_PATH_TAKEN,
                format!(
                    "{what} is at `{}`, which `{}` answers",
                    path_text(segments),
                    route.label()
                ),
            )
            .at(span.clone(), "a route's address")
            .reason("One program may serve an app's pages and its routes, and one address can't be both.")
            .next("Give the page another `path:`, or the API a `prefix:` under `apis:` in `app.jadpo`, such as `/api`, which its route groups' prefixes start with"),
        );
    }
    taken.push((what, segments, span));
}

/// The enums a page asks for or shows whose values have no words, so nobody
/// could tell one from another.
fn unworded(
    db: &dyn Db,
    project: Project,
    (page, at): (&str, &Span),
    asked: Vec<(&str, &FieldModel)>,
    facts: Vec<(&str, &str)>,
) -> Vec<Diagnostic> {
    let lookup = Lookup::new(db, project);
    let mut out: Vec<Diagnostic> = Vec::new();
    // Each choice is known by its name.
    let named = asked.iter().filter_map(|(_, field)| {
        let choices = field.choices.as_ref()?;
        Some((choices.item.as_str(), choices.name.as_str(), "shows"))
    });
    let shown = facts.into_iter().map(|(of, name)| (of, name, "shows"));
    let shown: Vec<_> = named.chain(shown).collect();
    let asked = asked
        .into_iter()
        .map(|(input, field)| (input, field.name.as_str(), "asks for"));
    for (of, field, does) in asked.chain(shown) {
        let Some(Ty::Named(name)) = asked_type(&lookup, of, field) else {
            continue;
        };
        if crate::translations::pages::plain(&lookup, &name)
            && crate::translations::enum_words(db, project, &name).is_none()
        {
            let label = format!("`{page}` {does} `{field}`");
            out.push(crate::translations::no_words(&name, at.clone(), label));
        }
    }
    out
}

/// The type of the answer `field` of `input`, without its `?`: the enum
/// itself when it is one picked from a record (`Recipe.course`).
pub fn asked_type(lookup: &Lookup<'_>, input: &str, field: &str) -> Option<Ty> {
    let field = lookup
        .fields(input)?
        .iter()
        .find(|held| held.name == field)?;
    let own = lookup.structure(&field.declared);
    if let Ty::Named(name) = &own
        && matches!(lookup.def(name), Some(Def::Enum { .. }))
    {
        return Some(own);
    }
    Some(field.declared.strip_nullable().clone())
}

/// Whether `condition` holds for a record whose `field` is `stage`, as far
/// as that alone says: `None` when it depends on something else.
fn holds(condition: &Condition, field: &str, stage: &str) -> Option<bool> {
    let is = |value: &Value| match value {
        Value::Variant { variant, .. } => Some(variant == stage),
        _ => None,
    };
    match condition {
        Condition::Compare {
            field: compared,
            op,
            value,
        } if compared == field => match op {
            Compare::Equal => is(value),
            Compare::NotEqual => is(value).map(|same| !same),
            _ => None,
        },
        Condition::In {
            field: compared,
            value: Value::List(values),
        } if compared == field => {
            let each: Option<Vec<bool>> = values.iter().map(is).collect();
            each.map(|each| each.contains(&true))
        }
        Condition::And(all) => {
            let each: Vec<Option<bool>> = all.iter().map(|c| holds(c, field, stage)).collect();
            if each.contains(&Some(false)) {
                Some(false)
            } else {
                each.into_iter()
                    .collect::<Option<Vec<bool>>>()
                    .map(|_| true)
            }
        }
        Condition::Or(all) => {
            let each: Vec<Option<bool>> = all.iter().map(|c| holds(c, field, stage)).collect();
            if each.contains(&Some(true)) {
                Some(true)
            } else {
                each.into_iter()
                    .collect::<Option<Vec<bool>>>()
                    .map(|_| false)
            }
        }
        Condition::Not(inner) => holds(inner, field, stage).map(|held| !held),
        _ => None,
    }
}

/// The transition that takes a record from `stage` to another, when one
/// starts there. One whose `when:` never asks about the stage starts from
/// all of them, which says nothing about this one.
fn leaves<'m>(
    lifecycle: &'m LifecycleModel,
    field: &str,
    stage: &str,
    variants: &[String],
) -> Option<&'m TransitionModel> {
    lifecycle.transitions.iter().find(|transition| {
        let moves = transition.set.iter().any(|(set, value)| {
            set == field && matches!(value, Value::Variant { variant, .. } if variant != stage)
        });
        moves
            && !transition.hidden
            && transition.when.as_ref().is_some_and(|when| {
                holds(when, field, stage) != Some(false)
                    && variants
                        .iter()
                        .any(|other| holds(when, field, other) == Some(false))
            })
    })
}

/// A member that names a route: what it takes, for what is said when it
/// doesn't.
struct Named<'n> {
    item: &'n str,
    takes: Takes,
    example: &'static str,
    reason: &'static str,
}

/// The kind of route an item names.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Takes {
    /// A `GET`.
    Get,
    /// A route that changes something.
    Change,
    /// A `WEBSOCKET`.
    Socket,
}

impl Takes {
    /// The kind a route written with `method` is.
    fn of(method: &str) -> Takes {
        match method {
            jadpo_std::http::WEBSOCKET => Takes::Socket,
            method if method == HttpMethod::Get.word() => Takes::Get,
            _ => Takes::Change,
        }
    }
}

const REFRESH_ON: Named = Named {
    item: "refresh_on",
    takes: Takes::Socket,
    example: "WEBSOCKET",
    reason: "An open page listens to one of the app's `WEBSOCKET` routes, so the route's sign-in and its channel's policy decide who hears it.",
};

const LOAD: Named = Named {
    item: "load",
    takes: Takes::Get,
    example: "GET",
    reason: "A page shows what one of the app's `GET` routes returns, so the route's sign-in, checks and logic always apply to it.",
};

struct Reader<'a> {
    db: &'a dyn Db,
    project: Project,
    lookup: &'a Lookup<'a>,
    path: &'a str,
    out: Vec<Diagnostic>,
    /// Every address read so far that a page leads to, the row that fills
    /// it when one does, and where that is written.
    leads: Vec<(Opens, Option<String>, Span)>,
    /// The app's own pictures named so far, by path.
    pictures: Vec<String>,
    /// Where what is read is opened, and what differs there.
    platform: Platform,
    changes: Vec<Change>,
}

impl<'a> Reader<'a> {
    fn new(db: &'a dyn Db, project: Project, lookup: &'a Lookup<'a>, path: &'a str) -> Self {
        Reader {
            db,
            project,
            lookup,
            path,
            out: Vec::new(),
            leads: Vec::new(),
            pictures: Vec::new(),
            platform: Platform::Web,
            changes: Vec::new(),
        }
    }

    /// The entries of a block, as the platform has them.
    fn members(&self, list: Option<ast::MemberList>) -> Vec<(ast::Name, ast::Member)> {
        platforms::members(&self.changes, list)
    }

    fn span(&self, node: &impl AstNode) -> Span {
        node_span(self.path, node.syntax())
    }

    fn report(
        &mut self,
        rule: &'static Rule,
        message: impl Into<String>,
        at: (Span, &str),
        reason: &str,
        next: impl Into<String>,
    ) {
        self.out.push(
            Diagnostic::new(rule, message.into())
                .at(at.0, at.1.to_string())
                .reason(reason)
                .next(next.into()),
        );
    }

    /// The members of a block by name, each once; anything else in it is
    /// reported.
    fn items(
        &mut self,
        list: Option<ast::MemberList>,
        of: &str,
        known: &[&'static str],
        later: &[&str],
    ) -> Vec<(&'static str, ast::Member, Span)> {
        let mut found: Vec<(&'static str, ast::Member, Span)> = Vec::new();
        for item in platforms::member_items(&self.changes, list) {
            let (written, span, member) = match &item {
                MemberItem::Member(member) => {
                    let Some(key) = member.member_key() else {
                        continue;
                    };
                    (
                        tree::written(key.syntax()),
                        self.span(&key),
                        Some(member.clone()),
                    )
                }
                other => {
                    let text = tree::written(other.syntax());
                    let word: String = text
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    (word, self.span(other), None)
                }
            };
            if later.contains(&written.as_str()) {
                self.report(
                    &rule::TOOLCHAIN_NOT_BUILT_YET,
                    format!("`{written}:` in {of} isn't built yet"),
                    (span, "decided, not built"),
                    "Pages are being built a part at a time, and this part comes later.",
                    format!("Leave `{written}:` out for now"),
                );
                continue;
            }
            let Some((name, member)) = known
                .iter()
                .find(|name| **name == written)
                .copied()
                .zip(member)
            else {
                // A journey takes it, so it is a fair thing to try.
                if written == "only" {
                    self.report(
                        &rule::JOURNEY_ITEM_INVALID,
                        format!("{} doesn't take `{written}`", capital(of)),
                        (span, "not an item here"),
                        "Whoever may call the route in `load:` may open the page, so who that is is said once, by the route's sign-in and the policy.",
                        "Remove `only:`, and narrow the policy of what the route reads if too many may read it".to_string(),
                    );
                    continue;
                }
                let near = nearest(&written, known.iter().copied());
                let mut problem = Diagnostic::new(
                    &rule::JOURNEY_ITEM_INVALID,
                    format!("{} doesn't take `{written}`", capital(of)),
                )
                .at(span.clone(), "not an item here")
                .reason(format!(
                    "{} holds {}.",
                    capital(of),
                    crate::and_list(&known.iter().map(|k| format!("`{k}:`")).collect::<Vec<_>>())
                ));
                problem = match near {
                    Some(near) if near != written => problem
                        .next(format!("Use `{near}` instead of `{written}`"))
                        .edit(span, near),
                    _ => problem.next(format!("Remove `{written}`")),
                };
                self.out.push(problem);
                continue;
            };
            if let Some((_, _, first)) = found.iter().find(|(held, _, _)| *held == name) {
                self.out.push(
                    Diagnostic::new(
                        &rule::JOURNEY_ITEM_INVALID,
                        format!("`{name}:` is given twice"),
                    )
                    .at(span, "given again")
                    .also(first.clone(), "first given here")
                    .reason(
                        "Each item is given once, so there is never a question of which counts.",
                    )
                    .next(format!("Remove one `{name}:`")),
                );
                continue;
            }
            found.push((name, member, span));
        }
        found
    }

    /// The list a journey shows at every stage.
    fn record_rows(
        &mut self,
        rows: Option<&(&'static str, ast::Member, Span)>,
        each: Option<&(&'static str, ast::Member, Span)>,
        output: &str,
        segments: &[Segment],
    ) -> Option<Listing> {
        let Some((_, member, key)) = rows else {
            if let Some((_, _, span)) = each {
                self.report(
                    &rule::JOURNEY_ITEM_INVALID,
                    "`each:` is about a list's rows, and this journey has no `rows:`",
                    (span.clone(), "no rows"),
                    "`each:` says what a row of a list shows, and what it opens.",
                    format!("Add `rows: {output}.<field>` to list what one of its fields holds"),
                );
            }
            return None;
        };
        let (field, item) = self.rows(member, key.clone(), output)?;
        let given = each.map(|(_, member, span)| (member, span.clone()));
        let listing = self.each(given, Some(field), &item, (segments, None, true));
        if let Some((_, _, span)) = each.filter(|_| !listing.buttons.is_empty()) {
            self.report(
                &rule::JOURNEY_ITEM_INVALID,
                "A row of a journey has no buttons",
                (span.clone(), "`actions:` in it"),
                "What can be done on a journey depends on the stage its record is at, so each stage says it.",
                "Put the buttons under a stage's `actions:`, or on a page of their own with `rows:`",
            );
        }
        Some(listing)
    }

    #[allow(clippy::type_complexity)]
    fn journey(
        &mut self,
        decl: &ast::JourneyDecl,
        name: &str,
    ) -> (Option<(Vec<Segment>, Span)>, Option<JourneyModel>) {
        let at = decl
            .name()
            .map_or_else(|| self.span(decl), |name| self.span(&name));
        let items = self.items(decl.member_list(), "a journey", &ITEMS, &[]);
        let mut given = |item: &str| {
            let found = items.iter().find(|(held, _, _)| *held == item);
            if found.is_none() {
                let (why, next) = match item {
                    "path" => (
                        "A journey's page has an address people can open, share and come back to.",
                        "Add `path: /<name>/{<record>_id}`",
                    ),
                    "load" => (
                        "A page shows what one of the app's routes returns, so the route's checks always apply.",
                        "Add `load: GET /<path>`",
                    ),
                    _ => (
                        "A journey's page changes as its record moves from stage to stage.",
                        "Add `stages: <Entity>.<field> { ... }`",
                    ),
                };
                self.report(
                    &rule::JOURNEY_ITEM_INVALID,
                    format!("`{name}` has no `{item}:`"),
                    (at.clone(), "not given"),
                    why,
                    next,
                );
            }
            found.map(|(_, member, span)| (member.clone(), span.clone()))
        };
        let (path, load, stages) = (given("path"), given("load"), given("stages"));

        let address = path.and_then(|(member, _)| self.address(&member));
        let followed = stages.and_then(|(member, span)| self.stages(&member, span));
        let route = load.and_then(|(member, span)| {
            self.load(
                &member,
                span,
                address.as_ref().map(|(segments, _)| segments.as_slice()),
                followed.as_ref().map(|followed| followed.field.as_str()),
            )
        });
        let form = items
            .iter()
            .find(|(held, _, _)| *held == "form")
            .map(|(_, member, span)| {
                let opens = address
                    .as_ref()
                    .zip(route.as_ref())
                    .map(|((segments, _), (load, _))| (segments.as_slice(), load.as_str()));
                self.form(member, span.clone(), opens)
            });
        let refresh_on = items
            .iter()
            .find(|(held, _, _)| *held == "refresh_on")
            .and_then(|(_, member, span)| {
                let address = address.as_ref().map(|(segments, _)| segments.as_slice());
                self.refresh_on(member, span.clone(), address)
            });
        let form = match form {
            Some(None) => return (address, None),
            form => form.flatten(),
        };
        let model = match (&address, route, followed) {
            (Some((segments, _)), Some((load, output)), Some(followed)) => {
                let item = |item: &str| items.iter().find(|(held, _, _)| *held == item);
                let component = item("component").and_then(|(_, member, span)| {
                    let route = crate::routes::groups(self.db, self.project)
                        .routes()
                        .find(|(_, route)| route.label() == load)?
                        .1;
                    let page = components::uses::Page { segments, route };
                    self.uses(member, span.clone(), &page)
                });
                let page = button::Page {
                    segments,
                    load: Some(&load),
                    output: &output,
                    moving: Some(button::Moving {
                        entity: &followed.entity,
                        field: &followed.field,
                        lifecycle: &followed.lifecycle,
                    }),
                    row: false,
                    card: None,
                };
                let mut stages: Vec<StageModel> = followed
                    .stages
                    .iter()
                    .map(|(name, next)| StageModel {
                        name: name.clone(),
                        next: next.clone(),
                        map: None,
                        buttons: Vec::new(),
                    })
                    .collect();
                for (stage, member) in &followed.written {
                    let (mut map, mut buttons) = (None, Vec::new());
                    for (key, member) in self.members(member.block()) {
                        match tree::name_text(&key).as_deref() {
                            Some("map") => map = self.map(&member, self.span(&key), &output),
                            Some("actions") => buttons = self.buttons(stage, &member, &page),
                            _ => {}
                        }
                    }
                    if let Some(held) = stages.iter_mut().find(|held| held.name == *stage) {
                        (held.map, held.buttons) = (map, buttons);
                    }
                }
                let shown = items.iter().find(|(held, _, _)| *held == "show");
                let facts = match shown {
                    Some((_, member, _)) => self.facts(member, &output),
                    None => Vec::new(),
                };
                let photo = item("photo")
                    .and_then(|(_, member, key)| self.photo(member, key.clone(), &output));
                let map =
                    item("map").and_then(|(_, member, key)| self.map(member, key.clone(), &output));
                let timeline = item("timeline")
                    .and_then(|(_, member, key)| self.timeline(member, key.clone(), &output));
                let rows = self.record_rows(item("rows"), item("each"), &output, segments);
                let links = match item("links") {
                    Some((_, member, _)) => self.links(member, false, Some(&output)),
                    None => Vec::new(),
                };
                let Followed {
                    entity,
                    field,
                    written,
                    ..
                } = followed;
                let mut model = JourneyModel {
                    name: name.to_string(),
                    segments: segments.clone(),
                    load,
                    refresh_on,
                    output,
                    form,
                    component,
                    photo,
                    map,
                    facts,
                    timeline,
                    links,
                    rows,
                    entity,
                    field,
                    stages,
                    people: People::default(),
                };
                // What is wrong already would only be said again.
                if self.out.is_empty() {
                    let written = people::Written {
                        at: at.clone(),
                        only: item("only"),
                        made_for: item("made_for"),
                        stages: written,
                    };
                    model.people = self.people(&model, &written);
                }
                Some(model)
            }
            _ => None,
        };
        (address, model)
    }

    /// A path's segments, its placeholders by name, or where one is typed
    /// or shares its segment.
    fn segments(&self, path: Option<ast::RoutePath>) -> Result<Vec<Segment>, Span> {
        let mut out = Vec::new();
        for segment in path.iter().flat_map(|path| path.route_segments()) {
            let text = segment
                .path_segment_token()
                .map(|token| token.text().to_string())
                .filter(|text| !text.is_empty());
            match (text, segment.path_param()) {
                (Some(text), None) => out.push(Segment::Fixed(text)),
                (None, None) => {}
                (text, Some(param)) => {
                    let name = param.name().and_then(|name| tree::name_text(&name));
                    match name {
                        Some(name) if text.is_none() && param.ty().is_none() => {
                            out.push(Segment::Param {
                                name,
                                ty: Ty::Error,
                            });
                        }
                        _ => return Err(self.span(&param)),
                    }
                }
            }
        }
        Ok(out)
    }

    fn address(&mut self, member: &ast::Member) -> Option<(Vec<Segment>, Span)> {
        let value = member.value();
        let span = value
            .as_ref()
            .map_or_else(|| self.span(member), |value| self.span(value));
        let Some(Expr::RoutePathExpr(path)) = value else {
            self.report(
                &rule::JOURNEY_PATH_INVALID,
                "`path:` takes a path",
                (span, "not a path"),
                "A page's address is written as a path starting with `/`.",
                "Write `path: /<name>/{<record>_id}`",
            );
            return None;
        };
        let segments = match self.segments(path.route_path()) {
            Ok(segments) => segments,
            Err(at) => {
                self.report(
                    &rule::JOURNEY_PATH_INVALID,
                    "A page's placeholder is only its name",
                    (at, "write `{name}` alone between `/`s"),
                    "The route the page reads gives the placeholder its type, so it is written once, there.",
                    "Write the placeholder as `/{<name>}`",
                );
                return None;
            }
        };
        let names = params(&segments);
        if let Some(twice) = names
            .iter()
            .enumerate()
            .find_map(|(i, name)| names[..i].contains(name).then_some(*name))
        {
            self.report(
                &rule::JOURNEY_PATH_INVALID,
                format!("Placeholder `{twice}` appears twice"),
                (span, "named twice"),
                "Each placeholder is one value, given to the route by its name.",
                format!("Rename one `{twice}`"),
            );
            return None;
        }
        Some((segments, span))
    }

    /// The app's route a member names, as `jadpo routes` prints it, of the
    /// methods the member takes.
    fn route(
        &mut self,
        member: &ast::Member,
        key: Span,
        named: &Named<'_>,
    ) -> Option<(String, &'a RouteModel)> {
        let item = named.item;
        let write = format!(
            "Write `{item}: {} /<path>`, as `jadpo routes` lists it",
            named.example
        );
        let value = member.value();
        let span = value.as_ref().map_or(key, |value| self.span(value));
        let Some(Expr::RouteRefExpr(written)) = value else {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("`{item}:` doesn't name a route"),
                (span, "not a route"),
                named.reason,
                write,
            );
            return None;
        };
        let method = written.method()?.text().to_string();
        let Ok(segments) = self.segments(written.route_path()) else {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("`{item}:` names a route by its path, without types"),
                (span, "write each placeholder as `{name}`"),
                "The route's own declaration gives each placeholder its type.",
                write,
            );
            return None;
        };
        let takes = Takes::of(&method);
        if takes != named.takes {
            let (message, label, next) = match (named.takes, takes) {
                (Takes::Socket, _) => (
                    format!("`{item}:` listens for messages, and `{method}` sends none"),
                    "not a `WEBSOCKET`",
                    "Name a `WEBSOCKET` route that has `subscribe:`",
                ),
                (Takes::Get, Takes::Socket) => (
                    format!("`{item}:` reads once, and `{method}` stays open"),
                    "not a `GET`",
                    "Name a `GET` route",
                ),
                (Takes::Get, _) => (
                    format!("`{item}:` only reads, and `{method}` may change something"),
                    "not a `GET`",
                    "Name a `GET` route",
                ),
                (Takes::Change, Takes::Socket) => (
                    format!("`{item}:` sends one request, and `{method}` stays open"),
                    "a `WEBSOCKET`",
                    "Name a route that changes something, such as a `POST`",
                ),
                (Takes::Change, _) => (
                    format!("`{item}:` calls a route that changes something, and `GET` only reads"),
                    "a `GET`",
                    "Name a route that changes something, such as a `POST`",
                ),
            };
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                message,
                (span, label),
                named.reason,
                next,
            );
            return None;
        }
        let label = format!("{method} {}", path_text(&segments));
        let groups = crate::routes::groups(self.db, self.project);
        let fitting = || {
            groups
                .routes()
                .map(|(_, route)| route)
                .filter(|route| Takes::of(route.word()) == named.takes)
        };
        if let Some(route) = fitting().find(|route| route.label() == label) {
            return Some((label, route));
        }
        // A route that doesn't read is its own problem.
        if !crate::routes::routes_clean(self.db, self.project) {
            return None;
        }
        // The same address under other placeholder names, else the route
        // spelt nearest.
        let labels: Vec<String> = fitting().map(RouteModel::label).collect();
        let near = fitting()
            .find(|route| {
                route.word() == method && crate::routes::overlaps(&route.segments, &segments)
            })
            .map(RouteModel::label)
            .or_else(|| nearest(&label, labels.iter().map(String::as_str)).map(str::to_string));
        let problem = Diagnostic::new(
            &rule::JOURNEY_ROUTE_INVALID,
            format!("The app has no route `{label}`"),
        )
        .at(span.clone(), "no such route")
        .reason(named.reason);
        self.out.push(match near {
            Some(near) => problem
                .next(format!("Use `{near}`"))
                .edit(span, near.as_str()),
            None => problem.next(
                "Name a route as `jadpo routes` lists it, or add it to the domain's `routes/`",
            ),
        });
        None
    }

    /// `load:`: a `GET` route of the app, given what it needs by the
    /// page's address, whose answer holds the stage.
    fn load(
        &mut self,
        member: &ast::Member,
        key: Span,
        address: Option<&[Segment]>,
        stage: Option<&str>,
    ) -> Option<(String, String)> {
        let span = member
            .value()
            .map_or_else(|| key.clone(), |value| self.span(&value));
        let (label, route) = self.route(member, key, &LOAD)?;
        if let Some(address) = address {
            let has = params(address);
            if let Some(missing) = params(&route.segments)
                .into_iter()
                .find(|name| !has.contains(name))
            {
                self.report(
                    &rule::JOURNEY_ROUTE_INVALID,
                    format!("Nothing gives `load:` its `{{{missing}}}`"),
                    (span, "needs a value"),
                    "What a route needs in its path comes from the page's own address.",
                    format!("Put `{{{missing}}}` in the page's `path:`"),
                );
                return None;
            }
        }
        let output = match &route.output {
            Some(Ty::Named(output)) => Some(output),
            _ => None,
        };
        let fields = output.and_then(|output| self.lookup.fields(output));
        if let Some(stage) = stage
            && !fields.is_some_and(|fields| fields.iter().any(|field| field.name == stage))
        {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("`{label}` doesn't return `{stage}`"),
                (span, "the page can't tell the stage"),
                "A page knows only what its route returns, and shows the stage the record is at.",
                format!("Add `{stage}` to the route's output, or name a route that returns it"),
            );
            return None;
        }
        Some((label, output?.clone()))
    }

    /// `refresh_on:`: a `WEBSOCKET` route with `subscribe:`, given what it
    /// needs by the page's address. What a message holds is never shown: the
    /// page is read again from its own route.
    fn refresh_on(
        &mut self,
        member: &ast::Member,
        key: Span,
        address: Option<&[Segment]>,
    ) -> Option<Vec<Segment>> {
        let span = member
            .value()
            .map_or_else(|| key.clone(), |value| self.span(&value));
        let (label, route) = self.route(member, key, &REFRESH_ON)?;
        if route.subscribe.is_none() {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("Nothing is ever sent on `{label}`"),
                (span, "no `subscribe:`"),
                "A page is brought up to date by the messages the app puts on a channel, and a route sends those when it has `subscribe:`.",
                "Add `subscribe: <Channel>` to the route, or name one that has it",
            );
            return None;
        }
        let has = params(address?);
        if let Some(missing) = params(&route.segments)
            .into_iter()
            .find(|name| !has.contains(name))
        {
            self.report(
                &rule::JOURNEY_ROUTE_INVALID,
                format!("Nothing gives `refresh_on:` its `{{{missing}}}`"),
                (span, "needs a value"),
                "What a route needs in its path comes from the page's own address.",
                format!("Put `{{{missing}}}` in the page's `path:`, or name a route that doesn't need it"),
            );
            return None;
        }
        Some(route.segments.clone())
    }

    /// `stages:`: the entity, its stage field and what happens at each.
    fn stages(&mut self, member: &ast::Member, key: Span) -> Option<Followed> {
        const REASON: &str = "A journey follows a record through the stages its entity's `lifecycle:` moves it between, and `stages:` names the field that holds them.";
        let value = member.value();
        let Some(Expr::RecordExpr(record)) = value else {
            let span = value.map_or(key, |value| self.span(&value));
            self.report(
                &rule::JOURNEY_STAGES_INVALID,
                "`stages:` doesn't say whose stages they are",
                (span, "no entity and field"),
                REASON,
                "Write `stages: <Entity>.<field> { ... }`",
            );
            return None;
        };
        let head = record.expr()?;
        let head_span = self.span(&head);
        let named = tree::dotted(&head).and_then(|(first, rest)| {
            let [field] = rest.as_slice() else {
                return None;
            };
            Some((tree::name_ref_text(&first)?, tree::name_ref_text(field)?))
        });
        let Some((written, field)) = named else {
            self.report(
                &rule::JOURNEY_STAGES_INVALID,
                "`stages:` doesn't say whose stages they are",
                (head_span, "not an entity's field"),
                REASON,
                "Write `stages: <Entity>.<field> { ... }`",
            );
            return None;
        };
        let entity = self.lookup.canonical_name(&written);
        let Some(model) =
            crate::data::entity_model(self.db, self.project, Name::new(self.db, entity.clone()))
        else {
            // A name that is nothing at all is resolution's one error.
            if self.lookup.contains(&entity) {
                self.report(
                    &rule::JOURNEY_STAGES_INVALID,
                    format!("`{written}` isn't an entity"),
                    (head_span, "not an entity"),
                    REASON,
                    "Name the entity whose record the journey follows",
                );
            }
            return None;
        };
        // The fields that hold a stage: enums the lifecycle changes.
        let variants = |name: &str| -> Option<Vec<String>> {
            let lifecycle = model.lifecycle.as_ref()?;
            let held = model.fields.iter().find(|held| held.name == name)?;
            let Ty::Named(ty) = &held.ty else {
                return None;
            };
            match self.lookup.def(ty)? {
                Def::Enum { variants } if lifecycle.owns(name) => {
                    Some(variants.iter().map(|v| v.name.clone()).collect())
                }
                _ => None,
            }
        };
        let (Some(all), Some(lifecycle)) = (variants(&field), &model.lifecycle) else {
            let right = model
                .fields
                .iter()
                .map(|held| held.name.as_str())
                .find(|name| variants(name).is_some());
            let problem = Diagnostic::new(
                &rule::JOURNEY_STAGES_INVALID,
                format!("`{written}.{field}` isn't a stage"),
            )
            .at(head_span.clone(), "no lifecycle moves it")
            .reason(REASON);
            self.out.push(match right {
                Some(right) => problem
                    .next(format!("Use `{written}.{right}`"))
                    .edit(head_span, format!("{written}.{right}")),
                None => problem.next(format!(
                    "Give `{written}` an enum field its `lifecycle:` changes, and name it here"
                )),
            });
            return None;
        };

        let mut given: Vec<(String, Next)> = Vec::new();
        let mut written_stages: Vec<(String, ast::Member)> = Vec::new();
        let mut seen: Vec<(String, Span)> = Vec::new();
        for (name, stage) in self.members(record.member_list()) {
            let Some(text) = tree::name_text(&name) else {
                continue;
            };
            let span = self.span(&name);
            if let Some((_, first)) = seen.iter().find(|(held, _)| *held == text) {
                let first = first.clone();
                self.out.push(
                    Diagnostic::new(
                        &rule::JOURNEY_STAGES_INVALID,
                        format!("`{text}` is given twice"),
                    )
                    .at(span, "given again")
                    .also(first, "first given here")
                    .reason("The page has one entry for each stage.")
                    .next(format!("Remove one `{text}`")),
                );
                continue;
            }
            seen.push((text.clone(), span.clone()));
            if !all.contains(&text) {
                let near = nearest(&text, all.iter().map(String::as_str));
                let problem = Diagnostic::new(
                    &rule::JOURNEY_STAGES_INVALID,
                    format!("`{written}` has no stage `{text}`"),
                )
                .at(span.clone(), "no such stage")
                .reason(format!(
                    "`{written}.{field}` is {}.",
                    crate::and_list(&all.iter().map(|v| format!("`{v}`")).collect::<Vec<_>>())
                ));
                self.out.push(match near {
                    Some(near) => problem
                        .next(format!("Use `{near}` instead of `{text}`"))
                        .edit(span, near),
                    None => problem.next(format!("Remove `{text}`")),
                });
                continue;
            }
            written_stages.push((text.clone(), stage.clone()));
            if let Some(next) = self.stage(&text, &stage, span, |stage| {
                leaves(lifecycle, &field, stage, &all).map(|t| t.name.clone())
            }) {
                given.push((text, next));
            }
        }
        let missing: Vec<String> = all
            .iter()
            .filter(|stage| !seen.iter().any(|(held, _)| held == *stage))
            .map(|stage| format!("`{stage}`"))
            .collect();
        if !missing.is_empty() {
            let list = crate::and_list(&missing);
            self.report(
                &rule::JOURNEY_STAGE_MISSING,
                format!("Nothing says what people see at {list}"),
                (head_span, "not every stage"),
                "A record can be at any of its stages when someone opens the page, so the page covers each one.",
                format!("Add {list} to `stages:`"),
            );
        }
        given.sort_by_key(|(stage, _)| all.iter().position(|v| v == stage));
        Some(Followed {
            entity,
            field,
            stages: given,
            written: written_stages,
            lifecycle: lifecycle.clone(),
        })
    }

    /// One stage: who it waits for, or how the journey ends there.
    fn stage(
        &mut self,
        name: &str,
        member: &ast::Member,
        span: Span,
        leaves: impl Fn(&str) -> Option<String>,
    ) -> Option<Next> {
        const REASON: &str = "Someone at a stage wants to know what happens next: who the record waits for and how long that takes, or that this is the end.";
        const NEXT: &str = "Add `waits_for: { <who>: <how long> }` or `ends: Ending.goal`";
        let Some(block) = member.block() else {
            self.report(
                &rule::JOURNEY_STAGE_NEXT_REQUIRED,
                format!("`{name}` doesn't say what happens next"),
                (span, "no block"),
                REASON,
                format!("Write `{name}: {{ ... }}` with `waits_for:` or `ends:`"),
            );
            return None;
        };
        let before = self.out.len();
        let items = self.items(Some(block), "a stage", &STAGE_ITEMS, &[]);
        let get = |item: &str| items.iter().find(|(held, _, _)| *held == item).cloned();
        match (get("waits_for"), get("ends")) {
            (None, None) => {
                // A misspelt item has said so already.
                if self.out.len() == before {
                    self.report(
                        &rule::JOURNEY_STAGE_NEXT_REQUIRED,
                        format!("`{name}` doesn't say what happens next"),
                        (span, "no `waits_for:` or `ends:`"),
                        REASON,
                        NEXT,
                    );
                }
                None
            }
            (Some(_), Some((_, _, ends))) => {
                self.report(
                    &rule::JOURNEY_STAGE_NEXT_REQUIRED,
                    format!("`{name}` waits for someone and ends"),
                    (ends, "also waits"),
                    REASON,
                    "Keep `waits_for:` or `ends:`",
                );
                None
            }
            (Some((_, waits, at)), None) => self.waits(&waits, at),
            (None, Some((_, ends, at))) => {
                let ending = self.ending(&ends, at.clone())?;
                if let Some(transition) = leaves(name) {
                    self.report(
                        &rule::JOURNEY_STAGE_NEXT_REQUIRED,
                        format!("The journey doesn't end at `{name}`: `{transition}` moves it on"),
                        (at, "not the end"),
                        REASON,
                        "Use `waits_for: { <who>: <how long> }` here",
                    );
                    return None;
                }
                Some(Next::Ends(ending))
            }
        }
    }

    fn waits(&mut self, member: &ast::Member, key: Span) -> Option<Next> {
        const REASON: &str = "`waits_for:` names who the record waits for, and how long that usually takes, a duration above zero.";
        let mut out = Vec::new();
        for (who, _, entry) in people::named(member.block()) {
            let millis = entry
                .value()
                .filter(|value| matches!(Const::from_expr(value), Const::Duration(_)))
                .and_then(|value| jadpo_std::Dur::parse(&tree::written(value.syntax())))
                .and_then(|duration| u64::try_from(duration.millis).ok())
                .filter(|millis| *millis > 0);
            let Some(millis) = millis.filter(|_| who.contains('.') || is_lower_snake(&who)) else {
                let span = self.span(&entry);
                self.report(
                    &rule::JOURNEY_ITEM_INVALID,
                    format!("`{who}` doesn't say how long it usually takes"),
                    (span, "not a name and a duration"),
                    REASON,
                    "Write who and how long, such as `<who>: 7d`",
                );
                return None;
            };
            out.push((who, millis));
        }
        if out.is_empty() {
            self.report(
                &rule::JOURNEY_ITEM_INVALID,
                "`waits_for:` doesn't say who",
                (key, "nobody named"),
                REASON,
                "Write who and how long, such as `waits_for: { <who>: 7d }`",
            );
            return None;
        }
        Some(Next::Waits(out))
    }

    fn ending(&mut self, member: &ast::Member, key: Span) -> Option<Ending> {
        let value = member.value();
        let found = value
            .as_ref()
            .and_then(tree::dotted)
            .and_then(|(first, rest)| {
                let [variant] = rest.as_slice() else {
                    return None;
                };
                (tree::name_ref_text(&first)? == Ending::NAME).then_some(())?;
                Ending::from_name(&tree::name_ref_text(variant)?)
            });
        if found.is_none() {
            let span = value.map_or(key, |value| self.span(&value));
            self.report(
                &rule::JOURNEY_ITEM_INVALID,
                "`ends:` doesn't say how the journey ends",
                (span, "not an `Ending`"),
                "A journey ends as the person hoped, `Ending.goal`, or another way, `Ending.stopped`.",
                "Write `ends: Ending.goal` or `ends: Ending.stopped`",
            );
        }
        found
    }
}

/// The names of a path's placeholders, in order.
fn params(segments: &[Segment]) -> Vec<&str> {
    segments
        .iter()
        .filter_map(|segment| match segment {
            Segment::Param { name, .. } => Some(name.as_str()),
            Segment::Fixed(_) => None,
        })
        .collect()
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}
