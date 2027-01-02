//! The words of a journey (area 22, "Words"): a page holds none, so each
//! stage's title and text are in its domain's language files, nested under
//! the journey's name as the journey nests them:
//!
//! ```text
//! place_order: {
//!     stages: {
//!         placed: "We've got your order" {
//!             say: "We'll start packing soon."
//!         }
//!     }
//! }
//! ```
//!
//! Each wording is one [`Subject`] with a dotted key,
//! `place_order.stages.placed` and `place_order.stages.placed.say`, so what
//! every translation has is theirs too: each supported locale words them,
//! a stale one is found, and a translation service is sent them.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::{Db, File, Folder, ItemKind, Ownership, Place, Project, Symbol, symbols};
use jadpo_diag::Span;
use jadpo_std::translation::ParamKind;

use super::declared::{
    Class, Kind, Mode, SHARED, Subject, Subjects, classify, language_files, scope_of, subjects,
};
use super::exchange::string_literal;
use super::language::{LanguageFile, Member, language_file};
use crate::case::to_snake;
use crate::journeys::{
    Board, ButtonModel, FieldModel, FormModel, Link, Listing, PLACES, PageModel, Price, Shows,
    Timeline, asked_type, components, components_in, has_site, journeys_on, pages_on,
    platforms::{OVERRIDES, Platform, platforms},
    site_on,
};
use crate::lookups::{Lookup, Name, file_at};
use crate::maps::{MAPS, credit_key, has_maps};
use crate::types::{Def, Ty, TypeView};

/// The block that holds what a journey says at each stage.
const STAGES: &str = "stages";

/// The member that holds a stage's text, under its title.
pub(super) const SAY: &str = "say";

/// The member that nests the words of the journey called `name`.
pub fn page_key(name: &str) -> String {
    to_snake(name)
}

/// Whether a declaration is drawn, with words of its own.
fn has_words(symbol: &Symbol) -> bool {
    matches!(
        symbol.kind,
        ItemKind::Journey | ItemKind::Page | ItemKind::Component
    ) && !symbol.test
}

/// A scope's journeys, pages and components, in path order.
fn journeys<'a>(db: &'a dyn Db, project: Project, scope: &str) -> Vec<&'a Symbol> {
    let mut found: Vec<&Symbol> = symbols(db, project)
        .declarations
        .values()
        .flatten()
        .filter(|symbol| has_words(symbol))
        .filter(|symbol| scope_of(&symbol.ownership).as_deref() == Some(scope))
        .collect();
    found.sort_by(|a, b| (&a.path, a.index).cmp(&(&b.path, b.index)));
    found
}

/// The scopes with a journey, whose words need language files.
pub(super) fn scopes(db: &dyn Db, project: Project) -> BTreeSet<String> {
    symbols(db, project)
        .declarations
        .values()
        .flatten()
        .filter(|symbol| has_words(symbol))
        .filter_map(|symbol| scope_of(&symbol.ownership))
        .chain((has_site(db, project) || has_maps(db, project)).then(|| SHARED.to_string()))
        .collect()
}

/// The member that nests what every page says.
pub const SITE: &str = "site";

/// The section `name` of `application { }`, which its words are about.
fn section(name: &str, at: &Span) -> Symbol {
    Symbol {
        name: name.to_string(),
        kind: ItemKind::Page,
        public: false,
        path: at.path.clone(),
        index: Symbol::PROVIDED,
        library: None,
        ownership: Ownership::Shared,
        place: Place::Folder(Folder::Translations),
        test: false,
        transitions: Vec::new(),
        provided: None,
        scope: None,
        canonical: name.to_string(),
    }
}

/// What `application { maps: }` says under each map: who made it.
fn map_words(db: &dyn Db, project: Project, out: &mut Vec<Subject>) {
    let read = crate::maps::maps(db, project);
    let Some(at) = &read.at else {
        return;
    };
    let symbol = section(MAPS, at);
    let nothing = Shown {
        of: MAPS.to_string(),
        fields: Vec::new(),
        ..Shown::default()
    };
    let mut say = sayer(out, &symbol, at);
    for name in &read.credits {
        say(
            credit_key(name),
            Kind::PageWords,
            &nothing,
            format!("Who made the app's maps, under each one: the link `{name}`."),
        );
    }
}

