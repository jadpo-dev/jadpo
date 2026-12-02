//! The control flow a request's path is read and drawn against (area 16,
//! "Path IDs" and "The manifest protocol"; chunk E1).
//!
//! [`shape`] gives a callable's [`Shape`], the radices of the digits its
//! frame writes, which the plan holds for the runtime. [`Flow`] is that
//! shape with what drawing a path needs: each call's callee by key, and
//! the body's steps in the order an executor takes them, each choice with
//! what taking each of its ways adds, as `paths::number` decided. The
//! manifest protocol carries a flow on each callable's node, so a
//! monitoring product reads `jadpo.path` with the build's manifest alone;
//! `jadpo path` reads it back from that same JSON ([`Flow::read`]) and
//! draws it ([`draw`]).
//!
//! Steps are kept in blocks, block 0 the body's, each step naming the
//! blocks it holds by number, so the JSON is as shallow however deeply
//! the body nests. A step is a site that can stop its frame or names
//! what it calls, a choice (`if`, `match`, an `and` or `or` whose right
//! side holds a choice of its own), a loop (a `for`'s body or an inline
//! function's), a `return`, or a cut after which region 0 is numbered
//! from 0 again. Counts that may pass 2^53, which a JSON reader in a
//! browser can't hold exactly, are written as decimal text past it.

use std::collections::BTreeSet;

use jadpo_std::path_ids::{self, Own, Shape, Stop, Turns};

use crate::Key;
use crate::body::{ArmBody, BinaryOp, Body, Callee, Expr, Node, SiteId, Stmt, UnaryOp};
use crate::json::Value;
use crate::paths::{Paths, region_of};

/// `body`'s shape, numbered by `paths`, its calls' callees numbered by
/// `number`, with `identity` for its frames' keys.
pub fn shape(
    body: &Body,
    paths: &Paths,
    number: &dyn Fn(&Key) -> Option<u32>,
    identity: u64,
) -> Shape {
    let cuts = paths
        .cuts
        .iter()
        .filter(|(_, (region, _))| *region == 0)
        .map(|(site, (_, ways))| (site.0, *ways))
        .collect();
    let mut turns: Vec<(u32, u64)> = paths
        .turns
        .values()
        .map(|region| {
            (
                *region,
                paths.regions.get(region).map_or(0, |region| region.ways),
            )
        })
        .collect();
    turns.sort_unstable();
    let calls = calls(body)
        .into_iter()
        .filter_map(|(site, callee)| Some((site.0, number(&callee)?)))
        .collect();
    Shape {
        sites: u32::try_from(body.sites.len()).unwrap_or(u32::MAX),
        ways: paths.ways(),
        cuts,
        turns,
        calls,
        identity,
    }
}

/// The identity a callable's frames are keyed by: a hash of its identity
/// key and its content digest.
pub fn identity(key: &Key, digest: &str) -> u64 {
    let mut bytes = Vec::new();
    for part in [key.as_str(), digest] {
        bytes.extend_from_slice(&(part.len() as u64).to_le_bytes());
        bytes.extend_from_slice(part.as_bytes());
    }
    let hash = blake3::hash(&bytes);
    let mut first = [0u8; 8];
    first.copy_from_slice(&hash.as_bytes()[..8]);
    u64::from_le_bytes(first)
}

/// Each site of `body` that enters a callable with a body, in site order,
/// with the callable it enters.
pub fn calls(body: &Body) -> Vec<(SiteId, Key)> {
    body.sites
        .iter()
        .enumerate()
        .filter_map(|(at, site)| {
            let Node::Expr(Expr::Call { callee, .. }) = &site.node else {
                return None;
            };
            let key = match callee {
                Callee::Function(key)
                | Callee::Action(key)
                | Callee::Fixture(key)
                | Callee::LibraryFunction(key)
                | Callee::PackageAction { action: key, .. } => key.clone(),
                _ => return None,
            };
            Some((SiteId(u32::try_from(at).ok()?), key))
        })
        .collect()
}

/// A block of steps, by its number in [`Flow::blocks`].
pub type Block = u32;

/// One way of a choice.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Way {
    /// The branch, by its number in the body: the graph's `branch` node
    /// `branch <callable>.<number>`.
    pub branch: u32,
    pub line: u32,
    /// What taking it adds to its region's path number.
    pub add: u64,
    pub block: Block,
}

/// One arm of an `if` chain: its condition, then its way.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IfArm {
    pub condition: Block,
    pub way: Way,
}

