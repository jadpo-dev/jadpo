//! Which pages have something for Jadpo's script to do (area 22, "Pages with
//! a script"; chunk PG8).

use jadpo_db::{Db, Project};

/// The journeys, pages and boards that need the script, each by name once.
/// This is where a feature that needs it says so: it alone decides which
/// pages are sent the script, whether a deployable holds it, and whether the
/// app is asked for its words.
pub fn journeys(db: &dyn Db, project: Project) -> Vec<String> {
    let mut names: Vec<String> = refreshed(db, project);
    names.sort();
    names.dedup();
    names
}

/// Those that bring themselves up to date (area 22, "Pages that update by
/// themselves"; chunk PG9).
fn refreshed(db: &dyn Db, project: Project) -> Vec<String> {
    let pages = crate::journeys::models(db, project)
        .filter(|page| page.refresh_on.is_some())
        .map(|page| page.name.clone());
    let journeys = project
        .files(db)
        .iter()
        .flat_map(|file| crate::journeys::journeys_in(db, project, *file))
        .filter_map(|read| read.model.as_ref())
        .filter(|journey| journey.refresh_on.is_some())
        .map(|journey| journey.name.clone());
    pages.chain(journeys).collect()
}