/// What `application { site: }` says on every page: the site's name, and
/// each link's. It is in no declaration, so its words stand at `site:`.
fn site_words(db: &dyn Db, project: Project, platform: Platform, out: &mut Vec<Subject>) {
    let Some(read) = site_on(db, project, platform) else {
        return;
    };
    let symbol = section(SITE, &read.at);
    let nothing = Shown {
        of: SITE.to_string(),
        fields: Vec::new(),
        ..Shown::default()
    };
    let mut say = sayer(out, &symbol, &read.at);
    say(
        SITE.to_string(),
        Kind::PageWords,
        &nothing,
        "What the site is called, at the top of every page.".to_string(),
    );
    if read.notices.is_empty() {
        say(
            format!("{SITE}.notice"),
            Kind::PageText,
            &nothing,
            "What is said to everyone above the site's name, such as an offer.".to_string(),
        );
    }
    for group in &read.groups {
        say(
            format!("{SITE}.footer.{group}"),
            Kind::PageWords,
            &nothing,
            format!("The heading of the links `{group}` in the footer of every page."),
        );
    }
    if read.search.is_some() {
        say(
            format!("{SITE}.search"),
            Kind::PageWords,
            &nothing,
            "What the search at the top of every page is for.".to_string(),
        );
    }
    for (place, links) in
        PLACES
            .iter()
            .zip([&read.header, &read.sidebar, &read.footer, &read.notices])
    {
        for link in links {
            say(
                format!("{SITE}.{place}.{}", link.name),
                Kind::PageWords,
                &nothing,
                format!(
                    "The {} `{}` in the {place} of every page.",
                    match link.on_press {
                        Some(_) => "button",
                        None => "link",
                    },
                    link.name
                ),
            );
            let Some(count) = &link.count else {
                continue;
            };
            let number = Shown {
                of: count.output.clone(),
                fields: vec![(count.shows.clone(), ParamKind::Number)],
                ..Shown::default()
            };
            say(
                format!("{SITE}.{place}.{}.count", link.name),
                Kind::PageWords,
                &number,
                format!(
                    "The link `{}` in the {place} of every page, when there are any of what it leads to.",
                    link.name
                ),
            );
        }
    }
}

/// The members of a scope's language files that nest a journey's words.
#[salsa::tracked(returns(ref))]
pub(super) fn journey_keys<'db>(
    db: &'db dyn Db,
    project: Project,
    scope: Name<'db>,
) -> BTreeSet<String> {
    journeys(db, project, scope.text(db))
        .into_iter()
        .map(|symbol| to_snake(&symbol.name))
        .chain((scope.text(db) == SHARED && has_site(db, project)).then(|| SITE.to_string()))
        .chain((scope.text(db) == SHARED && has_maps(db, project)).then(|| MAPS.to_string()))
        .collect()
}

/// The platform that `key` says something else on, by its name, and the key
/// of what the page says everywhere: `android` and `visit.links.book` for
/// `visit.platform_overrides.android.links.book`.
pub(super) fn overridden(key: &str) -> Option<(&str, String)> {
    let (page, rest) = key.split_once('.')?;
    let rest = rest.strip_prefix(OVERRIDES)?.strip_prefix('.')?;
    Some(match rest.split_once('.') {
        Some((platform, inner)) => (platform, format!("{page}.{inner}")),
        None => (rest, page.to_string()),
    })
}

/// What the language file `file` says on one platform alone, by its key.
#[salsa::tracked(returns(ref))]
pub(crate) fn overrides_in(db: &dyn Db, project: Project, file: File) -> BTreeSet<String> {
    let read = language_file(db, project, file).as_ref();
    read.into_iter()
        .flat_map(|read| &read.members)
        .filter(|member| overridden(&member.name).is_some())
        .map(|member| member.name.clone())
        .collect()
}

/// What of `said`, a page's words on `platform`, a language file says
/// differently there.
fn differs(said: &[Subject], platform: Platform, written: &BTreeSet<String>) -> Vec<Subject> {
    if written.is_empty() {
        return Vec::new();
    }
    said.iter()
        .filter_map(|subject| {
            let (page, rest) = match subject.key.split_once('.') {
                Some((page, rest)) => (page, format!(".{rest}")),
                None => (subject.key.as_str(), String::new()),
            };
            let key = format!("{page}.{OVERRIDES}.{}{rest}", platform.name());
            let what = subject.description.as_deref().unwrap_or_default();
            written.contains(&key).then(|| Subject {
                key,
                kind: Kind::PageOverride,
                description: Some(format!("On {} alone. {what}", platform.called())),
                ..subject.clone()
            })
        })
        .collect()
}

