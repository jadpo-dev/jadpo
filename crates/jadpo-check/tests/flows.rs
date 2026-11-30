//! The control flow a request's path is drawn against (area 16, "Path
//! IDs"; chunk E1): every way through a body, walked from the typed body
//! and its numbering by trying each choice, is drawn back from its number
//! alone by the body's flow, taking the same branches in the same order;
//! and the flow reads back from the JSON the manifest protocol carries.

use crate::support;

use jadpo_check::types::{callables_of, typed_body};
use jadpo_db::{Database, Layout};
use jadpo_graph::body::{ArmBody, Body, Expr, Node, SiteId, Stmt};
use jadpo_graph::flow::{self, Drawn, Flow, Flows};
use jadpo_graph::paths::{self, Edge, Paths};
use jadpo_std::path_ids::{Frame, Own, Stop, Turns};

const TYPES: &str =
    "type Count = Int {}\n\ntype Shade = Enum {\n    red\n    green\n    blue\n}\n\n";

/// The typed body of the first callable in `source`, after the types
/// above.
fn body(source: &str) -> Body {
    let db = Database::default();
    let text = format!("{TYPES}{source}");
    let project = support::project(&db, Layout::Loose, &[("main.jadpo", text.as_str())]);
    let problems: Vec<String> = jadpo_check::check(&db, project)
        .iter()
        .map(|d| format!("{}: {}", d.rule.id, d.message))
        .collect();
    assert!(problems.is_empty(), "{problems:?}");
    let file = project.files(&db)[0];
    let callable = callables_of(&db, file)
        .into_iter()
        .next()
        .expect("a callable");
    Body::clone(&typed_body(&db, project, callable).body)
}

/// One way through region 0: the sum it ends with and each branch it took,
/// in order.
#[derive(Clone, Debug)]
struct Way {
    sum: u64,
    branches: Vec<u32>,
}

/// Every way through `stmts` from `way`, as the executors take them, by
/// trying each choice: an `if`'s conditions in order, a `match` arm, a
/// `for` as one step left through a `return` inside it when one can.
fn walk(body: &Body, numbered: &Paths, stmts: &[SiteId], way: Way, out: &mut Vec<(Way, bool)>) {
    let Some((&first, rest)) = stmts.split_first() else {
        out.push((way, false));
        return;
    };
    let add = |way: &Way, edge: Option<Edge>, branch: u32| Way {
        sum: way.sum + edge.map_or(0, |edge| edge.increment),
        branches: {
            let mut branches = way.branches.clone();
            branches.push(branch);
            branches
        },
    };
    let on = |way: Way, out: &mut Vec<(Way, bool)>| walk(body, numbered, rest, way, out);
    let mut blocks: Vec<(Way, &[SiteId])> = Vec::new();
    match &body.site(first).node {
        Node::Stmt(Stmt::Return { .. }) => {
            out.push((way, true));
            return;
        }
        Node::Stmt(Stmt::If {
            arms,
            otherwise,
            otherwise_branch,
        }) => {
            for arm in arms {
                blocks.push((
                    add(&way, numbered.branch(arm.branch), arm.branch.0),
                    arm.then.as_slice(),
                ));
            }
            blocks.push((
                add(&way, numbered.branch(*otherwise_branch), otherwise_branch.0),
                otherwise.as_slice(),
            ));
        }
        Node::Stmt(
            Stmt::Var {
                value: Some(value), ..
            }
            | Stmt::Expr { value: Some(value) },
        ) if matches!(body.site(*value).node, Node::Expr(Expr::Match { .. })) => {
            let Node::Expr(Expr::Match { arms, .. }) = &body.site(*value).node else {
                unreachable!()
            };
            for arm in arms {
                let taken = add(&way, numbered.branch(arm.branch), arm.branch.0);
                match &arm.body {
                    ArmBody::Block(block) => blocks.push((taken, block.as_slice())),
                    _ => blocks.push((taken, &[])),
                }
            }
        }
        Node::Stmt(Stmt::For { .. }) => {
            if let Some(edge) = returns_out(body, numbered, first) {
                out.push((
                    Way {
                        sum: way.sum + edge.increment,
                        branches: way.branches.clone(),
                    },
                    true,
                ));
            }
            on(way, out);
            return;
        }
        _ => {
            on(way, out);
            return;
        }
    }
    for (taken, block) in blocks {
        let mut ends = Vec::new();
        walk(body, numbered, block, taken, &mut ends);
        for (way, returned) in ends {
            if returned {
                out.push((way, true));
            } else {
                on(way, out);
            }
        }
    }
}