/// One step of a body, in the order an executor takes it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// A site that can stop its frame, or that names what it runs: `kind`
    /// says which (`function`, `action`, `query`, `read`, `write`,
    /// `provider`, `reject`, `propagate`, `build`, `arithmetic`, `call`)
    /// and `names` what, by key or name.
    Site {
        site: u32,
        line: u32,
        kind: &'static str,
        names: Option<String>,
    },
    /// An `if` chain: each condition and its way, then the `else`, or the
    /// way past the chain, which adds nothing.
    If {
        line: u32,
        arms: Vec<IfArm>,
        otherwise: Way,
    },
    /// A `match`: its subject, then one way for each arm.
    Match {
        line: u32,
        subject: Block,
        arms: Vec<Way>,
    },
    /// An `and` or `or` whose right side holds a choice of its own: its
    /// left side, then its right side, which working out adds `add`.
    Right {
        site: u32,
        line: u32,
        op: &'static str,
        add: u64,
        left: Block,
        right: Block,
    },
    /// A `for`'s body, or an inline function's, run as turns of region
    /// `region`; `leave`, what a `return` inside it adds to the region
    /// around it as it leaves through it, when one can.
    Loop {
        site: u32,
        line: u32,
        region: u32,
        inline: bool,
        block: Block,
        leave: Option<u64>,
    },
    /// A `return`: the region's way ends.
    Return { site: u32, line: u32 },
    /// The region's way so far ends as a segment after statement `site`,
    /// the rest numbered from 0 again.
    Cut { site: u32 },
}

/// A callable's control flow, as the manifest protocol carries it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Flow {
    /// Its shape; each call's callee's number is its place in `callees`.
    pub shape: Shape,
    /// The callable each of the shape's calls enters, by key.
    pub callees: Vec<String>,
    /// Its steps, block 0 the body's.
    pub blocks: Vec<Vec<Step>>,
}

/// `body`'s flow, numbered by `paths`, with `identity` for its frames'
/// keys, every call to a body among its calls.
pub fn flow(body: &Body, paths: &Paths, identity: u64) -> Flow {
    let called = calls(body);
    let numbered = |key: &Key| {
        called
            .iter()
            .position(|(_, callee)| callee == key)
            .and_then(|at| u32::try_from(at).ok())
    };
    let shape = shape(body, paths, &numbered, identity);
    let keys: Vec<String> = called
        .iter()
        .map(|(_, key)| key.as_str().to_string())
        .collect();
    flow_of(body, paths, &shape, &|number| {
        keys.get(number as usize).cloned()
    })
}

/// `body`'s flow with `shape`, the one its plan holds, each call's callee
/// named by `key_of` from its number: so the flow a manifest carries reads
/// exactly the digits the runtime writes.
pub fn flow_of(
    body: &Body,
    paths: &Paths,
    shape: &Shape,
    key_of: &dyn Fn(u32) -> Option<String>,
) -> Flow {
    let mut shape = shape.clone();
    let callees: Vec<String> = shape
        .calls
        .iter()
        .map(|(_, callee)| key_of(*callee).unwrap_or_default())
        .collect();
    // Each call names its own place, so two calls of one callable stay
    // two places.
    for (place, call) in shape.calls.iter_mut().enumerate() {
        call.1 = u32::try_from(place).unwrap_or(u32::MAX);
    }
    let mut builder = Builder {
        body,
        paths,
        blocks: Vec::new(),
        returns: Vec::new(),
    };
    builder.block(&body.block, 0);
    Flow {
        shape,
        callees,
        blocks: builder.blocks,
    }
}

struct Builder<'b> {
    body: &'b Body,
    paths: &'b Paths,
    blocks: Vec<Vec<Step>>,
    /// For each loop being built, innermost last: the `return`s inside it.
    returns: Vec<BTreeSet<SiteId>>,
}

