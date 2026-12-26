//! Running an action later (area 12, "Running an action later"; chunk
//! SC1): which actions ask for a later run, which actions run later, and
//! `policy.system_grant_missing` for an action that runs later and reaches
//! what the system isn't let in to.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::{Db, File, Project};
use jadpo_diag::{Diagnostic, Span};
use jadpo_graph::body::{Callee, Expr, Node};
use jadpo_graph::{Key, Kind};

use crate::types::{Fact, body_facts, callables_of, typed_body};

/// Each action in `file` whose own body asks for a later run, or withdraws
/// one, by name, and the actions it calls.
#[salsa::tracked(returns(ref))]
pub(crate) fn laters_in(
    db: &dyn Db,
    project: Project,
    file: File,
) -> BTreeMap<String, (bool, BTreeSet<String>)> {
    let mut out: BTreeMap<String, (bool, BTreeSet<String>)> = BTreeMap::new();
    for callable in callables_of(db, file) {
        let facts = body_facts(db, project, callable);
        let Some(key) = facts.key_of(&[Kind::Action]) else {
            continue;
        };
        let entry = out.entry(key.name().to_string()).or_default();
        for fact in &facts.facts {
            match fact {
                Fact::Later(_) => entry.0 = true,
                Fact::Action(callee) => {
                    entry.1.insert(callee.name().to_string());
                }
                _ => {}
            }
        }
    }
    out
}

/// The actions that ask for a later run or withdraw one, themselves or
/// through an action they call, by name: each keeps it with its writes,
/// in the store its events are kept in.
#[salsa::tracked(returns(ref))]
pub fn calling(db: &dyn Db, project: Project) -> BTreeSet<String> {
    let mut own: BTreeMap<String, (bool, BTreeSet<String>)> = BTreeMap::new();
    for &file in project.files(db) {
        for (name, (asks, calls)) in laters_in(db, project, file) {
            let entry = own.entry(name.clone()).or_default();
            entry.0 |= *asks;
            entry.1.extend(calls.iter().cloned());
        }
    }
    let mut out = BTreeSet::new();
    for name in own.keys() {
        let mut seen = BTreeSet::from([name.clone()]);
        let mut queue = vec![name.clone()];
        while let Some(current) = queue.pop() {
            let Some((asks, calls)) = own.get(&current) else {
                continue;
            };
            if *asks {
                out.insert(name.clone());
                break;
            }
            for callee in calls {
                if seen.insert(callee.clone()) {
                    queue.push(callee.clone());
                }
            }
        }
    }
    out
}

/// Every action a `later.run` runs, by key.
#[salsa::tracked(returns(ref))]
pub fn targets(db: &dyn Db, project: Project) -> BTreeSet<Key> {
    let mut out = BTreeSet::new();
    for &file in project.files(db) {
        for callable in callables_of(db, file) {
            for fact in &body_facts(db, project, callable).facts {
                if let Fact::Later(Some(action)) = fact {
                    out.insert(action.clone());
                }
            }
        }
    }
    out
}

/// The event key a later run of the action whose key is `action` is kept
/// under, which its subscriber hears: `later home.end_boost`.
pub fn event(action: &Key) -> String {
    format!("{}{}", jadpo_std::subscriber::LATER_PREFIX, action.name())
}

/// `policy.system_grant_missing` for each later run an action in `file`
/// asks for whose action reaches what a list doesn't let the system in to
/// (area 9), at the `later.run` call.
#[salsa::tracked(returns(ref))]
pub fn later_grant_problems(db: &dyn Db, project: Project, file: File) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let callables = callables_of(db, file);
    if callables.is_empty() || !crate::policy::policy_clean(db, project) {
        return out;
    }
    let path = file.path(db);
    for callable in callables {
        let checked = typed_body(db, project, callable);
        if checked.key.as_ref().and_then(Key::kind) != Some(Kind::Action) {
            continue;
        }
        for site in &checked.body.sites {
            let Node::Expr(Expr::Call {
                callee:
                    Callee::Later {
                        action: Some(action),
                        ..
                    },
                ..
            }) = &site.node
            else {
                continue;
            };
            let name = action.name();
            if let Some(found) = crate::policy::reach::system_refused(db, project, name) {
                let span = Span::new(path, site.start, site.end);
                out.push(crate::events::system_refused(
                    "later run",
                    name,
                    &span,
                    &found,
                ));
            }
        }
    }
    out
}
