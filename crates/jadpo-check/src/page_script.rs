//! Which pages have something for Jadpo's script to do (area 22, "Pages with
//! a script"; chunk PG8).

use jadpo_db::{Db, Project};

/// The journeys whose pages need the script, by name. This is where a
/// feature that needs it says so: it alone decides which pages are sent the
/// script, whether a deployable holds it, and whether the app is asked for
/// its words. No feature needs it yet.
pub fn journeys(_db: &dyn Db, _project: Project) -> Vec<String> {
    Vec::new()
}