impl Builder<'_> {
    fn line(&self, site: SiteId) -> u32 {
        self.body
            .sites
            .get(site.0 as usize)
            .map_or(0, |site| site.line)
    }

    fn node(&self, site: SiteId) -> Option<&Node> {
        self.body.sites.get(site.0 as usize).map(|site| &site.node)
    }

    /// A new block of `stmts` in `region`: its number.
    fn block(&mut self, stmts: &[SiteId], region: u32) -> Block {
        let at = self.reserve();
        let mut steps = Vec::new();
        for &stmt in stmts {
            self.stmt(stmt, region, &mut steps);
            if self.paths.cut(stmt) == Some(region) {
                steps.push(Step::Cut { site: stmt.0 });
            }
        }
        self.fill(at, steps);
        at
    }

    /// A new block of one expression's steps.
    fn expr_block(&mut self, expr: Option<SiteId>, region: u32) -> Block {
        let at = self.reserve();
        let mut steps = Vec::new();
        if let Some(expr) = expr {
            self.expr(expr, region, &mut steps);
        }
        self.fill(at, steps);
        at
    }

    fn reserve(&mut self) -> Block {
        self.blocks.push(Vec::new());
        u32::try_from(self.blocks.len() - 1).unwrap_or(u32::MAX)
    }

    fn fill(&mut self, at: Block, steps: Vec<Step>) {
        if let Some(block) = self.blocks.get_mut(at as usize) {
            *block = steps;
        }
    }

    fn way(&self, branch: crate::body::BranchId, line: u32, block: Block) -> Way {
        let line = self
            .body
            .branches
            .get(branch.0 as usize)
            .map_or(line, |branch| branch.line);
        Way {
            branch: branch.0,
            line,
            add: self.paths.branch(branch).map_or(0, |edge| edge.increment),
            block,
        }
    }

    fn stmt(&mut self, id: SiteId, region: u32, out: &mut Vec<Step>) {
        let Some(Node::Stmt(stmt)) = self.node(id).cloned() else {
            self.expr(id, region, out);
            return;
        };
        match stmt {
            Stmt::Var { value, .. }
            | Stmt::Assign { value, .. }
            | Stmt::Emit { value }
            | Stmt::Assert { value, .. }
            | Stmt::Expr { value } => {
                if let Some(value) = value {
                    self.expr(value, region, out);
                }
            }
            Stmt::Return { value } => {
                if let Some(value) = value {
                    self.expr(value, region, out);
                }
                if let Some(inside) = self.returns.last_mut() {
                    inside.insert(id);
                }
                out.push(Step::Return {
                    site: id.0,
                    line: self.line(id),
                });
            }
            Stmt::If {
                arms,
                otherwise,
                otherwise_branch,
            } => {
                let line = self.line(id);
                let mut built = Vec::new();
                for arm in &arms {
                    let condition = self.expr_block(arm.condition, region);
                    let then = self.block(&arm.then, region);
                    let arm_line = arm.condition.map_or(line, |at| self.line(at));
                    built.push(IfArm {
                        condition,
                        way: self.way(arm.branch, arm_line, then),
                    });
                }
                let block = self.block(&otherwise, region);
                let otherwise = self.way(otherwise_branch, line, block);
                out.push(Step::If {
                    line,
                    arms: built,
                    otherwise,
                });
            }
            Stmt::For { list, body, .. } => {
                if let Some(list) = list {
                    self.expr(list, region, out);
                }
                let inner = region_of(id);
                self.returns.push(BTreeSet::new());
                let block = self.block(&body, inner);
                let returns = self.returns.pop().unwrap_or_default();
                let leave = self.leave(&returns, region);
                out.push(Step::Loop {
                    site: id.0,
                    line: self.line(id),
                    region: inner,
                    inline: false,
                    block,
                    leave,
                });
            }
        }
    }

    /// What a `return` among `returns` adds to `region` as it leaves
    /// through the loop around it; the loop's returns count for the loops
    /// around it too.
    fn leave(&mut self, returns: &BTreeSet<SiteId>, region: u32) -> Option<u64> {
        if let Some(around) = self.returns.last_mut() {
            around.extend(returns.iter().copied());
        }
        returns.iter().find_map(|site| {
            self.paths
                .returning(*site)
                .iter()
                .find(|edge| edge.region == region)
                .map(|edge| edge.increment)
        })
    }

    fn expr(&mut self, id: SiteId, region: u32, out: &mut Vec<Step>) {
        let Some(Node::Expr(expr)) = self.node(id).cloned() else {
            self.stmt(id, region, out);
            return;
        };
        match &expr {
            Expr::Match { subject, arms, .. } => {
                let line = self.line(id);
                let subject = self.expr_block(*subject, region);
                let mut ways = Vec::new();
                for arm in arms {
                    let block = match &arm.body {
                        ArmBody::Value(value) => self.expr_block(Some(*value), region),
                        ArmBody::Block(block) => self.block(block, region),
                        ArmBody::Empty => self.block(&[], region),
                    };
                    ways.push(self.way(arm.branch, line, block));
                }
                out.push(Step::Match {
                    line,
                    subject,
                    arms: ways,
                });
            }
            Expr::Inline {
                body: Some(inner), ..
            } => {
                let number = region_of(*inner);
                self.returns.push(BTreeSet::new());
                let block = self.expr_block(Some(*inner), number);
                let returns = self.returns.pop().unwrap_or_default();
                let leave = self.leave(&returns, region);
                out.push(Step::Loop {
                    site: inner.0,
                    line: self.line(*inner),
                    region: number,
                    inline: true,
                    block,
                    leave,
                });
            }
            Expr::Binary {
                op: op @ (BinaryOp::And | BinaryOp::Or),
                lhs,
                rhs,
            } if self.paths.right(id).is_some() => {
                let add = self.paths.right(id).map_or(0, |edge| edge.increment);
                let left = self.expr_block(Some(*lhs), region);
                let right = self.expr_block(Some(*rhs), region);
                out.push(Step::Right {
                    site: id.0,
                    line: self.line(id),
                    op: if *op == BinaryOp::And { "and" } else { "or" },
                    add,
                    left,
                    right,
                });
            }
            _ => {
                for child in crate::paths::children_of(&expr) {
                    self.expr(child, region, out);
                }
                if let Some((kind, names)) = self.site_kind(id, &expr) {
                    out.push(Step::Site {
                        site: id.0,
                        line: self.line(id),
                        kind,
                        names,
                    });
                }
            }
        }
    }

    /// What a site is, when it can stop its frame or names what it runs.
    fn site_kind(&self, id: SiteId, expr: &Expr) -> Option<(&'static str, Option<String>)> {
        let fault = self
            .body
            .sites
            .get(id.0 as usize)
            .is_some_and(crate::body::Site::is_fault_site);
        let key = |key: &Key| Some(key.as_str().to_string());
        Some(match expr {
            Expr::Call { callee, .. } => match callee {
                Callee::Function(called) | Callee::LibraryFunction(called) => {
                    ("function", key(called))
                }
                Callee::Action(called) | Callee::PackageAction { action: called, .. } => {
                    ("action", key(called))
                }
                Callee::Fixture(called) => ("fixture", key(called)),
                Callee::Query(called) => ("query", key(called)),
                Callee::Entity { entity, operation } => {
                    ("read", Some(format!("{}.{operation}", entity.name())))
                }
                Callee::Provider {
                    connection,
                    operation,
                } => ("provider", Some(format!("{connection}.{operation}"))),
                _ if fault => ("call", None),
                _ => return None,
            },
            Expr::Write { entity, op, .. } => {
                ("write", Some(format!("{}.{}", entity.name(), op.word())))
            }
            Expr::Reject { failure, .. } => ("reject", failure.as_ref().and_then(key)),
            Expr::Propagate { failure } => ("propagate", failure.as_ref().and_then(key)),
            Expr::Build { .. } if fault => ("build", None),
            Expr::Binary { .. }
            | Expr::Unary {
                op: UnaryOp::Negate,
                ..
            } if fault => ("arithmetic", None),
            _ if fault => ("call", None),
            _ => return None,
        })
    }
}