/// Everything a scope's language files word: its [`subjects`], and its
/// journeys' words. Code calls only the first, and reading a journey reads
/// the routes, so what one call asks never depends on these.
#[salsa::tracked(returns(ref))]
pub fn worded<'db>(db: &'db dyn Db, project: Project, scope: Name<'db>) -> Subjects {
    let mut out = subjects(db, project, scope).clone();
    let written: BTreeSet<String> = language_files(db, project, scope.text(db))
        .into_iter()
        .flat_map(|file| overrides_in(db, project, file).iter().cloned())
        .collect();
    if scope.text(db) == SHARED && out.get(SITE).is_none() {
        for platform in platforms(db, project) {
            let mut said = Vec::new();
            site_words(db, project, *platform, &mut said);
            out.list.extend(differs(&said, *platform, &written));
            also(&mut out.list, said);
        }
    }
    if scope.text(db) == SHARED && out.get(MAPS).is_none() {
        map_words(db, project, &mut out.list);
    }
    for symbol in journeys(db, project, scope.text(db)) {
        let key = to_snake(&symbol.name);
        // A name another subject of the scope took is the naming rules' to
        // report; the first is kept.
        if out.get(&key).is_some() {
            continue;
        }
        let file = file_at(db, project, Name::new(db, symbol.path.clone()));
        let lookup = Lookup::within(db, project, &symbol.ownership);
        if symbol.kind == ItemKind::Component {
            let read = file.and_then(|file| {
                components_in(db, project, file)
                    .iter()
                    .find(|read| read.name == symbol.name && read.model.is_some())
            });
            // Which words it reads is known once its files read.
            let Some(read) = read.filter(|read| read.problems.is_empty()) else {
                out.unread.push(key);
                continue;
            };
            out.components.push(key.clone());
            let mut said = Vec::new();
            let mut say = sayer(&mut said, symbol, &read.at);
            for (word, fills) in components::words(db, project, scope.text(db), read) {
                let shown = Shown {
                    of: symbol.name.clone(),
                    fields: fills
                        .into_iter()
                        .map(|name| (name, ParamKind::Text))
                        .collect(),
                    ..Shown::default()
                };
                say(
                    format!("{key}.{word}"),
                    Kind::PageWords,
                    &shown,
                    format!("What the component `{}` says as `{word}`.", symbol.name),
                );
            }
            drop(say);
            for platform in platforms(db, project) {
                out.list.extend(differs(&said, *platform, &written));
            }
            out.list.extend(said);
            continue;
        }
        // Every platform's words, since one language file words them all.
        for platform in platforms(db, project) {
            let mut said = Vec::new();
            let place = (project, file, *platform);
            match drawn_words(db, place, (&lookup, &key), symbol, &mut said) {
                Some(()) => {
                    out.list.extend(differs(&said, *platform, &written));
                    also(&mut out.list, said);
                }
                None if !out.unread.contains(&key) => out.unread.push(key.clone()),
                None => {}
            }
        }
    }
    out
}

/// Adds what isn't in `list` yet, since platforms say most of it alike.
fn also(list: &mut Vec<Subject>, said: Vec<Subject>) {
    for subject in said {
        if !list.iter().any(|held| held.key == subject.key) {
            list.push(subject);
        }
    }
}

/// What the page or the journey `symbol` says on a platform, which is
/// nothing where it isn't; `None` when it doesn't read.
fn drawn_words(
    db: &dyn Db,
    (project, file, platform): (Project, Option<File>, Platform),
    (lookup, key): (&Lookup<'_>, &str),
    symbol: &Symbol,
    out: &mut Vec<Subject>,
) -> Option<()> {
    let file = file?;
    if symbol.kind == ItemKind::Page {
        let mut pages = pages_on(db, project, file, platform).iter();
        if let Some(read) = pages.find(|read| read.name == symbol.name) {
            let model = read.model.as_ref()?;
            general_words(lookup, key, model, &mut sayer(out, symbol, &read.at));
        }
        return Some(());
    }
    let mut journeys = journeys_on(db, project, file, platform).iter();
    if let Some(read) = journeys.find(|read| read.name == symbol.name) {
        let model = read.model.as_ref()?;
        let mut say = sayer(out, symbol, &read.stages_span);
        if let Some(form) = &model.form {
            form_words(lookup, key, &symbol.name, form, &mut say);
        }
        fact_words(key, &symbol.name, &model.facts, &mut say);
        fact_hints(key, &symbol.name, &model.facts, &mut say);
        timeline_words(key, &symbol.name, model.timeline.as_ref(), &mut say);
        let shown = written(lookup, &model.output);
        link_words(key, &symbol.name, &model.links, &shown, &mut say);
        photo_words(key, &symbol.name, model.photo.as_ref(), &shown, &mut say);
        if let Some(rows) = &model.rows {
            row_words(lookup, key, &symbol.name, rows, &mut say);
            say(
                format!("{key}.none"),
                Kind::PageWords,
                &Shown {
                    of: symbol.name.clone(),
                    fields: Vec::new(),
                    ..Shown::default()
                },
                format!(
                    "What the page `{}` says when its list is empty.",
                    symbol.name
                ),
            );
        }
        for stage in &model.stages {
            let buttons = &stage.buttons;
            let next = &stage.next;
            let stage = &stage.name;
            let title = format!("{key}.{STAGES}.{stage}");
            let when = format!(
                "of the page `{}` when its record is at `{stage}`",
                symbol.name
            );
            say(
                title.clone(),
                Kind::PageWords,
                &shown,
                format!("The title {when}."),
            );
            say(
                format!("{title}.{SAY}"),
                Kind::PageText,
                &shown,
                format!("The text under the title {when}."),
            );
            let (turn, rest, others) = model.people.seen_by(next);
            let each = turn
                .iter()
                .map(|person| (person.name.as_str(), person.written.as_str(), true))
                .chain(
                    rest.iter()
                        .map(|p| (p.name.as_str(), p.written.as_str(), false)),
                )
                .chain(others.then_some(("others", "everyone else", true)));
            for (name, who, needed) in each {
                let own = format!("{title}.seen_by.{name}");
                say(
                    own.clone(),
                    if needed {
                        Kind::PageWords
                    } else {
                        Kind::PageText
                    },
                    &shown,
                    format!("The title {when}, for {who}."),
                );
                say(
                    format!("{own}.{SAY}"),
                    Kind::PageText,
                    &shown,
                    format!("The text under the title {when}, for {who}."),
                );
            }
            for button in buttons {
                let label = format!("{title}.actions.{}", button.name);
                let of = format!("the button `{}` {when}", button.name);
                say(
                    label.clone(),
                    Kind::PageWords,
                    &shown,
                    format!("What {of} says."),
                );
                if button.needs.is_some() {
                    say(
                        format!("{label}.needs"),
                        Kind::PageWords,
                        &shown,
                        format!("Why {of} can't be pressed yet."),
                    );
                }
                dialog_words(&label, &of, button, &shown, &mut say);
                field_words(lookup, &label, &symbol.name, &button.fields, &mut say);
            }
        }
    }
    Some(())
}

/// What adds each thing `symbol` says to `list`.
fn sayer<'a>(
    list: &'a mut Vec<Subject>,
    symbol: &'a Symbol,
    at: &'a Span,
) -> impl FnMut(String, Kind, &Shown, String) + 'a {
    move |key, kind, shown, what| {
        list.push(Subject {
            key,
            type_name: shown.of.clone(),
            kind,
            symbol: symbol.clone(),
            name_span: at.clone(),
            params: Vec::new(),
            placeholders: shown.fields.clone(),
            unwritable: shown.unwritable.clone(),
            mode: Mode::Plain,
            formats: Vec::new(),
            broken: false,
            builtin: None,
            description: Some(what),
        });
    }
}

