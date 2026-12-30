//! Which pages have something for Jadpo's script to do (area 22, "Pages with
//! a script"; chunk PG8).

use jadpo_db::{Db, Project};

use crate::journeys::components::{self, uses::UseModel};
use crate::journeys::{ButtonModel, FieldModel, Listing, Shows};
use crate::lookups::Lookup;
use crate::types::{Prim, TypeView};

/// The journeys, pages and boards that need the script, each by name once.
/// This is where a feature that needs it says so: it alone decides which
/// pages are sent the script, whether a deployable holds it, and whether the
/// app is asked for its words.
pub fn journeys(db: &dyn Db, project: Project) -> Vec<String> {
    let mut names: Vec<String> = helped(db, project);
    names.sort();
    names.dedup();
    names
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
fn helped(db: &dyn Db, project: Project) -> Vec<String> {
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
    let pages = crate::journeys::models(db, project)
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
        .flat_map(|file| crate::journeys::journeys_in(db, project, *file))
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
                || journey.rows.as_ref().is_some_and(listed)
                || journey.refresh_on.is_some()
                || buttons.any(helps)
        })
        .map(|journey| journey.name.clone());
    pages.chain(journeys).collect()
}

fn helps(button: &ButtonModel) -> bool {
    let begins = |field: &FieldModel| field.choices.as_ref().is_some_and(|held| held.first);
    button.keep_offline || button.dialog.is_some() || button.fields.iter().any(begins)
}
