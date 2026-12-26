//! The callables a plan numbers, as the project declares them: each
//! callable with a body in its files and each email template's, with the
//! text of every file they are in and what each test gives itself.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use jadpo_check::types::{callables_of, typed_body};
use jadpo_db::{Db, Project};
use jadpo_graph::body::Body;
use jadpo_graph::{Key, Kind};

use crate::{deployable, emails, flags};

/// A callable found: its key, its kind, its file and its typed body.
pub(crate) type Found = (Key, Kind, String, Arc<Body>);

/// What the project declares, before a deployable prunes it.
pub(crate) struct Declared {
    /// Each file's text, by its path.
    pub(crate) files: BTreeMap<String, String>,
    /// Every callable, in key order, a key declared twice kept once.
    pub(crate) found: Vec<Found>,
    /// What each test's `config:` changes, by the test's key.
    pub(crate) overrides: HashMap<Key, Vec<(String, String)>>,
    /// Where each test's `clock:` starts its clock.
    pub(crate) clocks: HashMap<Key, i64>,
    /// What each test's `flags:` gives, by the test's key.
    pub(crate) test_flags: HashMap<Key, Vec<(u32, u32)>>,
}

/// Every callable `project` declares.
pub(crate) fn declared(db: &dyn Db, project: Project) -> Declared {
    let mut files = BTreeMap::new();
    let mut found: Vec<Found> = Vec::new();
    let mut overrides: HashMap<Key, Vec<(String, String)>> = HashMap::new();
    let mut clocks: HashMap<Key, i64> = HashMap::new();
    let mut test_flags: HashMap<Key, Vec<(u32, u32)>> = HashMap::new();
    for &file in project.files(db) {
        let path = file.path(db).clone();
        files.insert(path.clone(), file.text(db).clone());
        for callable in callables_of(db, file) {
            let checked = typed_body(db, project, callable);
            let Some(key) = checked.key.clone() else {
                continue;
            };
            let Some(kind) = key.kind() else { continue };
            if kind == Kind::Test {
                let given = jadpo_check::config::test_settings(db, project, callable);
                if !given.overrides.is_empty() {
                    overrides.insert(key.clone(), given.overrides.clone());
                }
                if let Some(start) = given.clock {
                    clocks.insert(key.clone(), start);
                }
                let given_flags: Vec<(u32, u32)> = given
                    .flags
                    .iter()
                    .filter_map(|(name, at)| Some((flags::number(db, project, name)?, *at)))
                    .collect();
                if !given_flags.is_empty() {
                    test_flags.insert(key.clone(), given_flags);
                }
            }
            found.push((key, kind, path.clone(), Arc::clone(&checked.body)));
        }
    }
    // Each email template's callable (area 16; chunk 7.3), whose text
    // its reports quote.
    for (path, key) in emails::template_keys(db, project) {
        let checked = jadpo_check::types::template_body(
            db,
            project,
            jadpo_check::lookups::Name::new(db, path.clone()),
        );
        if let Some(text) = project
            .records(db)
            .iter()
            .find(|record| record.path == path)
            .and_then(|record| record.text.as_ref().ok())
        {
            files.insert(path.clone(), text.clone());
        }
        found.push((key, Kind::Function, path, Arc::clone(&checked.body)));
    }
    // Numbered in key order, so the same project always numbers its
    // callables the same way; a key declared twice is an error the
    // checker reports, and the first is kept.
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found.dedup_by(|a, b| a.0 == b.0);
    Declared {
        files,
        found,
        overrides,
        clocks,
        test_flags,
    }
}

/// Keeps of `found` only the callables a deployable reaches (chunk
/// 8.1o3), answering every key there was, so a kept part naming one of
/// the rest is noted; with no pruning, keeps all and answers none.
pub(crate) fn prune(
    found: &mut Vec<Found>,
    pruning: Option<&deployable::Pruning<'_>>,
) -> HashSet<Key> {
    match pruning {
        Some(pruning) => {
            let every = found.iter().map(|(key, ..)| key.clone()).collect();
            found.retain(|(key, ..)| pruning.keep.callables.contains(key));
            every
        }
        None => HashSet::new(),
    }
}