/// What the picture of a record shows, for whoever can't see it.
fn photo_words(
    key: &str,
    page: &str,
    photo: Option<&String>,
    about: &Shown,
    say: &mut impl FnMut(String, Kind, &Shown, String),
) {
    if photo.is_some() {
        say(
            format!("{key}.photo"),
            Kind::PageWords,
            about,
            format!("What the photo on the page `{page}` shows, for whoever can't see it."),
        );
    }
}

/// What is said of the price a record had before, beside the one it has.
fn price_words(
    key: &str,
    page: &str,
    price: Option<&Price>,
    about: &Shown,
    say: &mut impl FnMut(String, Kind, &Shown, String),
) {
    if price.is_some_and(|price| price.was.is_some()) {
        say(
            format!("{key}.price.was"),
            Kind::PageWords,
            about,
            format!(
                "What the old price on the page `{page}` is, for whoever can't see the line through it."
            ),
        );
    }
}

/// What each of a page's facts is called.
fn fact_words(
    key: &str,
    page: &str,
    facts: &[String],
    say: &mut impl FnMut(String, Kind, &Shown, String),
) {
    let nothing = Shown {
        of: page.to_string(),
        fields: Vec::new(),
        ..Shown::default()
    };
    for fact in facts {
        say(
            format!("{key}.show.{fact}"),
            Kind::PageWords,
            &nothing,
            format!("What `{fact}` is called on the page `{page}`."),
        );
    }
}

/// What the stages a page's record has been through are called together.
fn timeline_words(
    key: &str,
    page: &str,
    timeline: Option<&Timeline>,
    say: &mut impl FnMut(String, Kind, &Shown, String),
) {
    if timeline.is_none() {
        return;
    }
    say(
        format!("{key}.timeline"),
        Kind::PageWords,
        &Shown {
            of: page.to_string(),
            fields: Vec::new(),
            ..Shown::default()
        },
        format!("The heading over the stages a record has been through, on the page `{page}`."),
    );
}

/// What explains each of a page's facts, which one about a row has no room
/// for.
fn fact_hints(
    key: &str,
    page: &str,
    facts: &[String],
    say: &mut impl FnMut(String, Kind, &Shown, String),
) {
    let nothing = Shown {
        of: page.to_string(),
        fields: Vec::new(),
        ..Shown::default()
    };
    for fact in facts {
        say(
            format!("{key}.show.{fact}.hint"),
            Kind::PageText,
            &nothing,
            format!("What explains `{fact}` on the page `{page}`, a press away."),
        );
    }
}

/// What each row of a list says, under `each` in `key`.
fn row_words(
    lookup: &Lookup<'_>,
    key: &str,
    page: &str,
    rows: &Listing,
    say: &mut impl FnMut(String, Kind, &Shown, String),
) {
    let key = format!("{key}.each");
    let row = written(lookup, &rows.item);
    say(
        key.clone(),
        Kind::PageWords,
        &row,
        format!("What each row of the page `{page}` is called."),
    );
    say(
        format!("{key}.{SAY}"),
        Kind::PageText,
        &row,
        format!("The text under each row of the page `{page}`."),
    );
    photo_words(&key, page, rows.photo.as_ref(), &row, say);
    price_words(&key, page, rows.price.as_ref(), &row, say);
    fact_words(&key, page, &rows.facts, say);
    for button in &rows.buttons {
        button_words(lookup, &key, page, button, &row, say);
    }
}

