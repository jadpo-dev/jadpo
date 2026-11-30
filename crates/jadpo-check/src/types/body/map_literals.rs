//! A map literal, `["rye": 450, "bap": 120]` (area 2, "A map literal";
//! chunk Q13): typed from its place as a list literal is, each key written
//! out as a literal of the key type or an enum variant
//! (`type.map_literal_key`), each key once (`type.invalid_literal`), and a
//! named map's lengths checked while compiling.

use jadpo_diag::{Diagnostic, rule};
use jadpo_syntax::ast::{self, AstNode, Expr};

use super::super::literal;
use super::super::rules::Const;
use super::super::ty::Ty;
use super::{Body, Context, is_literal};
use crate::case::starts_upper;
use crate::tree::{self, dotted};

/// Whether `key` is written out: a literal, or a dotted name starting
/// with a type's, `Region.islands`, which is checked as the key type's
/// variant. A variable, a parameter, a constant or a call isn't.
fn written_out(key: &Expr) -> bool {
    if is_literal(key) {
        return true;
    }
    match key {
        Expr::ParenExpr(paren) => paren.expr().is_some_and(|inner| written_out(&inner)),
        Expr::FieldExpr(_) => dotted(key).is_some_and(|(first, _)| {
            tree::name_ref_text(&first).is_some_and(|name| starts_upper(&name))
        }),
        _ => false,
    }
}

impl Body<'_> {
    /// A map literal where `expected`, a map keyed by `key` holding
    /// `value`, goes.
    pub(super) fn map_literal(
        &mut self,
        expr: &Expr,
        map: &ast::MapExpr,
        expected: &Ty,
        key: &Ty,
        value: &Ty,
    ) {
        let mut keys: Vec<(Expr, Const)> = Vec::new();
        let mut refused: Vec<Expr> = Vec::new();
        for entry in map.entries() {
            if let Some(written) = entry.key() {
                if written_out(&written) {
                    self.check(&written, key);
                    keys.push((written.clone(), Const::from_expr(&written)));
                } else {
                    self.infer(&written);
                    refused.push(written);
                }
            }
            if let Some(written) = entry.value() {
                self.check(&written, value);
            }
        }
        // A plain map's literal can be rewritten with `map.with`; a named
        // map's would need its construction too, and a constant can make
        // no call.
        let plain = matches!(expected.strip_nullable(), Ty::Map(..));
        let edit = (plain && self.context != Context::Constant)
            .then(|| with_entries(map, &refused))
            .flatten();
        for (at, written) in refused.iter().enumerate() {
            let edit = if at == 0 { edit.clone() } else { None };
            self.refused_key(expr, written, edit);
        }
        let consts: Vec<Const> = keys.iter().map(|(_, value)| value.clone()).collect();
        if let Some((again, first)) = literal::repeated_key(self.table, key, &consts) {
            let (written, _) = &keys[again];
            let (earlier, _) = &keys[first];
            self.repeated_key(written, earlier, key);
            return;
        }
        let entries = Const::Map(
            map.entries()
                .map(|_| (Const::Other, Const::Other))
                .collect(),
        );
        if let Err(problem) = literal::check(self.table, expected, &entries) {
            self.literal_problem(expr, expected, problem, false);
        }
    }

    /// A map literal whose type comes from nowhere: its entries' types,
    /// as a list literal's item type is its items'.
    pub(super) fn infer_map_literal(&mut self, map: &ast::MapExpr) -> Ty {
        let mut key = Ty::Error;
        let mut value = Ty::Error;
        let whole = Expr::MapExpr(map.clone());
        for entry in map.entries() {
            if let Some(written) = entry.key() {
                if !written_out(&written) {
                    self.infer(&written);
                    self.refused_key(&whole, &written, None);
                } else {
                    self.entry_part(&written, &mut key);
                }
            }
            if let Some(written) = entry.value() {
                self.entry_part(&written, &mut value);
            }
        }
        Ty::Map(Box::new(key), Box::new(value))
    }

    /// One key or value of a map literal with no type from its place: the
    /// first that isn't a literal gives the type the rest are checked as.
    fn entry_part(&mut self, written: &Expr, ty: &mut Ty) {
        if ty.is_error() && !is_literal(written) {
            *ty = self.infer(written);
        } else if !ty.is_error() {
            self.check(written, &ty.clone());
        } else {
            self.infer(written);
        }
    }

    fn refused_key(&mut self, map: &Expr, written: &Expr, edit: Option<String>) {
        let text = tree::written(written.syntax());
        let span = self.span(written);
        // A bare name reads as the text it spells: `[loaf: 3]`.
        let misread = if matches!(written, Expr::NameRef(_)) {
            format!(" Written as a key, `{text}` could be read as the text `\"{text}\"`.")
        } else {
            String::new()
        };
        let mut problem = Diagnostic::new(
            &rule::TYPE_MAP_LITERAL_KEY,
            format!("`{text}` can't be a map literal's key"),
        )
        .at(span, "not a literal or a variant")
        .reason(format!(
            "A map literal's keys are written out, each a literal of the key type or an enum variant, so every key is known while compiling and none can repeat another.{misread}"
        ));
        problem = if self.context == Context::Constant {
            problem.next("Write the key out as a literal or a variant; a constant's value makes no call, `map.with` included")
        } else {
            problem.next("Add this entry with `map.with` instead")
        };
        if let Some(edit) = edit {
            problem = problem.edit(self.span(map), edit);
        }
        self.out.push(problem);
    }

    fn repeated_key(&mut self, written: &Expr, earlier: &Expr, key: &Ty) {
        let text = tree::written(written.syntax());
        let before = tree::written(earlier.syntax());
        let span = self.span(written);
        let same = if before == text {
            format!("`{text}` is already this map's key above.")
        } else {
            format!("`{text}` is the same `{key}` as `{before}` above.")
        };
        self.out.push(
            Diagnostic::new(
                &rule::TYPE_INVALID_LITERAL,
                format!("`{text}` is a key twice in this map"),
            )
            .at(span, "written before")
            .reason(format!(
                "A map literal holds each key once, so no entry silently replaces another, and {same}"
            ))
            .next(format!(
                "Remove one of the two entries for `{before}`, or give it another key"
            )),
        );
    }
}

/// The literal rewritten to start from its written-out entries and add
/// each refused one with `map.with`, in the order written:
/// `map.with(["bap": 1], loaf, 3)`.
fn with_entries(map: &ast::MapExpr, refused: &[Expr]) -> Option<String> {
    let mut kept = Vec::new();
    let mut added = Vec::new();
    for entry in map.entries() {
        let key = entry.key()?;
        let value = entry.value()?;
        let key_text = tree::written(key.syntax());
        let value_text = tree::written(value.syntax());
        if refused.iter().any(|r| r.syntax() == key.syntax()) {
            added.push((key_text, value_text));
        } else {
            kept.push(format!("{key_text}: {value_text}"));
        }
    }
    let mut out = format!("[{}]", kept.join(", "));
    for (key, value) in added {
        out = format!("map.with({out}, {key}, {value})");
    }
    Some(out)
}
