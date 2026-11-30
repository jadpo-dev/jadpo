//! The graph of a change (area 17, "The web view"; chunk U1): the nodes
//! the report touches, with what surrounds them, read from both sides'
//! manifests. The core is each declaration the change added, changed or
//! removed, each step of a decision's path and each declaration newly
//! reached with the way there; around it, one step of what reaches or is
//! reached from each core node. The review page draws its flow chart from
//! the core and opens each path onto what surrounds it.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_graph::json::Value;

use super::view::{Node, View};
use super::{Decision, Mark, Reachable, SourceChange};

/// The edges the graph keeps: what runs, calls, reads, writes, includes,
/// emits, hears and uses what.
const KEPT: &[&str] = &[
    "runs",
    "calls",
    "reads",
    "writes",
    "includes",
    "emits",
    "subscribes",
    "uses",
];

/// The kinds of node a reviewer reads a change by; settings, grants,
/// branches and the like are left to the report's other sections.
const SHOWN: &[&str] = &[
    "route",
    "generated_route",
    "schedule",
    "subscriber",
    "action",
    "query",
    "function",
    "fixture",
    "entity",
    "field",
    "type",
    "connection",
    "operation",
    "package",
];

/// The most nodes one core node brings in around it, and in all, so a
/// change to a large app stays a page a browser opens.
const MOST_AROUND: usize = 40;
const MOST_NODES: usize = 600;

/// One node of the graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphNode {
    pub key: String,
    pub kind: String,
    /// As the report names it: `todo.add_todo`, `GET /todos`.
    pub name: String,
    pub file: Option<String>,
    pub lines: Option<(i64, i64)>,
    /// A type's base, `Output` or `Input`.
    pub base: Option<String>,
    /// A field's owner, `entity Todo` or `type todo.TodoView`.
    pub parent: Option<String>,
    /// `added`, `changed`, `removed`, or `reached` for a declaration that
    /// didn't change and is reached from somewhere new.
    pub change: Option<&'static str>,
    /// Where it was on the before side, when its source changed.
    pub was: Option<(String, (i64, i64))>,
    /// Whether it is only there as what surrounds the change.
    pub around: bool,
}

/// One edge: `from` reaches `to` by `kind`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    pub kind: &'static str,
    /// `added` when the change adds it between nodes on both sides,
    /// `removed` when it is gone.
    pub change: Option<&'static str>,
}

/// The graph of a change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeGraph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

fn shown_kind(view: &View<'_>, key: &str) -> bool {
    view.get(key).is_some_and(|node| SHOWN.contains(&node.kind))
}

/// The nodes one step from `key`, by the kept edges both ways.
fn around<'m>(view: &View<'m>, key: &str) -> BTreeSet<&'m str> {
    let mut out = BTreeSet::new();
    let Some(node) = view.get(key) else {
        return out;
    };
    for kind in KEPT {
        out.extend(node.edges(kind));
        out.extend(view.incoming(key, kind));
    }
    out.retain(|near| shown_kind(view, near));
    out
}