/// What a general page says (area 22, "General pages").
fn general_words(
    lookup: &Lookup<'_>,
    key: &str,
    model: &PageModel,
    say: &mut impl FnMut(String, Kind, &Shown, String),
) {
    let page = &model.name;
    let nothing = Shown {
        of: page.clone(),
        fields: Vec::new(),
        ..Shown::default()
    };
    let about = match &model.shows {
        Shows::Record { output, .. } => written(lookup, output),
        Shows::List { .. } | Shows::Board(_) | Shows::Drawn { .. } | Shows::Words { .. } => Shown {
            of: page.clone(),
            fields: Vec::new(),
            ..Shown::default()
        },
    };
    say(
        key.to_string(),
        Kind::PageWords,
        &about,
        format!("The title of the page `{page}`."),
    );
    say(
        format!("{key}.{SAY}"),
        Kind::PageText,
        &about,
        format!("The text under the title of the page `{page}`."),
    );
    say(
        format!("{key}.description"),
        Kind::PageText,
        &about,
        format!("What search engines, and wherever it is shared, say of the page `{page}`."),
    );
    if !model.find_by.is_empty() {
        field_words(lookup, key, page, &model.find_by, say);
        for field in &model.find_by {
            let ty = model
                .input
                .as_deref()
                .and_then(|input| asked_type(lookup, input, &field.name));
            // Only one that is picked has a way to pick nothing.
            // Several are left open by ticking none.
            if field.many {
                continue;
            }
            let picked = field.choices.is_some()
                || ty.is_some_and(|ty| {
                    matches!(classify(lookup, &ty), Class::Enum(_))
                        || lookup.representation(&ty) == Some(crate::types::Prim::Bool)
                });
            if !picked {
                continue;
            }
            say(
                format!("{key}.fields.{}.any", field.name),
                Kind::PageWords,
                &nothing,
                format!(
                    "What leaving `{}` open is called on the page `{page}`.",
                    field.name
                ),
            );
        }
        say(
            format!("{key}.find"),
            Kind::PageWords,
            &nothing,
            format!("The button that searches the page `{page}`."),
        );
    }
    let presses = |key: &str, buttons: &[ButtonModel], about: &Shown, say: &mut _| {
        for button in buttons {
            button_words(lookup, key, page, button, about, say);
        }
    };
    if let Some(found) = &model.found {
        say(
            format!("{key}.found"),
            Kind::PageWords,
            &written(lookup, &found.output),
            format!("How many the page `{page}` says there are."),
        );
    }
    if let Some(rows) = model.rows() {
        row_words(lookup, key, page, rows, say);
    }
    timeline_words(key, page, model.timeline.as_ref(), say);
    if model.chart.is_some() {
        for (part, what) in [
            ("chart", "What the chart is of"),
            ("chart.across", "What the chart goes along"),
            ("chart.up", "What the chart's numbers are"),
        ] {
            say(
                format!("{key}.{part}"),
                Kind::PageWords,
                &nothing,
                format!("{what}, on the page `{page}`."),
            );
        }
    }
    for order in &model.sort {
        say(
            format!("{key}.sort.{}", order.name),
            Kind::PageWords,
            &nothing,
            format!("The order `{}` on the page `{page}`.", order.name),
        );
    }
    if !model.sort.is_empty() {
        say(
            format!("{key}.sort"),
            Kind::PageWords,
            &nothing,
            format!("What is said before the orders the page `{page}` can be put in."),
        );
    }
    if model.rows().is_some() || matches!(model.shows, Shows::Board(_) | Shows::Drawn { .. }) {
        say(
            format!("{key}.none"),
            Kind::PageWords,
            &nothing,
            format!("What the page `{page}` says when its list is empty."),
        );
    }
    if model.keeps && matches!(model.shows, Shows::Record { rows: None, .. }) {
        say(
            format!("{key}.none"),
            Kind::PageWords,
            &nothing,
            format!("The title of the page `{page}` while there is nothing to show."),
        );
    }
    let after = match &model.shows {
        Shows::List { after, .. } | Shows::Drawn { after, .. } => after.as_ref(),
        Shows::Board(board) => board.after.as_ref(),
        Shows::Record { .. } | Shows::Words { .. } => None,
    };
    if after.is_some() {
        say(
            format!("{key}.more"),
            Kind::PageWords,
            &nothing,
            format!("The link to the rows after those the page `{page}` shows."),
        );
    }
    if model.picture.is_some() {
        say(
            format!("{key}.picture"),
            Kind::PageWords,
            &nothing,
            format!("What the picture on the page `{page}` shows, for whoever can't see it."),
        );
    }
    match &model.shows {
        Shows::List { .. } => {}
        Shows::Board(board) => {
            let card = written(lookup, &board.item);
            board_words(key, page, board, &card, say);
            presses(key, &board.buttons, &card, say);
        }
        // The component says it in words of its own.
        Shows::Drawn { .. } => {}
        Shows::Words { sections } => {
            for held in sections {
                let section = &held.name;
                let key = format!("{key}.sections.{section}");
                say(
                    key.clone(),
                    Kind::PageWords,
                    &nothing,
                    format!("The heading of the section `{section}` of the page `{page}`."),
                );
                say(
                    format!("{key}.{SAY}"),
                    Kind::PageText,
                    &nothing,
                    format!("The text of the section `{section}` of the page `{page}`."),
                );
                if held.picture.is_some() {
                    say(
                        format!("{key}.picture"),
                        Kind::PageWords,
                        &nothing,
                        format!(
                            "What the picture in the section `{section}` of the page `{page}` shows, for whoever can't see it."
                        ),
                    );
                }
                if let Some((_, rows)) = &held.list {
                    row_words(lookup, &key, page, rows, say);
                    say(
                        format!("{key}.none"),
                        Kind::PageWords,
                        &nothing,
                        format!(
                            "What the section `{section}` of the page `{page}` says with nothing to list."
                        ),
                    );
                }
                for Link { name, .. } in &held.links {
                    say(
                        format!("{key}.links.{name}"),
                        Kind::PageWords,
                        &nothing,
                        format!(
                            "The link `{name}` in the section `{section}` of the page `{page}`."
                        ),
                    );
                }
            }
        }
        Shows::Record {
            photo,
            more,
            price,
            facts,
            buttons,
            ..
        } => {
            photo_words(key, page, photo.as_ref(), &about, say);
            if let Some(more) = more {
                say(
                    format!("{key}.photo.more"),
                    Kind::PageWords,
                    &written(lookup, &more.item),
                    format!(
                        "What each photo after the first on the page `{page}` shows, for whoever can't see it."
                    ),
                );
            }
            price_words(key, page, price.as_ref(), &about, say);
            fact_words(key, page, facts, say);
            fact_hints(key, page, facts, say);
            presses(key, buttons, &about, say);
        }
    }
    link_words(key, page, &model.links, &about, say);
}