/// What leaving the body through a `return` inside the `for` at `site`
/// adds to region 0.
fn returns_out(body: &Body, numbered: &Paths, site: SiteId) -> Option<Edge> {
    let held = body.site(site);
    body.sites.iter().enumerate().find_map(|(at, inner)| {
        let at = SiteId(u32::try_from(at).ok()?);
        let inside = inner.start >= held.start && inner.end <= held.end && at != site;
        (inside && matches!(inner.node, Node::Stmt(Stmt::Return { .. })))
            .then(|| {
                numbered
                    .returning(at)
                    .iter()
                    .find(|edge| edge.region == 0)
                    .copied()
            })
            .flatten()
    })
}

struct One(Flow);

impl Flows for One {
    fn flow(&self, callable: &str) -> Option<&Flow> {
        (callable == "function f").then_some(&self.0)
    }
}

/// The branches a drawing took, in order, nested choices in their place.
fn drawn_branches(lines: &[Drawn], out: &mut Vec<u32>) {
    for line in lines {
        match line {
            Drawn::Choice {
                branch: Some(branch),
                ..
            } => out.push(*branch),
            Drawn::Loop { turns, .. } => {
                for (_, lines) in turns {
                    drawn_branches(lines, out);
                }
            }
            _ => {}
        }
    }
}

/// Every way through `source`'s body draws back, from its number, the
/// branches it took; how many ways there are.
fn every_way_draws_back(source: &str) -> usize {
    let body = body(source);
    let numbered = paths::number(&body);
    let flow = flow::flow(&body, &numbered, 7);
    // The flow reads back from the JSON the manifest carries.
    let text = flow.json().to_text();
    let read = Flow::read(&jadpo_graph::json::parse(&text).expect("JSON")).expect("a flow");
    assert_eq!(read, flow);
    let flows = One(read);
    let mut ways = Vec::new();
    walk(
        &body,
        &numbered,
        &body.block,
        Way {
            sum: 0,
            branches: Vec::new(),
        },
        &mut ways,
    );
    for (way, _) in &ways {
        let own = Own {
            stop: Stop::Ran,
            segments: vec![Some(way.sum)],
            turns: flow.shape.turns.iter().map(|_| Turns::Set(0)).collect(),
            ran: flow.shape.calls.iter().map(|_| false).collect(),
        };
        let frame = Frame {
            callable: "function f".to_string(),
            own,
            calls: Vec::new(),
        };
        let drawn = flow::draw(&frame, &flows);
        let mut branches = Vec::new();
        drawn_branches(&drawn.lines, &mut branches);
        assert_eq!(
            branches, way.branches,
            "way {} drew {:#?}",
            way.sum, drawn.lines
        );
    }
    ways.len()
}

#[test]
fn an_if_chain_and_a_match_draw_back_every_way() {
    let ways = every_way_draws_back(
        "function f(count: Count, shade: Shade) -> Count {\n    var mut out: Count = count\n    if (count > 10) {\n        out = 10\n    } else if (count > 5) {\n        out = 5\n    }\n    if (count == 0) {\n        out = 1\n    } else {\n        out = 2\n    }\n    var picked: Count = match shade {\n        Shade.red -> 1\n        Shade.green -> 2\n        Shade.blue -> 3\n    }\n    return Count(out + picked)\n}\n",
    );
    assert_eq!(ways, 3 * 2 * 3);
}

