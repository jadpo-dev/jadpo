//! Actions on D1 (area 5, "Actions on D1"; chunk Q20b). D1 has no
//! interactive transaction, so an action writing a D1 store runs its reads
//! first and sends all its writes at its end, as one batch that
//! commits whole or not at all. An action whose writes can't all wait
//! until then is `data.batch_write_order`, reported where it goes wrong:
//!
//! - a read after a write, which would read the store before the write
//!   changed it;
//! - a write, or a call of an action that writes, whose input is worked
//!   out from what an earlier write gave back;
//! - a write's refusal, or that of an action it calls, that it catches
//!   with an outcome `match` and carries on from, since the batch can
//!   only roll back whole.
//!
//! The same action on PostgreSQL is accepted, and a fixture, which sets
//! up a test's database, sends each write as it comes. Each body is walked
//! in the order it runs, as [`super::outside`] walks it: every way through
//! an `if` or a `match` on its own and a loop's body twice, so a write in
//! one turn meets a read in the next.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use jadpo_db::{Db, File, Project};
use jadpo_diag::{Diagnostic, rule};
use jadpo_graph::body::{ArmBody, Body, Callee, Expr, LocalId, Node, Pattern, SiteId, Stmt};
use jadpo_graph::{Key, Kind};
use jadpo_std::batch::BatchOp;

use super::outside::{Does, Names, bodies, children, does, outside_calls};

/// Whether a site reads a store itself.
fn reads(node: &Node) -> bool {
    match node {
        Node::Expr(Expr::Call { callee, .. }) => match callee {
            Callee::Query(_) => true,
            Callee::Entity { operation, .. } => {
                operation == "get"
                    || operation == jadpo_std::audit::HISTORY
                    || operation == crate::resolve::EXPORT
                    || jadpo_std::read::lookup_field(operation).is_some()
            }
            Callee::Session(op) | Callee::Webhooks { op, .. } => op.reads_only(),
            Callee::Batch(op) => *op == BatchOp::Status,
            _ => false,
        },
        _ => false,
    }
}

/// Whether each action and fixture reads a store, itself or through an
/// action it calls, by key. A keyed batch start reads the run its key
/// already started, but beside the action's held writes, so it counts as
/// none (chunk Q20e).
#[salsa::tracked(returns(ref))]
fn reading(db: &dyn Db, project: Project) -> BTreeMap<Key, bool> {
    let mut own: BTreeMap<Key, (bool, Vec<Key>)> = BTreeMap::new();
    for &file in project.files(db) {
        for (key, body) in bodies(db, project, file) {
            let mut found = (false, Vec::new());
            // A run's query and the actions it calls run after the action
            // commits, not in it (chunk Q20e).
            let runs = super::facts::runs_own(&body);
            for (at, site) in body.sites.iter().enumerate() {
                if runs.contains(&SiteId(at as u32)) {
                    continue;
                }
                found.0 |= reads(&site.node);
                if let Does::Joins(callee) = does(&site.node)
                    && !found.1.contains(callee)
                {
                    found.1.push(callee.clone());
                }
            }
            own.entry(key).or_insert(found);
        }
    }
    own.keys()
        .map(|start| {
            let mut seen = BTreeSet::new();
            let mut queue = VecDeque::from([start]);
            let mut any = false;
            while let Some(key) = queue.pop_front() {
                if !seen.insert(key) {
                    continue;
                }
                if let Some((reads, callees)) = own.get(key) {
                    any |= *reads;
                    queue.extend(callees.iter());
                }
            }
            (start.clone(), any)
        })
        .collect()
}

/// The actions that write a store on D1, itself or through an action it
/// calls, by name.
fn on_d1(db: &dyn Db, project: Project) -> BTreeSet<String> {
    let connections = crate::data::connections(db, project);
    super::written_stores(db, project)
        .iter()
        .filter(|(_, stores)| {
            stores
                .keys()
                .any(|store| connections.kind(store) == Some(crate::data::ConnectionKind::D1))
        })
        .map(|(name, _)| name.clone())
        .collect()
}

/// What went wrong, at which site, with the write it follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Wrong {
    ReadsAfter,
    Uses,
    CarriesOn,
}

/// One way through a body: whether it is still running, the writes made
/// along it, and the locals holding what one gave back, each with it.
#[derive(Clone, Debug, Default)]
struct Way {
    live: bool,
    written: BTreeSet<SiteId>,
    holds: BTreeMap<LocalId, SiteId>,
}

impl Way {
    fn start() -> Way {
        Way {
            live: true,
            ..Way::default()
        }
    }

    fn join(mut self, other: Way) -> Way {
        match (self.live, other.live) {
            (false, _) => other,
            (_, false) => self,
            _ => {
                self.written.extend(other.written);
                for (local, write) in other.holds {
                    self.holds.entry(local).or_insert(write);
                }
                self
            }
        }
    }
}