// --- JSON ---------------------------------------------------------------------

/// A count as JSON: a number up to 2^53, decimal text past it.
fn count(value: u64) -> Value {
    const EXACT: u64 = 1 << 53;
    if value < EXACT {
        Value::Int(value as i64)
    } else {
        Value::Str(value.to_string())
    }
}

fn count_of(value: &Value) -> Option<u64> {
    match value {
        Value::Int(int) => u64::try_from(*int).ok(),
        Value::Str(text) => text.parse().ok(),
        _ => None,
    }
}

fn int_of(value: Option<&Value>) -> Option<u32> {
    match value? {
        Value::Int(int) => u32::try_from(*int).ok(),
        _ => None,
    }
}

impl Flow {
    /// As the manifest protocol writes it on the callable's node.
    pub fn json(&self) -> Value {
        let mut out = Value::object();
        out.set("identity", format!("{:016x}", self.shape.identity));
        out.set("sites", self.shape.sites);
        out.set("ways", count(self.shape.ways));
        out.set_some(
            "cuts",
            Value::Array(
                self.shape
                    .cuts
                    .iter()
                    .map(|(site, ways)| Value::Array(vec![Value::from(*site), count(*ways)]))
                    .collect(),
            ),
        );
        out.set_some(
            "turns",
            Value::Array(
                self.shape
                    .turns
                    .iter()
                    .map(|(region, ways)| Value::Array(vec![Value::from(*region), count(*ways)]))
                    .collect(),
            ),
        );
        out.set_some(
            "calls",
            Value::Array(
                self.shape
                    .calls
                    .iter()
                    .zip(&self.callees)
                    .map(|((site, _), callee)| {
                        Value::Array(vec![Value::from(*site), Value::from(callee.as_str())])
                    })
                    .collect(),
            ),
        );
        out.set(
            "blocks",
            Value::Array(
                self.blocks
                    .iter()
                    .map(|steps| Value::Array(steps.iter().map(step_json).collect()))
                    .collect(),
            ),
        );
        out
    }

    /// Reads a flow the manifest protocol wrote; `None` when it isn't one.
    pub fn read(value: &Value) -> Option<Flow> {
        let identity = u64::from_str_radix(value.get("identity")?.as_str()?, 16).ok()?;
        let pairs = |name: &str| -> Option<Vec<(u32, u64)>> {
            value.get(name).map_or(Some(Vec::new()), |list| {
                list.as_array()?
                    .iter()
                    .map(|pair| {
                        let pair = pair.as_array()?;
                        Some((int_of(pair.first())?, count_of(pair.get(1)?)?))
                    })
                    .collect()
            })
        };
        let mut calls = Vec::new();
        let mut callees = Vec::new();
        for (place, call) in value
            .get("calls")
            .and_then(Value::as_array)
            .unwrap_or(&[])
            .iter()
            .enumerate()
        {
            let call = call.as_array()?;
            calls.push((int_of(call.first())?, u32::try_from(place).ok()?));
            callees.push(call.get(1)?.as_str()?.to_string());
        }
        let shape = Shape {
            sites: int_of(value.get("sites"))?,
            ways: count_of(value.get("ways")?)?,
            cuts: pairs("cuts")?,
            turns: pairs("turns")?,
            calls,
            identity,
        };
        let blocks = value
            .get("blocks")?
            .as_array()?
            .iter()
            .map(|steps| steps.as_array()?.iter().map(step_read).collect())
            .collect::<Option<Vec<Vec<Step>>>>()?;
        // Every block a step names is one of the flow's, after its own,
        // so reading it can't loop.
        for (at, steps) in blocks.iter().enumerate() {
            for step in steps {
                if step_blocks(step)
                    .iter()
                    .any(|block| (*block as usize) <= at || (*block as usize) >= blocks.len())
                {
                    return None;
                }
            }
        }
        Some(Flow {
            shape,
            callees,
            blocks,
        })
    }
}

