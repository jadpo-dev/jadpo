//! What a template's `{{ if }}` says is there: inside
//! `{{ if (order.note != none) }}`, `order.note` is its value and never
//! `none`. A template changes nothing it reads, so what its condition
//! asked still holds all through the block. Each block that writes such a
//! value is lowered inside a `match` on it, so every executor runs what an
//! action's `some(note)` would.

use jadpo_syntax::ast::{self, AstNode, Expr};
use jadpo_syntax::{SyntaxKind, SyntaxNode};

use super::facts::{LocalFact, node_key};
use super::{Body, LocalKind};
use crate::tree;
use crate::types::Ty;
use crate::types::rules::Const;

/// A value the blocks around the code being checked say is there.
#[derive(Clone, Debug)]
pub(super) struct Present {
    /// The local it is read from, and the fields after it.
    local: usize,
    path: Vec<String>,
    ty: Ty,
    /// The condition's own reading of it.
    asked: Expr,
    /// The local that holds it, once something reads it.
    held: Option<usize>,
}

/// How a template writes `written`, which may be `none`.
pub(super) fn ask(written: &str) -> String {
    format!(
        "Write it inside `{{{{ if ({written} != none) }}}} ... {{{{ /if }}}}`, where it is there"
    )
}

/// One block of an `{{ if }}`: its own node, what is in it, and each value
/// its conditions say is there.
pub(super) struct Block {
    pub node: SyntaxNode,
    pub body: Option<ast::TemplateBody>,
    pub condition: Option<Expr>,
    pub present: Vec<Expr>,
}

/// The blocks of an `{{ if }}`, in order. One is reached when its own
/// condition holds and none before it did.
pub(super) fn blocks(branch: &ast::TemplateIf) -> Vec<Block> {
    let condition = branch
        .template_if_tag()
        .and_then(|tag| tag.condition())
        .and_then(|condition| condition.expr());
    let mut out = vec![(branch.syntax().clone(), branch.template_body(), condition)];
    out.extend(branch.template_elses().map(|other| {
        let condition = other
            .template_else_tag()
            .and_then(|tag| tag.condition())
            .and_then(|condition| condition.expr());
        (other.syntax().clone(), other.template_body(), condition)
    }));
    let mut passed = Vec::new();
    out.into_iter()
        .map(|(node, body, condition)| {
            let mut present = passed.clone();
            if let Some(condition) = &condition {
                there(condition, true, &mut present);
                there(condition, false, &mut passed);
            }
            Block {
                node,
                body,
                condition,
                present,
            }
        })
        .collect()
}

/// Each value that is there when `condition` holds, or when it doesn't.
fn there(condition: &Expr, holds: bool, out: &mut Vec<Expr>) {
    match condition {
        Expr::ParenExpr(paren) => {
            if let Some(inner) = paren.expr() {
                there(&inner, holds, out);
            }
        }
        Expr::PrefixExpr(prefix) => {
            if prefix.op().map(|op| op.kind()) != Some(SyntaxKind::MINUS)
                && let Some(inner) = prefix.expr()
            {
                there(&inner, !holds, out);
            }
        }
        Expr::BinExpr(binary) => {
            let (Some(op), Some(lhs), Some(rhs)) = (binary.op(), binary.lhs(), binary.rhs()) else {
                return;
            };
            match (op.text(), holds) {
                ("and", true) | ("or", false) => {
                    there(&lhs, holds, out);
                    there(&rhs, holds, out);
                }
                ("!=", true) | ("==", false) => {
                    let none = |side: &Expr| matches!(Const::from_expr(side), Const::None);
                    match (none(&lhs), none(&rhs)) {
                        (false, true) => out.push(lhs),
                        (true, false) => out.push(rhs),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }
}

impl Body<'_> {
    /// Checks one block of an `{{ if }}` with `check`, knowing what its
    /// conditions say is there.
    pub(super) fn inside(&mut self, block: &Block, check: impl FnOnce(&mut Self)) {
        let before = self.present.len();
        for asked in &block.present {
            if let Some(found) = self.asked_about(asked) {
                self.present.push(found);
            }
        }
        check(self);
        let held: Vec<_> = self
            .present
            .drain(before..)
            .filter_map(|present| Some((present.asked, present.held?)))
            .collect();
        if !held.is_empty() {
            self.facts.present.insert(node_key(&block.node), held);
        }
    }

    /// A value a condition compared with `none`, when it is a name or a
    /// name's field that may be `none`.
    fn asked_about(&self, asked: &Expr) -> Option<Present> {
        let ty = self.facts.types.get(&node_key(asked.syntax()))?;
        if ty.has_error() || !self.table.is_nullable(ty) {
            return None;
        }
        let (first, rest) = match asked {
            Expr::NameRef(name) => (name.clone(), Vec::new()),
            other => tree::dotted(other)?,
        };
        Some(Present {
            local: *self.facts.reads.get(&node_key(first.syntax()))?,
            path: rest.iter().map(super::text).collect(),
            ty: self.non_null(ty),
            asked: asked.clone(),
            held: None,
        })
    }

    /// The type of `path` read from `local` at `node`: `ty`, or the value
    /// itself where a condition says it is there.
    pub(super) fn known_present(
        &mut self,
        node: &SyntaxNode,
        local: usize,
        path: &[String],
        ty: Ty,
    ) -> Ty {
        let Some(at) = self
            .present
            .iter()
            .rposition(|present| present.local == local && present.path == path)
        else {
            return ty;
        };
        let next = self.facts.locals.len();
        let Some(present) = self.present.get_mut(at) else {
            return ty;
        };
        let held = *present.held.get_or_insert(next);
        let known = present.ty.clone();
        if held == next {
            let asked = present.asked.clone();
            self.facts.locals.push(LocalFact {
                name: tree::written(asked.syntax())
                    .rsplit('.')
                    .next()
                    .unwrap_or_default()
                    .to_string(),
                ty: known.clone(),
                kind: LocalKind::Binding,
                span: self.span(&asked),
            });
        }
        self.facts.narrowed.insert(node_key(node), held);
        known
    }
}