struct Walk<'a> {
    body: &'a Body,
    writes: &'a dyn Fn(&Key) -> bool,
    reads: &'a dyn Fn(&Key) -> bool,
    /// Each site that goes wrong, how, and the write it follows.
    found: BTreeMap<SiteId, (Wrong, SiteId)>,
}

impl Walk<'_> {
    /// Whether the site writes, itself or through the action it calls.
    fn writes(&self, node: &Node) -> bool {
        match does(node) {
            Does::Writes | Does::Attaches => true,
            Does::Joins(callee) => (self.writes)(callee),
            _ => false,
        }
    }

    fn reads(&self, node: &Node) -> bool {
        reads(node) || matches!(does(node), Does::Joins(callee) if (self.reads)(callee))
    }

    /// The write the value at `id` was worked out from, if any: a write
    /// inside it, or a local holding what one gave back.
    fn worked_out_from(&self, id: SiteId, way: &Way) -> Option<SiteId> {
        let mut queue = vec![id];
        let mut seen = BTreeSet::new();
        while let Some(at) = queue.pop() {
            if !seen.insert(at) {
                continue;
            }
            let node = &self.body.site(at).node;
            if self.writes(node) {
                return Some(at);
            }
            if let Node::Expr(Expr::Local(local)) = node
                && let Some(write) = way.holds.get(local)
            {
                return Some(*write);
            }
            queue.extend(children(node));
        }
        None
    }

    fn block(&mut self, block: &[SiteId], mut way: Way) -> Way {
        for &id in block {
            if !way.live {
                break;
            }
            way = self.site(id, way);
        }
        way
    }

    fn all(&mut self, sites: impl IntoIterator<Item = SiteId>, mut way: Way) -> Way {
        for id in sites {
            way = self.site(id, way);
        }
        way
    }

    fn wrong(&mut self, at: SiteId, how: Wrong, write: SiteId) {
        self.found.entry(at).or_insert((how, write));
    }

    fn site(&mut self, id: SiteId, way: Way) -> Way {
        if !way.live {
            return way;
        }
        let body = self.body;
        let node = &body.site(id).node;
        match node {
            Node::Stmt(Stmt::Return { value }) => {
                self.all(*value, way);
                Way {
                    live: false,
                    ..Way::default()
                }
            }
            Node::Stmt(Stmt::Var { local, value } | Stmt::Assign { local, value }) => {
                let mut way = self.all(*value, way);
                if let (Some(local), Some(value)) = (local, value) {
                    match self.worked_out_from(*value, &way) {
                        Some(write) => {
                            way.holds.insert(*local, write);
                        }
                        None => {
                            way.holds.remove(local);
                        }
                    }
                }
                way
            }
            Node::Stmt(Stmt::If {
                arms, otherwise, ..
            }) => {
                let mut way = way;
                let mut out = Way::default();
                for arm in arms {
                    way = self.all(arm.condition, way);
                    out = out.join(self.block(&arm.then, way.clone()));
                }
                out.join(self.block(otherwise, way))
            }
            Node::Stmt(Stmt::For { item, list, body }) => {
                let mut entry = self.all(*list, way);
                if let (Some(item), Some(list)) = (item, list)
                    && let Some(write) = self.worked_out_from(*list, &entry)
                {
                    entry.holds.insert(*item, write);
                }
                let once = self.block(body, entry.clone());
                let twice = self.block(body, entry.clone().join(once));
                entry.join(twice)
            }
            Node::Expr(Expr::Match {
                subject,
                arms,
                outcome,
            }) if !arms.is_empty() => {
                let way = self.all(*subject, way);
                let from = subject.and_then(|subject| self.worked_out_from(subject, &way));
                // An outcome `match` on a call that writes, one of whose
                // failure arms carries on.
                if *outcome
                    && let Some(subject) = subject
                    && self.writes(&body.site(*subject).node)
                    && arms.iter().any(|arm| {
                        matches!(arm.pattern, Pattern::Failure(_) | Pattern::Wildcard)
                            && self.carries_on(&arm.body)
                    })
                {
                    self.wrong(*subject, Wrong::CarriesOn, *subject);
                }
                let mut out = Way::default();
                for arm in arms {
                    let mut inner = way.clone();
                    if let (Some(binding), Some(write)) = (arm.binding, from) {
                        inner.holds.insert(binding, write);
                    }
                    out = out.join(match &arm.body {
                        ArmBody::Value(site) => self.site(*site, inner),
                        ArmBody::Block(block) => self.block(block, inner),
                        ArmBody::Empty => inner,
                    });
                }
                out
            }
            Node::Expr(Expr::Reject { .. } | Expr::Propagate { .. }) => {
                self.all(children(node), way);
                Way::default()
            }
            _ => {
                let kids = children(node);
                let mut way = self.all(kids.iter().copied(), way);
                if self.reads(node)
                    && let Some(write) = way.written.iter().next()
                {
                    self.wrong(id, Wrong::ReadsAfter, *write);
                }
                if self.writes(node) {
                    if let Some(write) =
                        kids.iter().find_map(|kid| self.worked_out_from(*kid, &way))
                    {
                        self.wrong(id, Wrong::Uses, write);
                    }
                    way.written.insert(id);
                }
                way
            }
        }
    }

    /// Whether a failure arm carries on: anything but a `reject` or a
    /// `propagate` as its last word.
    fn carries_on(&self, arm: &ArmBody) -> bool {
        let last = match arm {
            ArmBody::Value(site) => Some(*site),
            ArmBody::Block(block) => block.last().copied(),
            ArmBody::Empty => None,
        };
        let ends = |site: SiteId| match &self.body.site(site).node {
            Node::Expr(Expr::Reject { .. } | Expr::Propagate { .. }) => true,
            Node::Stmt(Stmt::Expr { value: Some(value) }) => matches!(
                &self.body.site(*value).node,
                Node::Expr(Expr::Reject { .. } | Expr::Propagate { .. })
            ),
            _ => false,
        };
        !last.is_some_and(ends)
    }
}

