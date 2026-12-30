//! Calls that go round, summed up the same from any of them.
//!
//! A cycle of summaries is solved from whichever of them is asked for
//! first ([`super::flow_summary`]), which in a database kept across edits
//! is whichever an edit reached. Everything that flows round is found from
//! any of them, but not in one order, nor cut at [`super::DEPTH`] in all of
//! them alike, and a problem names the first source it finds. So the
//! summary of each callable in a cycle is put in one form
//! ([`Summary::settled`]), which only what it holds decides.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::{Db, Project};
use jadpo_graph::{Key, Kind};
use jadpo_std::batch::BatchOp;

use super::{Prov, Summary};
use crate::types::{Callable, Fact, body_facts, callables_of};

/// The callables whose calls come back to them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Round {
    keys: BTreeSet<Key>,
    /// Whether what decides a batch's failures is among them
    /// ([`super::batch_failures`]): an action a batch runs, or one it
    /// calls, reads a batch's status.
    pub(super) batches: bool,
}

/// `summary`, `callable`'s, in the one form it has when `callable` is in a
/// cycle.
pub(super) fn settle<'db>(
    db: &'db dyn Db,
    project: Project,
    callable: Callable<'db>,
    summary: Summary,
) -> Summary {
    let key = &body_facts(db, project, callable).key;
    if (key.as_ref()).is_some_and(|key| round(db, project).keys.contains(key)) {
        return summary.settled();
    }
    summary
}

/// Every callable in a cycle of calls, or between two.
#[salsa::tracked(returns(ref))]
pub(super) fn round(db: &dyn Db, project: Project) -> Round {
    // By callable, what it follows; `None` is every batch's failures.
    let mut calls: BTreeMap<Option<&Key>, BTreeSet<Option<&Key>>> = BTreeMap::new();
    for &file in project.files(db) {
        for callable in callables_of(db, file) {
            let facts = body_facts(db, project, callable);
            let Some(key) = facts.key_of(&[Kind::Action, Kind::Function]) else {
                continue;
            };
            let mut follows = BTreeSet::new();
            for fact in &facts.facts {
                match fact {
                    Fact::Action(to) | Fact::Function(to) | Fact::Later(Some(to)) => {
                        follows.insert(Some(to));
                    }
                    Fact::Batch(batch) => {
                        follows.extend(batch.each.iter().chain(&batch.finished).map(Some));
                        calls.entry(None).or_default().insert(Some(key));
                    }
                    Fact::Runs(BatchOp::Status) => {
                        follows.insert(None);
                    }
                    _ => {}
                }
            }
            if !follows.is_empty() {
                calls.entry(Some(key)).or_default().append(&mut follows);
            }
        }
    }
    // What follows nothing left, or nothing left follows, is in no cycle.
    loop {
        let left = calls.len();
        let followed: BTreeSet<Option<&Key>> = calls.values().flatten().copied().collect();
        calls.retain(|key, _| followed.contains(key));
        let following: BTreeSet<Option<&Key>> = calls.keys().copied().collect();
        calls.retain(|_, to| {
            to.retain(|key| following.contains(key));
            !to.is_empty()
        });
        if calls.len() == left {
            break;
        }
    }
    Round {
        batches: calls.contains_key(&None),
        keys: calls.into_keys().flatten().cloned().collect(),
    }
}

/// `list` in one order, whatever order it was found in.
pub(super) fn in_order<T: std::fmt::Debug>(list: &mut [T]) {
    list.sort_by_cached_key(|item| format!("{item:?}"));
}

impl Prov {
    fn settled(mut self) -> Prov {
        in_order(&mut self.whole);
        self.fields = (self.fields.into_iter())
            .map(|(name, prov)| (name, prov.settled()))
            .collect();
        self
    }
}

impl Summary {
    /// In the one form a callable in a cycle has: cut at
    /// [`super::DEPTH`], each event's payloads together, and in one order.
    pub(super) fn settled(self) -> Summary {
        let mut out = self.widened();
        out.returns = out.returns.settled();
        let mut emits: BTreeMap<Key, Prov> = BTreeMap::new();
        for (event, prov) in out.emits {
            emits.entry(event).or_default().union(&prov);
        }
        out.emits = (emits.into_iter())
            .map(|(event, prov)| (event, prov.settled()))
            .collect();
        in_order(&mut out.stores);
        in_order(&mut out.lookups);
        in_order(&mut out.fails);
        in_order(&mut out.batches);
        out
    }
}

