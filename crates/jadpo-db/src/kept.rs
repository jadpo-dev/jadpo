//! A project kept in one database while its files change
//! (docs/compiler-runtime.md §2.4).
//!
//! [`Loaded::catch_up`] is how `jadpo dev` takes a save: it reads the whole
//! project from disk as [`crate::load`] does and makes it a project by the
//! same rules ([`assemble`]), then sets only the inputs that came out
//! different. So the inputs are always the ones a fresh load gives,
//! whatever the watcher saw or missed, and the database keeps every result
//! the change doesn't reach.
//!
//! [`Snapshot`] is a second handle on the database, for a check on another
//! thread: an edit stops it ([`until_edited`]) before the edit is made.

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::path::Path;

use salsa::Setter;

use crate::files::assemble;
use crate::load::{folder_of, load_read, read};
use crate::{Database, File, Layout, Loaded, Project};

/// How many files that left the project are kept: past this it is loaded
/// afresh, which costs one save a whole check. A salsa input is never
/// freed, nor what was worked out from it, so a session that goes on
/// renaming files would otherwise keep every one.
const GONE: usize = 64;

impl Loaded {
    /// Brings the project up to date with the disk: what
    /// [`crate::load`]`(target)` would read now. One found at another
    /// root, or no longer a project, is loaded afresh.
    pub fn catch_up(&mut self, target: &Path) {
        let (root, files) = read(target);
        let assembled = assemble(&files, self.lazily);
        if root != self.root
            || assembled.layout != self.project.layout(&self.db)
            || self.gone.len() > GONE
        {
            *self = load_read(root, &files, Database::default(), self.lazily);
            return;
        }
        // What a query reads past its inputs (where a link leads, which it
        // reports to salsa) is read again though no input changes.
        salsa::Database::synthetic_write(&mut self.db, salsa::Durability::LOW);
        let mut held = std::mem::take(&mut self.gone);
        for file in self
            .project
            .files(&self.db)
            .iter()
            .chain(self.project.lazy(&self.db))
        {
            held.insert(file.path(&self.db).clone(), *file);
        }
        let sources = self.inputs(&mut held, assembled.sources);
        let waiting = self.inputs(&mut held, assembled.lazy);
        self.gone = held;
        let (files, lazy) = crate::lazy::split(&self.db, self.project, sources, waiting);
        self.set_files(files, lazy);
        let (db, project) = (&mut self.db, self.project);
        if &assembled.other_files != project.other_files(db) {
            project.set_other_files(db).to(assembled.other_files);
        }
        if &assembled.identities != project.identities(db) {
            project.set_identities(db).to(assembled.identities);
        }
        if &assembled.records != project.records(db) {
            project.set_records(db).to(assembled.records);
        }
        let folder = folder_of(&self.root);
        if &folder != project.folder(db) {
            project.set_folder(db).to(folder);
        }
        // Git is asked again only when it stands somewhere else, or can't be
        // seen to stand where it did.
        let head = match assembled.layout {
            Layout::Project => crate::load::head(&self.root),
            Layout::Loose => None,
        };
        if head.is_none() || head != self.head {
            let committed =
                assembled.layout == Layout::Project && crate::load::has_a_commit(&self.root);
            if committed != project.committed(db) {
                project.set_committed(db).to(committed);
            }
            self.head = head;
        }
        self.unreadable = assembled.unreadable;
        self.links = assembled.links;
    }

    /// The input of each of `texts`, a path with its text: the one it has
    /// in `held`, taken out, or a new one.
    fn inputs(
        &mut self,
        held: &mut BTreeMap<String, File>,
        texts: Vec<(String, String)>,
    ) -> Vec<File> {
        texts
            .into_iter()
            .map(|(path, text)| match held.remove(&path) {
                Some(file) => {
                    if file.text(&self.db) != &text {
                        file.set_text(&mut self.db).to(text);
                    }
                    file
                }
                None => self.input(path, text),
            })
            .collect()
    }

    /// Sets the files the compiler reads and the ones waiting, where they
    /// changed.
    pub(crate) fn set_files(&mut self, files: Vec<File>, lazy: Vec<File>) {
        if &files != self.project.files(&self.db) {
            self.project.set_files(&mut self.db).to(files);
        }
        if &lazy != self.project.lazy(&self.db) {
            self.project.set_lazy(&mut self.db).to(lazy);
        }
    }

    /// The project as it is now on a handle of its own, for another
    /// thread. While one is held, an edit waits for it to be dropped, so
    /// what runs on it runs under [`until_edited`].
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            db: self.db.clone(),
            project: self.project,
        }
    }

    /// Stops whatever runs on a [`Snapshot`] of the project, and waits
    /// until each is dropped.
    pub fn stop_snapshots(&mut self) {
        salsa::Database::trigger_cancellation(&mut self.db);
    }
}

/// A project's database on a handle of its own ([`Loaded::snapshot`]).
#[derive(Debug)]
pub struct Snapshot {
    pub db: Database,
    pub project: Project,
}

/// What `work`, on a [`Snapshot`], gives; `None` when an edit stopped it.
/// Every result it had finished stays in the database, and one it was part
/// of the way through leaves nothing.
pub fn until_edited<T>(work: impl FnOnce() -> T) -> Option<T> {
    salsa::Cancelled::catch(AssertUnwindSafe(work)).ok()
}

impl Snapshot {
    /// Ends the work here when an edit is waiting, as every query does
    /// when it starts: for long work between queries.
    pub fn stop_if_edited(&self) {
        salsa::Database::unwind_if_revision_cancelled(&self.db);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// However many names files have had, only so many are kept, and the
    /// project is the one on disk before and after it is loaded afresh.
    #[test]
    fn files_that_left_are_kept_only_up_to_a_limit() {
        let root = std::env::temp_dir().join(format!("jadpo-files-left-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("its folder");
        std::fs::write(root.join("app.jadpo"), "application {}\n").expect("written");
        let mut kept = crate::load(&root);
        let mut most = 0;
        for name in 0..GONE + 8 {
            let path = root.join(format!("shared_{name}.jadpo"));
            std::fs::write(&path, format!("type Shared{name} = Int {{}}\n")).expect("written");
            kept.catch_up(&root);
            assert_eq!(kept.project.files(&kept.db).len(), 2, "with {name}");
            std::fs::remove_file(&path).expect("removed");
            kept.catch_up(&root);
            assert_eq!(kept.project.files(&kept.db).len(), 1, "without {name}");
            most = most.max(kept.gone.len());
        }
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!((most, kept.gone.len()), (GONE + 1, 7));
    }
}