/// Each action in `file` writing a store on D1 whose writes can't all wait
/// until its end, one error where it goes wrong.
#[salsa::tracked(returns(ref))]
pub fn d1_order_problems(db: &dyn Db, project: Project, file: File) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let on_d1 = on_d1(db, project);
    if on_d1.is_empty() {
        return out;
    }
    let found = bodies(db, project, file);
    if !found
        .iter()
        .any(|(key, _)| key.kind() == Some(Kind::Action) && on_d1.contains(key.name()))
    {
        return out;
    }
    let outside = outside_calls(db, project);
    let reading = reading(db, project);
    let Some(names) = Names::of(db, file) else {
        return out;
    };
    let writes = |key: &Key| outside.get(key).is_some_and(|o| o.writes.is_some());
    let reads = |key: &Key| reading.get(key).copied().unwrap_or(false);
    for (key, body) in found {
        if key.kind() != Some(Kind::Action) || !on_d1.contains(key.name()) {
            continue;
        }
        let mut walk = Walk {
            body: &body,
            writes: &writes,
            reads: &reads,
            found: BTreeMap::new(),
        };
        walk.block(&body.block, Way::start());
        let mut found: Vec<(SiteId, Wrong, SiteId)> = walk
            .found
            .iter()
            .map(|(at, (how, write))| (*at, *how, *write))
            .collect();
        found.sort_by_key(|(at, _, _)| (body.site(*at).start, at.0));
        for (at, how, write) in found {
            out.push(problem(&names, &body, key.name(), at, how, write));
        }
    }
    out
}

const REASON: &str = "D1 has no transaction an action can hold open, so an action on it sends all its writes at its end, after its reads";

fn problem(
    names: &Names<'_>,
    body: &Body,
    action: &str,
    at: SiteId,
    how: Wrong,
    write: SiteId,
) -> Diagnostic {
    let here = names.name(body, at);
    let written = names.name(body, write);
    match how {
        Wrong::ReadsAfter => Diagnostic::new(
            &rule::DATA_BATCH_WRITE_ORDER,
            format!("`{here}` reads after `{written}` writes, in an action on D1"),
        )
        .at(names.span(body, at), "reads here")
        .also(names.span(body, write), "the write it follows")
        .reason(format!(
            "{REASON}: `{here}` would read the store before `{written}` changed it."
        ))
        .next(format!("Move `{here}` before `{written}`")),
        Wrong::Uses => Diagnostic::new(
            &rule::DATA_BATCH_WRITE_ORDER,
            format!("`{here}` uses what `{written}` writes, in an action on D1"),
        )
        .at(names.span(body, at), "uses the earlier write")
        .also(names.span(body, write), "the write it uses")
        .reason(format!(
            "{REASON}, each worked out from what it read: `{here}` needs what `{written}` gives back."
        ))
        .next(format!(
            "Work out `{here}` from what `{action}` read, or move it to an action of its own"
        )),
        Wrong::CarriesOn => Diagnostic::new(
            &rule::DATA_BATCH_WRITE_ORDER,
            format!("`{action}` carries on after `{here}` is refused, in an action on D1"),
        )
        .at(names.span(body, at), "its refusal is caught here")
        .reason(format!(
            "{REASON}, as one batch that commits whole or not at all: nothing of `{action}` can be kept once `{here}` is refused."
        ))
        .next(format!(
            "Pass the failure on with `attempt {here}`, or `reject` in each of its failure arms"
        )),
    }
}
