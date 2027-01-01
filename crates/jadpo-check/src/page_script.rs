//! Which pages have something for Jadpo's script to do (area 22, "Pages with
//! a script"; chunk PG8).

use jadpo_db::{Db, Project};

use crate::journeys::components::{self, uses::UseModel};
use crate::journeys::{ButtonModel, FieldModel, Listing, Platform, Shows};
use crate::lookups::Lookup;
use crate::types::{Prim, TypeView};

/// The journeys, pages and boards that need the script, each by name once.
/// This is where a feature that needs it says so: it alone decides which
/// pages are sent the script, whether a deployable holds it, and whether the
/// app is asked for its words.
pub fn journeys(db: &dyn Db, project: Project) -> Vec<String> {
    journeys_on(db, project, Platform::Web)
}

/// The same, as `platform` has the pages.
pub fn journeys_on(db: &dyn Db, project: Project, platform: Platform) -> Vec<String> {
    let mut names: Vec<String> = helped(db, project, platform);
    names.sort();
    names.dedup();
    names
}

/// The database what those pages were sent is kept in for an hour (area 22,
/// "When a page goes wrong"; chunk PG16): the one the app's sessions are in,
/// or else the first by name that holds any of its records. `None` when no
/// page has the script or the app keeps no records.
pub fn store(db: &dyn Db, project: Project) -> Option<String> {
    if journeys(db, project).is_empty() {
        return None;
    }
    records_store(db, project)
}

/// The database Jadpo keeps what no code names a store for: the one the
/// app's sessions are in, or else the first by name that holds any of its
/// records. `None` when the app keeps no records.
pub fn records_store(db: &dyn Db, project: Project) -> Option<String> {
    let entities = &crate::data::data_model(db, project).entities;
    let mut holding: Vec<&String> = entities
        .iter()
        .filter(|entity| !entity.redis)
        .filter_map(|entity| entity.store.as_ref())
        .collect();
    holding.sort();
    let sessions = crate::identity::identity(db, project).sessions_store();
    let sessions = sessions.filter(|name| holding.iter().any(|held| held.as_str() == *name));
    sessions
        .map(str::to_string)
        .or_else(|| holding.first().map(|name| name.to_string()))
}

/// Whether any of those pages is one whose own route is `served`.
pub fn sent(db: &dyn Db, project: Project, served: impl Fn(&str) -> bool) -> bool {
    let names = journeys(db, project);
    let pages = crate::journeys::models_on(db, project, Platform::Web);
    let mut pages = pages.filter(|page| names.contains(&page.name));
    let files = project.files(db).iter();
    let mut read = files
        .flat_map(|file| crate::journeys::journeys_in(db, project, *file))
        .filter_map(|read| read.model.as_ref())
        .filter(|journey| names.contains(&journey.name));
    pages.any(|page| page.load.as_ref().is_none_or(|load| served(load)))
        || read.any(|journey| served(&journey.load))
}

/// Those that bring themselves up to date (area 22, "Pages that update by
/// themselves"; chunk PG9), and those with a button whose press is kept while
/// there is no connection ("Pressing with no connection") or that asks in a
/// dialog, which an older browser can't open by itself, and those drawn with
/// a component of the app's own that has a script, to begin it and make its
/// calls, and
/// those whose photo follows a choice, to change it at once, or that start
/// with one made, to put another in the address, and
/// those with a map, to draw it, and
/// those with a row that slides, for its arrows, and those that show a time
/// or a timeline, to write it in its reader's own time zone.
fn helped(db: &dyn Db, project: Project, platform: Platform) -> Vec<String> {
    let lookup = Lookup::new(db, project);
    let timed = |(item, shown): (&str, &str)| {
        let mut fields = lookup.fields(item).unwrap_or_default().iter();
        fields.any(|field| {
            field.name == shown && lookup.representation(&field.declared) == Some(Prim::Instant)
        })
    };
    let of = |item: &str, facts: &[String]| facts.iter().any(|name| timed((item, name)));
    let listed = |rows: &Listing| of(&rows.item, &rows.facts);
    let begun = |used: &Option<UseModel>| {
        used.as_ref()
            .is_some_and(|used| components::has_script(db, project, used))
    };
    let pages = crate::journeys::models_on(db, project, platform)
        .filter(|page| {
            begun(&page.component)
                || matches!(
                    &page.shows,
                    Shows::Record {
                        follows: Some(_),
                        ..
                    }
                )
                || page.refresh_on.is_some()
                || page.slides()
                || page.has_map()
                || page.buttons().any(helps)
                || page.facts().into_iter().any(timed)
                || page.timeline.is_some()
                || page
                    .chart
                    .as_ref()
                    .is_some_and(|chart| timed((&chart.item, &chart.across)))
                || match &page.shows {
                    Shows::Words { sections, .. } => sections
                        .iter()
                        .filter_map(|section| section.list.as_ref())
                        .any(|(_, rows)| listed(rows)),
                    _ => false,
                }
        })
        .map(|page| page.name.clone());
    let journeys = project
        .files(db)
        .iter()
        .flat_map(|file| crate::journeys::journeys_on(db, project, *file, platform))
        .filter_map(|read| read.model.as_ref())
        .filter(|journey| {
            let mut buttons = journey.stages.iter().flat_map(|stage| &stage.buttons);
            let mut forms = journey.form.iter();
            begun(&journey.component)
                || forms.any(|form| {
                    form.components().next().is_some()
                        || form.check.as_ref().is_some_and(|check| listed(&check.rows))
                })
                || of(&journey.output, &journey.facts)
                || journey.timeline.is_some()
                || journey.has_map()
                || journey.rows.as_ref().is_some_and(listed)
                || journey.refresh_on.is_some()
                || buttons.any(helps)
        })
        .map(|journey| journey.name.clone());
    pages.chain(journeys).collect()
}

fn helps(button: &ButtonModel) -> bool {
    let begins = |field: &FieldModel| field.choices.as_ref().is_some_and(|held| held.first);
    button.keep_offline
        || button.at_once.is_some()
        || button.dialog.is_some()
        || button.fields.iter().any(begins)
}