/// What each of a page's own `links` says, `about` its record.
fn link_words(
    key: &str,
    page: &str,
    links: &[Link],
    about: &Shown,
    say: &mut impl FnMut(String, Kind, &Shown, String),
) {
    let nothing = Shown {
        of: page.to_string(),
        fields: Vec::new(),
        ..Shown::default()
    };
    for Link { name, opens, .. } in links {
        // Only one about the record is never there without it.
        let gives = if opens.is_some() { about } else { &nothing };
        say(
            format!("{key}.links.{name}"),
            Kind::PageWords,
            gives,
            format!("The link `{name}` on the page `{page}`."),
        );
    }
}

/// What a board says of its cards, but for their buttons (area 22,
/// "Boards").
fn board_words(
    key: &str,
    page: &str,
    board: &Board,
    card: &Shown,
    say: &mut impl FnMut(String, Kind, &Shown, String),
) {
    let nothing = Shown {
        of: page.to_string(),
        fields: Vec::new(),
        ..Shown::default()
    };
    say(
        format!("{key}.card"),
        Kind::PageWords,
        card,
        format!("What each card of the board `{page}` is called."),
    );
    say(
        format!("{key}.card.{SAY}"),
        Kind::PageText,
        card,
        format!("The text under the name of each card of the board `{page}`."),
    );
    photo_words(key, page, board.photo.as_ref(), card, say);
    fact_words(key, page, &board.facts, say);
    if board.count.is_some() {
        say(
            format!("{key}.all"),
            Kind::PageWords,
            &nothing,
            format!("What the board `{page}` calls every one of them, beside how many there are."),
        );
    }
}

/// What the button `button` says, worded under `above`.
fn button_words(
    lookup: &Lookup<'_>,
    above: &str,
    page: &str,
    button: &ButtonModel,
    about: &Shown,
    say: &mut impl FnMut(String, Kind, &Shown, String),
) {
    let label = format!("{above}.actions.{}", button.name);
    let of = format!("the button `{}` on the page `{page}`", button.name);
    say(
        label.clone(),
        Kind::PageWords,
        about,
        format!("What {of} says."),
    );
    if button.needs.is_some() {
        say(
            format!("{label}.needs"),
            Kind::PageWords,
            about,
            format!("Why {of} can't be pressed yet."),
        );
    }
    // One that leaves for another site is answered there.
    if button.on_press.is_some() && button.leaves_for.is_none() {
        say(
            format!("{label}.done"),
            Kind::PageText,
            &Shown {
                of: page.to_string(),
                ..Shown::default()
            },
            format!("What whoever pressed {of} is told once it has worked."),
        );
    }
    dialog_words(&label, &of, button, about, say);
    field_words(lookup, &label, page, &button.fields, say);
}