#[cfg(test)]
mod tests {
    use jadpo_db::FileSet;

    use super::super::{flow_summary, model_summary};
    use super::*;

    /// Three functions that call each other, each showing the fields it is
    /// given in an order of its own, in three files.
    const FILES: &[(&str, &str)] = &[
        (
            "types.jadpo",
            "type Amount = Int {\n    min: 0\n}\n\ntype Swap = Bool {}\n\ntype Pair = Object {\n    left: Amount\n    right: Amount\n}\n",
        ),
        (
            "a.jadpo",
            "function one(first: Amount, second: Amount, swap: Swap) -> Pair {\n    if (swap) {\n        return two(second, first, swap)\n    }\n    return Pair {\n        left: first\n        right: 0\n    }\n}\n",
        ),
        (
            "b.jadpo",
            "function two(first: Amount, second: Amount, swap: Swap) -> Pair {\n    if (swap) {\n        return three(first, second, swap)\n    }\n    return Pair {\n        left: 0\n        right: second\n    }\n}\n",
        ),
        (
            "c.jadpo",
            "function three(first: Amount, second: Amount, swap: Swap) -> Pair {\n    if (swap) {\n        return one(first, second, swap)\n    }\n    return Pair {\n        left: second\n        right: first\n    }\n}\n",
        ),
    ];

    /// Every function's summaries, the cycle solved from the one at
    /// `first`.
    fn solved_from(first: usize) -> Vec<String> {
        let loaded = loaded();
        assert_eq!(body_problems(&loaded.db, loaded.project), 0);
        solve(&loaded.db, loaded.project, first)
    }

    fn loaded() -> jadpo_db::Loaded {
        let files = FileSet::of(FILES.iter().copied());
        jadpo_db::load_files("/project".into(), &files)
    }

    fn solve(db: &dyn Db, project: Project, first: usize) -> Vec<String> {
        let callables: Vec<_> = (project.files(db).iter())
            .flat_map(|&file| callables_of(db, file))
            .collect();
        assert_eq!(callables.len(), 3);
        let start = callables[first];
        flow_summary(db, project, start);
        model_summary(db, project, start);
        callables
            .iter()
            .map(|&callable| {
                let flow = flow_summary(db, project, callable);
                let model = model_summary(db, project, callable);
                format!("{flow:?}\n{model:?}")
            })
            .collect()
    }

    /// The bodies type-check, before anything here solves a cycle.
    fn body_problems(db: &dyn Db, project: Project) -> usize {
        (project.files(db).iter())
            .flat_map(|&file| callables_of(db, file))
            .map(|callable| {
                crate::types::typed_body(db, project, callable)
                    .problems
                    .len()
            })
            .sum()
    }

    #[test]
    fn a_cycles_summaries_are_the_same_from_any_of_its_functions() {
        let from_first = solved_from(0);
        assert!(from_first[0].contains("Param"), "{}", from_first[0]);
        for first in 1..3 {
            assert_eq!(solved_from(first), from_first, "solved from {first}");
        }
    }
    /// The editor's answers and its check share one database, on a thread
    /// each (docs/compiler-runtime.md §2.4), and may enter the cycle
    /// together from different functions: they agree, and none waits for
    /// another for ever.
    #[test]
    fn threads_that_enter_a_cycle_together_find_what_one_does() {
        let alone = solved_from(0);
        let (done, ended) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for round in 0..300 {
                let loaded = loaded();
                let together = std::sync::Barrier::new(3);
                let found: Vec<Vec<String>> = std::thread::scope(|scope| {
                    let threads: Vec<_> = (0..3)
                        .map(|first| {
                            let snapshot = loaded.snapshot();
                            let together = &together;
                            scope.spawn(move || {
                                together.wait();
                                solve(&snapshot.db, snapshot.project, first)
                            })
                        })
                        .collect();
                    (threads.into_iter())
                        .map(|thread| thread.join().expect("no panic"))
                        .collect()
                });
                if done.send((round, found)).is_err() {
                    return;
                }
            }
        });
        for _ in 0..300 {
            let (round, found) = ended
                .recv_timeout(std::time::Duration::from_secs(60))
                .expect("the threads end");
            for found in found {
                assert_eq!(found, alone, "round {round}");
            }
        }
    }
}
