//! Which pages have something for Jadpo's script to do (area 22, "Pages with
//! a script"; chunk PG8).

use jadpo_db::{Db, Project};

/// The journeys and pages that need the script, by name. This is where a
/// feature that needs it says so: it alone decides which pages are sent the
/// script, whether a deployable holds it, and whether the app is asked for
/// its words. A page drawn with a component of the app's own needs it, to
/// begin the component's script and make its calls.
pub fn journeys(db: &dyn Db, project: Project) -> Vec<String> {
    crate::journeys::models(db, project)
        .filter(|page| page.component.is_some())
        .map(|page| page.name.clone())
        .collect()
}