/// What the dialog that a button opens says, worded under the button's own
/// `label`.
fn dialog_words(
    label: &str,
    of: &str,
    button: &ButtonModel,
    about: &Shown,
    say: &mut impl FnMut(String, Kind, &Shown, String),
) {
    if button.dialog.is_none() {
        return;
    }
    let title = format!("{label}.dialog");
    say(
        title.clone(),
        Kind::PageWords,
        about,
        format!("The title of the dialog that {of} opens."),
    );
    say(
        format!("{title}.{SAY}"),
        Kind::PageText,
        about,
        format!("The text under the title of the dialog that {of} opens."),
    );
}

/// What a wording can write: the fields of the type of this name.
#[derive(Default)]
struct Shown {
    of: String,
    fields: Vec<(String, ParamKind)>,
    /// The fields it has that no wording can write.
    unwritable: Vec<String>,
}

/// Whether no value of the enum called `name` holds more than its name.
pub fn plain(lookup: &Lookup<'_>, name: &str) -> bool {
    matches!(lookup.def(name), Some(Def::Enum { variants })
        if variants.iter().all(|variant| variant.fields.as_ref().is_none_or(Vec::is_empty)))
}

/// Whether a value of this type is always one of a [`plain`] enum's: `false`
/// for one that may be missing.
fn always_worded(lookup: &Lookup<'_>, ty: &Ty) -> bool {
    let mut ty = ty.clone();
    while let Ty::Field(host, path) = &ty {
        let Some(field) = lookup.field(host, path) else {
            return false;
        };
        ty = field.declared.clone();
    }
    matches!(&ty, Ty::Named(name) if plain(lookup, name))
}

/// The fields of an output that a wording can write.
fn written(lookup: &Lookup<'_>, output: &str) -> Shown {
    let held = lookup.fields(output);
    let held = || held.iter().flat_map(|fields| fields.iter());
    let fields: Vec<(String, ParamKind)> = held()
        .filter_map(|field| match classify(lookup, &field.declared) {
            Class::Kind(
                kind
                @ (ParamKind::Text | ParamKind::Number | ParamKind::Money | ParamKind::Percent),
            ) => Some((field.name.clone(), kind)),
            // An enum, one picked from a record too, is written as the
            // language files call its value.
            Class::Enum(_) | Class::Unsupported if always_worded(lookup, &field.declared) => {
                Some((field.name.clone(), ParamKind::Text))
            }
            _ => None,
        })
        .collect();
    let unwritable = held()
        .map(|field| &field.name)
        .filter(|name| fields.iter().all(|(written, _)| written != *name))
        .cloned()
        .collect();
    Shown {
        of: output.to_string(),
        fields,
        unwritable,
    }
}

/// What the answers asked for under `above` are called, and what goes with
/// choosing one.
fn field_words(
    lookup: &Lookup<'_>,
    above: &str,
    page: &str,
    fields: &[FieldModel],
    say: &mut impl FnMut(String, Kind, &Shown, String),
) {
    let nothing = Shown {
        of: page.to_string(),
        fields: Vec::new(),
        ..Shown::default()
    };
    for field in fields {
        let label = format!("{above}.fields.{}", field.name);
        let of = format!("`{}` on the page `{page}`", field.name);
        say(
            label.clone(),
            Kind::PageWords,
            &nothing,
            format!("What the answer {of} is called."),
        );
        say(
            format!("{label}.hint"),
            Kind::PageText,
            &nothing,
            format!("Help with the answer {of}."),
        );
        let Some(choices) = &field.choices else {
            continue;
        };
        let item = written(lookup, &choices.item);
        let mut more = |name: &str, item: &Shown, what: &str| {
            say(
                format!("{label}.{name}"),
                Kind::PageWords,
                item,
                format!("{what}, for the answer {of}."),
            );
        };
        if field.rows.is_some() {
            more("none", &nothing, "What is said before anything is added");
            more("add", &item, "The button that adds one");
            more("count", &item, "What the number of one is called");
            more("remove", &item, "The button that takes one away");
            if choices.price.is_some() {
                more("total", &nothing, "What the price of them all is called");
            }
        } else {
            more(
                "none",
                &nothing,
                "What is said when there is nothing to choose",
            );
        }
        if choices.photo.is_some() {
            more("photo", &item, "What the photo of one shows");
        }
        if choices.left.is_some() {
            more("left.some", &item, "How many are left");
            more("left.none", &item, "What is said when none are left");
            // Only a basket asks for more than one.
            if field.rows.is_some() {
                more("left.short", &item, "What is said when too few are left");
            }
        }
    }
}