/// The blocks a step holds.
fn step_blocks(step: &Step) -> Vec<Block> {
    match step {
        Step::If {
            arms, otherwise, ..
        } => arms
            .iter()
            .flat_map(|arm| [arm.condition, arm.way.block])
            .chain([otherwise.block])
            .collect(),
        Step::Match { subject, arms, .. } => std::iter::once(*subject)
            .chain(arms.iter().map(|way| way.block))
            .collect(),
        Step::Right { left, right, .. } => vec![*left, *right],
        Step::Loop { block, .. } => vec![*block],
        Step::Site { .. } | Step::Return { .. } | Step::Cut { .. } => Vec::new(),
    }
}

fn way_json(way: &Way) -> Value {
    let mut out = Value::object();
    out.set("branch", way.branch);
    out.set("line", way.line);
    if way.add > 0 {
        out.set("add", count(way.add));
    }
    out.set("block", way.block);
    out
}

fn way_read(value: &Value) -> Option<Way> {
    Some(Way {
        branch: int_of(value.get("branch"))?,
        line: int_of(value.get("line"))?,
        add: value.get("add").map_or(Some(0), count_of)?,
        block: int_of(value.get("block"))?,
    })
}

fn step_json(step: &Step) -> Value {
    let mut out = Value::object();
    match step {
        Step::Site {
            site,
            line,
            kind,
            names,
        } => {
            out.set("site", *site);
            out.set("line", *line);
            out.set("kind", *kind);
            out.set_some("names", names.as_deref());
        }
        Step::If {
            line,
            arms,
            otherwise,
        } => {
            out.set("if", *line);
            out.set(
                "arms",
                Value::Array(
                    arms.iter()
                        .map(|arm| {
                            let mut way = way_json(&arm.way);
                            way.set("condition", arm.condition);
                            way
                        })
                        .collect(),
                ),
            );
            out.set("else", way_json(otherwise));
        }
        Step::Match {
            line,
            subject,
            arms,
        } => {
            out.set("match", *line);
            out.set("subject", *subject);
            out.set("arms", Value::Array(arms.iter().map(way_json).collect()));
        }
        Step::Right {
            site,
            line,
            op,
            add,
            left,
            right,
        } => {
            out.set("right", *site);
            out.set("line", *line);
            out.set("op", *op);
            out.set("add", count(*add));
            out.set("left", *left);
            out.set("block", *right);
        }
        Step::Loop {
            site,
            line,
            region,
            inline,
            block,
            leave,
        } => {
            out.set("loop", *site);
            out.set("line", *line);
            out.set("region", *region);
            if *inline {
                out.set("inline", true);
            }
            out.set("block", *block);
            if let Some(leave) = leave {
                out.set("leave", count(*leave));
            }
        }
        Step::Return { site, line } => {
            out.set("return", *site);
            out.set("line", *line);
        }
        Step::Cut { site } => out.set("cut", *site),
    }
    out
}

/// A site's kind as the flow writes it, as the one word it is.
pub fn kind_word(text: &str) -> Option<&'static str> {
    [
        "function",
        "action",
        "fixture",
        "query",
        "read",
        "write",
        "provider",
        "reject",
        "propagate",
        "build",
        "arithmetic",
        "call",
    ]
    .into_iter()
    .find(|word| *word == text)
}