#[test]
fn nested_choices_and_returns_draw_back_every_way() {
    let ways = every_way_draws_back(
        "function f(count: Count, shade: Shade) -> Count {\n    if (count == 0) {\n        return 0\n    }\n    if (count > 10) {\n        var picked: Count = match shade {\n            Shade.red -> 1\n            Shade.green -> 2\n            Shade.blue -> 3\n        }\n        if (picked == 2) {\n            return picked\n        }\n    }\n    return count\n}\n",
    );
    assert_eq!(ways, 1 + 1 + 3 * 2);
}

#[test]
fn a_loop_left_through_its_return_draws_back_every_way() {
    let ways = every_way_draws_back(
        "function f(counts: List<Count>) -> Count {\n    var mut total: Count = 0\n    for count in counts {\n        if (count > 3) {\n            return count\n        }\n        total = Count(total + count)\n    }\n    if (total > 2) {\n        return 2\n    }\n    return total\n}\n",
    );
    assert_eq!(ways, 1 + 2);
}

/// A loop's turns are drawn by the ways they took, and a call that ran is
/// drawn where it is.
#[test]
fn a_loop_draws_each_way_its_turns_took() {
    let body = body(
        "function f(counts: List<Count>) -> Count {\n    var mut total: Count = 0\n    for count in counts {\n        if (count > 3) {\n            total = Count(total + 1)\n        }\n    }\n    return total\n}\n",
    );
    let numbered = paths::number(&body);
    let flow = flow::flow(&body, &numbered, 7);
    assert_eq!(flow.shape.turns.len(), 1);
    let own = Own {
        stop: Stop::Ran,
        segments: vec![Some(0)],
        turns: vec![Turns::Set(0b11)],
        ran: Vec::new(),
    };
    let drawn = flow::draw(
        &Frame {
            callable: "function f".to_string(),
            own,
            calls: Vec::new(),
        },
        &One(flow),
    );
    let turns = drawn
        .lines
        .iter()
        .find_map(|line| match line {
            Drawn::Loop { turns, .. } => Some(turns.clone()),
            _ => None,
        })
        .expect("the loop");
    assert_eq!(
        turns.iter().map(|(way, _)| *way).collect::<Vec<_>>(),
        [Some(0), Some(1)]
    );
}

/// A frame that stopped at a site is drawn up to it, and nothing after it.
#[test]
fn a_stop_ends_the_drawing_where_it_was() {
    let body = body(
        "function f(count: Count) -> Count {\n    if (count > 3) {\n        var big: Count = Count(count * 1000)\n        return big\n    }\n    if (count == 1) {\n        return 1\n    }\n    return count\n}\n",
    );
    let numbered = paths::number(&body);
    let flow = flow::flow(&body, &numbered, 7);
    // The multiplication's site, inside the first `if`.
    let site = body
        .sites
        .iter()
        .position(|site| {
            matches!(
                site.node,
                Node::Expr(Expr::Binary {
                    op: jadpo_graph::body::BinaryOp::Multiply,
                    ..
                })
            )
        })
        .expect("the multiplication's site");
    let line = body.sites[site].line;
    let taken = numbered
        .branch(match &body.site(body.block[0]).node {
            Node::Stmt(Stmt::If { arms, .. }) => arms[0].branch,
            _ => panic!("an `if`"),
        })
        .expect("an edge")
        .increment;
    let own = Own {
        stop: Stop::At(u32::try_from(site).expect("a site")),
        segments: vec![Some(taken)],
        turns: Vec::new(),
        ran: flow.shape.calls.iter().map(|_| false).collect(),
    };
    let drawn = flow::draw(
        &Frame {
            callable: "function f".to_string(),
            own,
            calls: Vec::new(),
        },
        &One(flow),
    );
    assert!(
        matches!(
            drawn.lines.last(),
            Some(Drawn::Stopped {
                line: Some(at),
                kind: Some("arithmetic"),
                ..
            }) if *at == line
        ),
        "{:#?}",
        drawn.lines
    );
    let choices = drawn
        .lines
        .iter()
        .filter(|line| matches!(line, Drawn::Choice { .. }))
        .count();
    assert_eq!(choices, 1, "{:#?}", drawn.lines);
}
