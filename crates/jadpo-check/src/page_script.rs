//! Which pages have something for Jadpo's script to do (area 22, "Pages with
//! a script"; chunk PG8).

use jadpo_db::{Db, Project};

use crate::journeys::{ButtonModel, Shows};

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
/// a component of the app's own, to begin its script and make its calls, and
/// those whose photo follows a choice, to change it at once.
fn helped(db: &dyn Db, project: Project) -> Vec<String> {
    let pages = crate::journeys::models(db, project)
        .filter(|page| {
            page.component.is_some()
                || matches!(
                    &page.shows,
                    Shows::Record {
                        follows: Some(_),
                        ..
                    }
                )
                || page.refresh_on.is_some()
                || page.buttons().any(helps)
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
            journey.component.is_some()
                || forms.any(|form| form.components().next().is_some())
                || journey.refresh_on.is_some()
                || buttons.any(helps)
        })
        .map(|journey| journey.name.clone());
    pages.chain(journeys).collect()
}

fn helps(button: &ButtonModel) -> bool {
    button.keep_offline || button.dialog.is_some()
}