fn step_read(value: &Value) -> Option<Step> {
    if let Some(site) = int_of(value.get("site")) {
        return Some(Step::Site {
            site,
            line: int_of(value.get("line"))?,
            kind: kind_word(value.get("kind")?.as_str()?)?,
            names: value
                .get("names")
                .and_then(Value::as_str)
                .map(str::to_string),
        });
    }
    if let Some(line) = int_of(value.get("if")) {
        let arms = value
            .get("arms")?
            .as_array()?
            .iter()
            .map(|arm| {
                Some(IfArm {
                    condition: int_of(arm.get("condition"))?,
                    way: way_read(arm)?,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        return Some(Step::If {
            line,
            arms,
            otherwise: way_read(value.get("else")?)?,
        });
    }
    if let Some(line) = int_of(value.get("match")) {
        return Some(Step::Match {
            line,
            subject: int_of(value.get("subject"))?,
            arms: value
                .get("arms")?
                .as_array()?
                .iter()
                .map(way_read)
                .collect::<Option<Vec<_>>>()?,
        });
    }
    if let Some(site) = int_of(value.get("right")) {
        let op = match value.get("op")?.as_str()? {
            "and" => "and",
            "or" => "or",
            _ => return None,
        };
        return Some(Step::Right {
            site,
            line: int_of(value.get("line"))?,
            op,
            add: count_of(value.get("add")?)?,
            left: int_of(value.get("left"))?,
            right: int_of(value.get("block"))?,
        });
    }
    if let Some(site) = int_of(value.get("loop")) {
        return Some(Step::Loop {
            site,
            line: int_of(value.get("line"))?,
            region: int_of(value.get("region"))?,
            inline: value.get("inline") == Some(&Value::Bool(true)),
            block: int_of(value.get("block"))?,
            leave: match value.get("leave") {
                Some(leave) => Some(count_of(leave)?),
                None => None,
            },
        });
    }
    if let Some(site) = int_of(value.get("return")) {
        return Some(Step::Return {
            site,
            line: int_of(value.get("line"))?,
        });
    }
    int_of(value.get("cut")).map(|site| Step::Cut { site })
}

// --- drawing -----------------------------------------------------------------

/// The flows a path is read and drawn against, by callable key.
pub trait Flows {
    fn flow(&self, callable: &str) -> Option<&Flow>;
}

struct Reading<'a, F: Flows>(&'a F);

impl<F: Flows> path_ids::Shapes for Reading<'_, F> {
    type Callable = String;

    fn shape(&self, callable: &String) -> Option<&Shape> {
        self.0.flow(callable).map(|flow| &flow.shape)
    }

    fn callee(&self, callable: &String, call: usize) -> Option<String> {
        self.0.flow(callable)?.callees.get(call).cloned()
    }
}

/// Reads `number` against a build whose route table is `routes`, in
/// order, each with its key and the callable its action is, and whose
/// callables' flows are `flows`.
pub fn read<F: Flows>(
    number: &path_ids::Number,
    routes: &[(String, Option<String>)],
    flows: &F,
) -> Result<path_ids::Read<String>, path_ids::Unread> {
    path_ids::read(
        number,
        u32::try_from(routes.len()).unwrap_or(u32::MAX),
        |at| routes.get(at as usize).cloned(),
        &Reading(flows),
    )
}

/// How a choice went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Went {
    /// An `if` chain's arm, by its place, its condition held.
    Arm(usize),
    /// The `else`.
    Else,
    /// No condition held, and there is no `else`.
    Past,
    /// A `match`'s arm, by its place.
    MatchArm(usize),
    /// An `and`'s or `or`'s right side was worked out, or not.
    Right(bool),
}

/// One line of a drawn path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Drawn {
    /// A choice at `line` went this way: `kind` is `if`, `match`, `and`
    /// or `or`; `taken` the line of the way taken, when it has one, and
    /// `branch` its branch, by its number in the body.
    Choice {
        kind: &'static str,
        line: u32,
        went: Went,
        taken: Option<u32>,
        branch: Option<u32>,
    },
    /// A call to a body that ran: its frame, or none for a recursive
    /// call, whose path its first entry records.
    Called {
        line: u32,
        kind: &'static str,
        callee: String,
        frame: Option<Box<DrawnFrame>>,
    },
    /// What a site runs that isn't a frame of its own: a query, a read or
    /// write, a provider call.
    Ran {
        line: u32,
        kind: &'static str,
        names: String,
    },
    /// A loop at `line` and the ways its turns took, each drawn: a way of
    /// `None` when its region records none, having one way or too many
    /// to number, and the way drawn is what it holds.
    Loop {
        line: u32,
        inline: bool,
        turns: Vec<(Option<u64>, Vec<Drawn>)>,
    },
    /// The frame returned at `line`.
    Returned { line: u32 },
    /// The frame stopped at a site: its line, what it is and what it
    /// names; no line when it stopped at its entry or at a site this flow
    /// doesn't place.
    Stopped {
        line: Option<u32>,
        kind: Option<&'static str>,
        names: Option<String>,
    },
    /// Region 0 has too many ways to number, so its choices aren't drawn.
    Unnumbered,
}

/// One frame of a drawn path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawnFrame {
    pub callable: String,
    pub lines: Vec<Drawn>,
}

/// How walking a block ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Through,
    Returned,
    Stopped,
    /// A cut whose next segment wasn't reached, or a turn's way past its
    /// first segment, which isn't recorded.
    Cut,
}