/// The graph of the change `was` to `now`, whose report holds `decisions`,
/// `reachable` and `source`.
pub fn graph(
    was: &View<'_>,
    now: &View<'_>,
    decisions: &[Decision],
    reachable: &[Reachable],
    source: &[SourceChange],
) -> ChangeGraph {
    let mut changes: BTreeMap<&str, &'static str> = BTreeMap::new();
    for change in source {
        changes.insert(change.key.as_str(), change.mark.word());
    }
    for reached in reachable {
        changes.entry(reached.id.as_str()).or_insert("reached");
    }
    let mut core: BTreeSet<&str> = changes.keys().copied().collect();
    let steps = decisions
        .iter()
        .flat_map(|decision| decision.paths.shown.iter())
        .chain(reachable.iter().flat_map(|reached| reached.paths.iter()))
        .flatten();
    for step in steps {
        if let Some(key) = &step.key {
            core.insert(key.as_str());
        }
    }
    core.retain(|key| now.get(key).is_some() || was.get(key).is_some());
    let mut keys: Vec<&str> = core.iter().copied().collect();
    let mut seen: BTreeSet<&str> = core.clone();
    for key in &core {
        let view = if now.get(key).is_some() { now } else { was };
        for near in around(view, key).into_iter().take(MOST_AROUND) {
            if seen.insert(near) {
                keys.push(near);
            }
        }
    }
    keys.truncate(MOST_NODES);
    let kept: BTreeSet<&str> = keys.iter().copied().collect();
    let mut nodes: Vec<GraphNode> = kept
        .iter()
        .filter_map(|key| {
            let node = now.get(key).or_else(|| was.get(key))?;
            Some(graph_node(node, now, was, &changes, core.contains(key)))
        })
        .collect();
    nodes.sort_by(|a, b| a.key.cmp(&b.key));
    let mut edges = Vec::new();
    let mut drawn: BTreeSet<(&str, &str, &str)> = BTreeSet::new();
    for key in &kept {
        for (view, other, here_now) in [(now, was, true), (was, now, false)] {
            let Some(node) = view.get(key) else { continue };
            for kind in KEPT {
                for to in node.edges(kind) {
                    if !kept.contains(to) || !drawn.insert((key, to, kind)) {
                        continue;
                    }
                    let there = other
                        .get(key)
                        .is_some_and(|node| node.edges(kind).contains(&to));
                    let change = if here_now {
                        (other.get(key).is_some() && !there).then_some("added")
                    } else {
                        (!there).then_some("removed")
                    };
                    edges.push(GraphEdge {
                        from: key.to_string(),
                        to: to.to_string(),
                        kind,
                        change,
                    });
                }
            }
        }
    }
    edges.sort_by(|a, b| (&a.from, &a.to, a.kind).cmp(&(&b.from, &b.to, b.kind)));
    ChangeGraph { nodes, edges }
}

fn graph_node(
    node: &Node<'_>,
    now: &View<'_>,
    was: &View<'_>,
    changes: &BTreeMap<&str, &'static str>,
    core: bool,
) -> GraphNode {
    let change = changes
        .get(node.id)
        .copied()
        .or_else(|| now.get(node.id).is_none().then_some(Mark::Removed.word()));
    let old = was.get(node.id).filter(|old| {
        now.get(node.id)
            .is_some_and(|new| old.digest() != new.digest())
    });
    GraphNode {
        key: node.id.to_string(),
        kind: node.kind.to_string(),
        name: node.shown(),
        file: node.file().map(str::to_string),
        lines: node.lines(),
        base: node.text("base").map(str::to_string),
        parent: node.text("parent").map(str::to_string),
        change,
        was: old.and_then(|old| Some((old.file()?.to_string(), old.lines()?))),
        around: !core,
    }
}

impl ChangeGraph {
    pub fn json(&self) -> Value {
        let mut out = Value::object();
        out.set(
            "nodes",
            self.nodes
                .iter()
                .map(|node| {
                    let mut entry = Value::object();
                    entry.set("key", node.key.as_str());
                    entry.set("kind", node.kind.as_str());
                    entry.set("name", node.name.as_str());
                    entry.set_some("file", node.file.as_deref());
                    if let Some((first, last)) = node.lines {
                        entry.set("lines", vec![Value::from(first), Value::from(last)]);
                    }
                    entry.set_some("base", node.base.as_deref());
                    entry.set_some("parent", node.parent.as_deref());
                    entry.set_some("change", node.change);
                    if let Some((file, (first, last))) = &node.was {
                        let mut was = Value::object();
                        was.set("file", file.as_str());
                        was.set("lines", vec![Value::from(*first), Value::from(*last)]);
                        entry.set("was", was);
                    }
                    if node.around {
                        entry.set("around", true);
                    }
                    entry
                })
                .collect::<Vec<_>>(),
        );
        out.set(
            "edges",
            self.edges
                .iter()
                .map(|edge| {
                    let mut entry = Value::object();
                    entry.set("from", edge.from.as_str());
                    entry.set("to", edge.to.as_str());
                    entry.set("kind", edge.kind);
                    entry.set_some("change", edge.change);
                    entry
                })
                .collect::<Vec<_>>(),
        );
        out
    }
}