/// What a form says: each step's question, what each answer is called, and
/// the button that sends it. Nothing is known yet, so only a choice's words
/// can write anything: what its route returns for it.
fn form_words(
    lookup: &Lookup<'_>,
    journey: &str,
    page: &str,
    form: &FormModel,
    say: &mut impl FnMut(String, Kind, &Shown, String),
) {
    let nothing = Shown {
        of: page.to_string(),
        fields: Vec::new(),
        ..Shown::default()
    };
    let form_key = format!("{journey}.form");
    for step in &form.steps {
        let title = format!("{form_key}.steps.{}", step.name);
        say(
            title.clone(),
            Kind::PageWords,
            &nothing,
            format!("What the step `{}` of the page `{page}` asks.", step.name),
        );
        say(
            format!("{title}.{SAY}"),
            Kind::PageText,
            &nothing,
            format!(
                "The text under what the step `{}` of the page `{page}` asks.",
                step.name
            ),
        );
        field_words(lookup, &title, page, &step.fields, say);
    }
    for agreed in &form.agreed {
        say(
            format!("{form_key}.agrees_to.{}", agreed.name),
            Kind::PageWords,
            &nothing,
            format!(
                "What `{}` is called where the answers to the page `{page}` are checked.",
                agreed.name
            ),
        );
    }
    let check = format!("{form_key}.check");
    say(
        check.clone(),
        Kind::PageWords,
        &nothing,
        format!(
            "The title where the answers to the page `{page}` are checked before they are sent."
        ),
    );
    say(
        format!("{check}.send"),
        Kind::PageWords,
        &nothing,
        format!("The button that sends the answers to the page `{page}`."),
    );
    if let Some(shown) = &form.check {
        row_words(lookup, &check, page, &shown.rows, say);
        say(
            format!("{check}.none"),
            Kind::PageWords,
            &nothing,
            format!("What is said when the page `{page}` has nothing to list there."),
        );
    }
}

/// The last name of a dotted key.
pub(super) fn last(key: &str) -> &str {
    key.rsplit_once('.').map_or(key, |(_, last)| last)
}

/// The name of the block a dotted key is in, `place_order.stages`.
pub(super) fn parent(key: &str) -> &str {
    key.rsplit_once('.').map_or("", |(parent, _)| parent)
}

/// A block of a language file that nests a journey's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// The dotted name of what it is in.
    pub name: String,
    /// Its braces: where a title goes before it, and a member at its end.
    pub open: u32,
    pub close: u32,
}

/// Words to add below one place, as they nest.
#[derive(Debug, Default)]
struct Nest {
    text: Option<String>,
    inner: Vec<(String, Nest)>,
}

impl Nest {
    fn put(&mut self, path: &[&str], text: &str) {
        let Some((first, rest)) = path.split_first() else {
            self.text = Some(text.to_string());
            return;
        };
        let at = match self.inner.iter().position(|(name, _)| name == first) {
            Some(at) => at,
            None => {
                self.inner.push(((*first).to_string(), Nest::default()));
                self.inner.len() - 1
            }
        };
        self.inner[at].1.put(rest, text);
    }

    /// The members, each `name: "text" { ... }`.
    fn members(&self) -> String {
        let mut out = String::new();
        for (name, nest) in &self.inner {
            out.push_str(name);
            out.push(':');
            if let Some(text) = &nest.text {
                out.push(' ');
                out.push_str(&string_literal(text));
            }
            if !nest.inner.is_empty() {
                out.push_str(&format!(" {{\n{}}}", nest.members()));
            }
            out.push('\n');
        }
        out
    }
}

/// The edits that write a journey's words into a language file, each
/// `(start, end, replacement)`, and the members to add at its end.
pub(super) fn write(
    file: Option<&LanguageFile>,
    changes: &[(&str, &str)],
) -> (Vec<(usize, usize, String)>, Option<String>) {
    let member = |name: &str| -> Option<&Member> { file?.member(name) };
    let block = |name: &str| file?.blocks.iter().find(|block| block.name == name);
    let mut edits = Vec::new();
    let mut new = Nest::default();
    // Members to add at the end of a block, by where it closes, and blocks
    // to give a title that has none, by where it ends.
    let mut at_close: BTreeMap<u32, Nest> = BTreeMap::new();
    let mut after: BTreeMap<u32, Nest> = BTreeMap::new();
    for (key, text) in changes {
        if let Some(found) = member(key) {
            edits.push((
                found.span.start as usize,
                found.span.end as usize,
                string_literal(text),
            ));
            continue;
        }
        // A block with no title yet.
        if let Some(found) = block(key) {
            let open = found.open as usize;
            edits.push((open, open, format!("{} ", string_literal(text))));
            continue;
        }
        let path: Vec<&str> = key.split('.').collect();
        let place = (1..path.len()).rev().find_map(|depth| {
            let above = path[..depth].join(".");
            if let Some(found) = block(&above) {
                Some((depth, found.close, true))
            } else {
                member(&above).map(|found| (depth, found.span.end, false))
            }
        });
        match place {
            Some((depth, close, true)) => {
                at_close.entry(close).or_default().put(&path[depth..], text);
            }
            Some((depth, end, false)) => {
                after.entry(end).or_default().put(&path[depth..], text);
            }
            None => new.put(&path, text),
        }
    }
    for (close, nest) in at_close {
        edits.push((close as usize, close as usize, nest.members()));
    }
    for (end, nest) in after {
        edits.push((
            end as usize,
            end as usize,
            format!(" {{\n{}}}", nest.members()),
        ));
    }
    let new = new.members();
    let new = new.trim_end();
    (edits, (!new.is_empty()).then(|| new.to_string()))
}