/// `frame`, read back, drawn against its flows.
pub fn draw<F: Flows>(frame: &path_ids::Frame<String>, flows: &F) -> DrawnFrame {
    let Some(flow) = flows.flow(&frame.callable) else {
        return DrawnFrame {
            callable: frame.callable.clone(),
            lines: Vec::new(),
        };
    };
    let mut walk = Walk {
        flow,
        flows,
        own: &frame.own,
        frame,
        drawn_calls: BTreeSet::new(),
        stop: match frame.own.stop {
            Stop::At(site) => Some(site),
            _ => None,
        },
        segments: frame.own.segments.iter().skip(1).copied().collect(),
        cut_at: 0,
    };
    let mut lines = Vec::new();
    let end = match frame.own.segments.first().copied().flatten() {
        Some(way) => {
            let mut way = Some(way);
            walk.block(0, &mut way, 0, &mut lines)
        }
        None => {
            lines.push(Drawn::Unnumbered);
            walk.calls_only(&mut lines);
            End::Through
        }
    };
    if end != End::Stopped && frame.own.stop != Stop::Ran {
        let (line, kind, names) = match frame.own.stop {
            Stop::At(site) => walk.site_of(0, site),
            _ => (None, None, None),
        };
        lines.push(Drawn::Stopped { line, kind, names });
    }
    DrawnFrame {
        callable: frame.callable.clone(),
        lines,
    }
}

struct Walk<'a, F: Flows> {
    flow: &'a Flow,
    flows: &'a F,
    own: &'a Own,
    frame: &'a path_ids::Frame<String>,
    /// The calls drawn so far, each once.
    drawn_calls: BTreeSet<usize>,
    stop: Option<u32>,
    /// Region 0's later segments, one for each of its cuts.
    segments: Vec<Option<u64>>,
    cut_at: usize,
}

impl<F: Flows> Walk<'_, F> {
    fn steps(&self, block: Block) -> &[Step] {
        self.flow
            .blocks
            .get(block as usize)
            .map_or(&[], Vec::as_slice)
    }

    /// Whether `site` is a step of `block` or of a block inside it.
    fn holds(&self, block: Block, site: u32) -> bool {
        self.steps(block).iter().any(|step| match step {
            Step::Site { site: at, .. } | Step::Return { site: at, .. } => *at == site,
            other => step_blocks(other)
                .into_iter()
                .any(|inner| self.holds(inner, site)),
        })
    }

    /// The call at `site` that ran, drawn once, with its frame.
    fn called(&mut self, site: u32, line: u32, kind: &'static str, out: &mut Vec<Drawn>) -> bool {
        let Some(place) = self.flow.shape.calls.iter().position(|(at, _)| *at == site) else {
            return false;
        };
        if !self.own.ran.get(place).copied().unwrap_or(false) || !self.drawn_calls.insert(place) {
            return true;
        }
        let callee = self.flow.callees.get(place).cloned().unwrap_or_default();
        let frame = self
            .frame
            .calls
            .iter()
            .find(|(at, _)| *at == place)
            .and_then(|(_, frame)| frame.as_ref())
            .map(|frame| Box::new(draw(frame, self.flows)));
        out.push(Drawn::Called {
            line,
            kind,
            callee,
            frame,
        });
        true
    }

    /// Walks `block` in `region`, its way `way` (`None` when not known),
    /// drawing what it took into `out`.
    fn block(
        &mut self,
        block: Block,
        way: &mut Option<u64>,
        region: u32,
        out: &mut Vec<Drawn>,
    ) -> End {
        let steps = self.steps(block).to_vec();
        for step in &steps {
            let end = self.step(step, way, region, out);
            if end != End::Through {
                return end;
            }
        }
        End::Through
    }

    /// Whether taking a way that adds `add` is the way `way` went: then
    /// `way` is what is left after it.
    fn takes(way: &mut Option<u64>, add: u64) -> bool {
        match way {
            Some(left) if *left >= add && add > 0 => {
                *left -= add;
                true
            }
            _ => false,
        }
    }

    fn step(
        &mut self,
        step: &Step,
        way: &mut Option<u64>,
        region: u32,
        out: &mut Vec<Drawn>,
    ) -> End {
        match step {
            Step::Site {
                site,
                line,
                kind,
                names,
            } => {
                let body = self.called(*site, *line, kind, out);
                if !body
                    && let Some(names) = names
                    && matches!(*kind, "query" | "read" | "write" | "provider")
                {
                    out.push(Drawn::Ran {
                        line: *line,
                        kind,
                        names: names.clone(),
                    });
                }
                if self.stop == Some(*site) {
                    out.push(Drawn::Stopped {
                        line: Some(*line),
                        kind: Some(kind),
                        names: names.clone(),
                    });
                    return End::Stopped;
                }
                End::Through
            }
            Step::If {
                line,
                arms,
                otherwise,
            } => {
                if way.is_none() {
                    return End::Through;
                }
                for (at, arm) in arms.iter().enumerate() {
                    let end = self.block(arm.condition, way, region, out);
                    if end != End::Through {
                        return end;
                    }
                    if Self::takes(way, arm.way.add) {
                        out.push(Drawn::Choice {
                            kind: "if",
                            line: *line,
                            went: Went::Arm(at),
                            taken: Some(arm.way.line),
                            branch: Some(arm.way.branch),
                        });
                        return self.block(arm.way.block, way, region, out);
                    }
                }
                let empty = self.steps(otherwise.block).is_empty();
                out.push(Drawn::Choice {
                    kind: "if",
                    line: *line,
                    went: if empty { Went::Past } else { Went::Else },
                    taken: (!empty).then_some(otherwise.line),
                    branch: Some(otherwise.branch),
                });
                self.block(otherwise.block, way, region, out)
            }
            Step::Match {
                line,
                subject,
                arms,
            } => {
                let end = self.block(*subject, way, region, out);
                if end != End::Through {
                    return end;
                }
                // The arm whose `add` is the largest at most what is left.
                let chosen = match way {
                    Some(left) => arms
                        .iter()
                        .enumerate()
                        .filter(|(_, arm)| arm.add <= *left)
                        .max_by_key(|(_, arm)| arm.add)
                        .map(|(at, _)| at),
                    None => None,
                };
                let Some(at) = chosen else {
                    return End::Through;
                };
                let arm = arms.get(at).cloned();
                let Some(arm) = arm else {
                    return End::Through;
                };
                if let Some(left) = way {
                    *left -= arm.add;
                }
                out.push(Drawn::Choice {
                    kind: "match",
                    line: *line,
                    went: Went::MatchArm(at),
                    taken: Some(arm.line),
                    branch: Some(arm.branch),
                });
                self.block(arm.block, way, region, out)
            }
            Step::Right {
                line,
                op,
                add,
                left,
                right,
                ..
            } => {
                let end = self.block(*left, way, region, out);
                if end != End::Through || way.is_none() {
                    return end;
                }
                let worked = Self::takes(way, *add);
                out.push(Drawn::Choice {
                    kind: op,
                    line: *line,
                    went: Went::Right(worked),
                    taken: None,
                    branch: None,
                });
                if worked {
                    return self.block(*right, way, region, out);
                }
                End::Through
            }
            Step::Loop {
                line,
                region: inner,
                inline,
                block,
                leave,
                ..
            } => {
                let returned = leave.is_some_and(|leave| Self::takes(way, leave));
                let place = self
                    .flow
                    .shape
                    .turns
                    .iter()
                    .position(|(region, _)| region == inner);
                // Each way a turn took, and the way it is walked with: a
                // region with one way records none, and is walked by it.
                let ways: Vec<(Option<u64>, Option<u64>)> =
                    match place.and_then(|at| self.own.turns.get(at)) {
                        Some(Turns::Set(bits)) => (0..64)
                            .filter(|way| bits & (1 << way) != 0)
                            .map(|way| (Some(way), Some(way)))
                            .collect(),
                        Some(Turns::First(first)) => {
                            first.iter().map(|way| (Some(*way), Some(*way))).collect()
                        }
                        Some(Turns::Unnumbered) => vec![(None, None)],
                        None => vec![(None, Some(0))],
                    };
                let stop = self.stop.filter(|site| self.holds(*block, *site));
                let held = self.stop.take();
                let mut turns = Vec::new();
                for (turn, walked) in ways {
                    let mut drawn = Vec::new();
                    let mut left = walked;
                    self.block(*block, &mut left, *inner, &mut drawn);
                    turns.push((turn, drawn));
                }
                self.stop = held;
                out.push(Drawn::Loop {
                    line: *line,
                    inline: *inline,
                    turns,
                });
                if let Some(site) = stop {
                    let (line, kind, names) = self.site_of(*block, site);
                    out.push(Drawn::Stopped { line, kind, names });
                    return End::Stopped;
                }
                if returned {
                    return End::Returned;
                }
                End::Through
            }
            Step::Return { line, .. } => {
                out.push(Drawn::Returned { line: *line });
                End::Returned
            }
            Step::Cut { .. } => {
                if region != 0 {
                    return End::Cut;
                }
                let next = self.segments.get(self.cut_at).copied().flatten();
                self.cut_at += 1;
                match next {
                    Some(next) => {
                        *way = Some(next);
                        End::Through
                    }
                    None => End::Cut,
                }
            }
        }
    }

    /// The line, kind and name of the site `site` somewhere in `block`.
    fn site_of(
        &self,
        block: Block,
        site: u32,
    ) -> (Option<u32>, Option<&'static str>, Option<String>) {
        for step in self.steps(block) {
            match step {
                Step::Site {
                    site: at,
                    line,
                    kind,
                    names,
                } if *at == site => return (Some(*line), Some(kind), names.clone()),
                other => {
                    for inner in step_blocks(other) {
                        let found = self.site_of(inner, site);
                        if found.0.is_some() {
                            return found;
                        }
                    }
                }
            }
        }
        (None, None, None)
    }

    /// Region 0 unnumbered: only the calls that ran, in site order.
    fn calls_only(&mut self, out: &mut Vec<Drawn>) {
        let calls: Vec<(u32, usize)> = self
            .flow
            .shape
            .calls
            .iter()
            .enumerate()
            .map(|(place, (site, _))| (*site, place))
            .collect();
        for (site, _) in calls {
            let (line, kind, _) = self.site_of(0, site);
            self.called(site, line.unwrap_or(0), kind.unwrap_or("call"), out);
        }
    }
}
