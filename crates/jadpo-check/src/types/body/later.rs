//! `later.run(after:, key:, run:)` and `later.cancel(key)` in a body (area
//! 12, "Running an action later"; chunk SC1), which only an action calls.
//!
//! `run:` is one call of an action in the same domain, checked against its
//! parameters as any call is, but not made: its arguments are worked out
//! now and saved with the run, so each, and `key:`, has a stored form.
//! `after:` is a `Duration` above zero.

use std::collections::BTreeSet;

use jadpo_db::ItemKind;
use jadpo_diag::{Diagnostic, rule};
use jadpo_syntax::ast::{self, AstNode, Expr};

use super::super::json_form::{JsonUse, no_json_form};
use super::super::ty::{Prim, Ty};
use super::facts::Reach;
use super::{Body, CallKind, Context, node_key, text};
use crate::tree;

/// `later.run`'s arguments, in the order its call lowers them: the delay,
/// the key, then the action's.
pub(crate) const PARAMS: [&str; 3] = ["after", "key", "run"];

impl Body<'_> {
    /// `later.<member>(...)` at `call`, written `written`.
    pub(super) fn later_call(
        &mut self,
        member: &str,
        call: &ast::CallExpr,
        callee: &ast::Expr,
        written: &str,
    ) -> (Ty, CallKind, Reach) {
        // `run:`'s call isn't made here, so only its arguments are worked
        // out: a function naming an action there has only this to fix.
        let failed = |body: &mut Self| {
            for arg in Self::arguments(call) {
                match arg.expr() {
                    Some(Expr::CallExpr(inner))
                        if Self::arg_name(&arg).as_deref() == Some("run") =>
                    {
                        body.args_only(&inner);
                    }
                    Some(value) => {
                        body.infer(&value);
                    }
                    None => {}
                }
            }
            (
                Ty::Error,
                CallKind::Effect(written.to_string()),
                Reach::Unknown,
            )
        };
        if self.context != Context::Action {
            let span = self.span(callee);
            let who = super::capital(self.context.with_a());
            let does = if member == "run" {
                "keeps its run in the transaction of the action calling it, to start once that action commits"
            } else {
                "withdraws a run in the transaction of the action calling it"
            };
            self.out.push(
                Diagnostic::new(
                    &rule::LATER_CONTEXT,
                    format!("{who} can't call `{written}`"),
                )
                .at(span, "outside an action")
                .reason(format!("`{written}` {does}, so only an action calls it."))
                .next(format!("Call `{written}` in an action")),
            );
            return failed(self);
        }
        match member {
            "run" => self.later_run(call, written),
            _ => {
                let args = Self::arguments(call);
                if args.len() != 1 || args.iter().any(|arg| arg.name().is_some()) {
                    let at = self.arg_list_span(call);
                    self.out.push(
                        Diagnostic::new(
                            &rule::TYPE_ARGUMENT_COUNT,
                            format!("`{written}` takes the key a run waits under"),
                        )
                        .at(at, format!("{} given", args.len()))
                        .reason(format!(
                            "`{written}` withdraws the run `later.run` was given that key for, so it takes the key, in order, without a name."
                        ))
                        .next(format!("Write `{written}(key)`")),
                    );
                    return failed(self);
                }
                if let Some(value) = args.first().and_then(ast::Arg::expr) {
                    let ty = self.infer(&value);
                    self.later_saved(&value, &ty, written, None);
                }
                (
                    Ty::Prim(Prim::Unit),
                    CallKind::Effect(written.to_string()),
                    Reach::Later(None),
                )
            }
        }
    }

    /// `later.run(after:, key:, run:)`.
    fn later_run(&mut self, call: &ast::CallExpr, written: &str) -> (Ty, CallKind, Reach) {
        let args = Self::arguments(call);
        let mut slots: Vec<Option<usize>> = Vec::new();
        let mut given: [Option<Expr>; 3] = [None, None, None];
        for arg in &args {
            let slot = match Self::arg_name(arg) {
                Some(name) => {
                    let found = PARAMS.iter().position(|param| *param == name);
                    if found.is_none()
                        && let Some(node) = arg.name()
                    {
                        let params: Vec<(String, Ty)> = PARAMS
                            .iter()
                            .map(|param| (param.to_string(), Ty::Error))
                            .collect();
                        let at = self.span(&node);
                        self.unknown_argument(written, &name, &params, at);
                    }
                    found
                }
                None => None,
            };
            match slot.and_then(|slot| given.get_mut(slot)) {
                Some(place) if place.is_none() => *place = arg.expr(),
                _ => {
                    if let Some(value) = arg.expr() {
                        self.infer(&value);
                    }
                }
            }
            slots.push(slot);
        }
        self.facts.slots.insert(node_key(call.syntax()), slots);
        let missing: Vec<&str> = [(0, "after:"), (2, "run:")]
            .into_iter()
            .filter(|(slot, _)| given[*slot].is_none())
            .map(|(_, name)| name)
            .collect();
        if !missing.is_empty() {
            let at = self.arg_list_span(call);
            let named = missing
                .iter()
                .map(|name| format!("`{name}`"))
                .collect::<Vec<_>>()
                .join(" or ");
            self.out.push(
                Diagnostic::new(&rule::LATER_RUN_INVALID, format!("`{written}` has no {named}"))
                    .at(at, "missing")
                    .reason(format!(
                        "`{written}` runs `run:`, one call of an action in this domain, `after:` that long; `key:` may name it."
                    ))
                    .next(format!("Write `{written}(after: 30m, run: <action>(...))`")),
            );
        }
        if let Some(after) = &given[0] {
            self.check(after, &Ty::Prim(Prim::Duration));
            let shown = tree::written(after.syntax());
            let at_most_zero = jadpo_std::Dur::parse(&shown).is_some_and(|dur| dur.millis <= 0)
                || shown
                    .strip_prefix('-')
                    .is_some_and(|rest| jadpo_std::Dur::parse(rest.trim()).is_some());
            if at_most_zero {
                let at = self.span(after);
                let now = given[2]
                    .as_ref()
                    .and_then(|run| match run {
                        Expr::CallExpr(inner) => match inner.expr() {
                            Some(Expr::NameRef(name)) => Some(text(&name)),
                            _ => None,
                        },
                        _ => None,
                    })
                    .map_or_else(String::new, |action| format!(", or call `{action}` now"));
                self.out.push(
                    Diagnostic::new(
                        &rule::LATER_AFTER_INVALID,
                        format!("`after: {shown}` isn't a time after the action"),
                    )
                    .at(at, "zero or less")
                    .reason("`after:` is how long after the asking action commits its run is due, a `Duration` above zero such as `30m`.")
                    .next(format!("Give `after:` the delay, such as `after: 30m`{now}")),
                );
            }
        }
        if let Some(key) = &given[1] {
            let ty = self.infer(key);
            self.later_saved(key, &ty, written, None);
        }
        let action = match &given[2] {
            Some(run) => self.later_action(run, written),
            None => None,
        };
        (
            Ty::Prim(Prim::Unit),
            CallKind::Effect(written.to_string()),
            Reach::Later(action),
        )
    }

    /// `run:`'s action, by its canonical name, once its call checks: one
    /// call of an action of this domain, whose arguments are saved.
    fn later_action(&mut self, run: &Expr, written: &str) -> Option<String> {
        let refused = |body: &mut Self, at: jadpo_diag::Span, label: &str, next: String| {
            body.out.push(
                Diagnostic::new(
                    &rule::LATER_RUN_INVALID,
                    format!("`{written}`'s `run:` isn't one call of an action"),
                )
                .at(at, label.to_string())
                .reason("`run:` runs later, after the action asking for it commits: it is one call of an action in this domain, `run: <action>(...)`, whose arguments are worked out now and saved with the run.")
                .next(next),
            );
        };
        let default_next =
            "Write `run: <action>(...)`, calling an action in this domain".to_string();
        let inner = match run {
            Expr::CallExpr(inner) => match inner.expr() {
                Some(Expr::NameRef(name)) => {
                    let callee = text(&name);
                    let declared = self
                        .symbols
                        .declared(&callee)
                        .iter()
                        .find(|symbol| symbol.library.is_none() && symbol.kind == ItemKind::Action)
                        .map(|symbol| symbol.ownership == *self.ownership);
                    match declared {
                        Some(true) => Some(inner.clone()),
                        Some(false) => {
                            let at = self.span(&name);
                            refused(self, at, "another domain's action", default_next);
                            None
                        }
                        None if self.callable_kind(&callee).is_some() => {
                            let at = self.span(&name);
                            refused(self, at, "not an action", default_next);
                            None
                        }
                        // An unknown name is reported where it is checked.
                        None => None,
                    }
                }
                _ => {
                    let at = self.span(run);
                    refused(self, at, "not a call of an action", default_next);
                    None
                }
            },
            // An action named without its call.
            Expr::NameRef(name)
                if self
                    .symbols
                    .declared(&text(name))
                    .iter()
                    .any(|symbol| symbol.library.is_none() && symbol.kind == ItemKind::Action) =>
            {
                let at = self.span(run);
                let shown = text(name);
                refused(
                    self,
                    at,
                    "not a call of an action",
                    format!("Write `run: {shown}()`, calling the action"),
                );
                return None;
            }
            _ => {
                let at = self.span(run);
                refused(self, at, "not a call of an action", default_next);
                None
            }
        };
        let Some(inner) = inner else {
            self.infer(run);
            return None;
        };
        // Its failures are the run's, which nothing here handles.
        self.handled.push(node_key(inner.syntax()));
        self.infer(run);
        let name = match self.facts.reaches.get(&node_key(inner.syntax())) {
            Some(Reach::Callable { name, .. }) => name.clone(),
            _ => return None,
        };
        let action = inner
            .expr()
            .map(|head| tree::written(head.syntax()))
            .unwrap_or_default();
        for arg in Self::arguments(&inner) {
            let Some(value) = arg.expr() else { continue };
            if let Some(ty) = self.facts.types.get(&node_key(value.syntax())).cloned() {
                self.later_saved(&value, &ty, written, Some(&action));
            }
        }
        Some(name)
    }

    /// A value saved with a later run, `run:`'s argument passed to `action`
    /// or the key: one with no stored form is refused, naming the value.
    fn later_saved(&mut self, value: &Expr, ty: &Ty, written: &str, action: Option<&str>) {
        if ty.has_error() {
            return;
        }
        let Some((offending, what)) =
            no_json_form(self.table, ty, &mut BTreeSet::new(), JsonUse::Store)
        else {
            return;
        };
        let shown = tree::written(value.syntax());
        let place = match action {
            Some(action) => format!("What `{written}` passes `{action}`"),
            None => format!("The key `{written}` is given"),
        };
        let held = if offending == ty.strip_nullable().to_string() {
            format!("`{shown}` is `{offending}`")
        } else {
            format!("`{shown}` holds `{offending}`")
        };
        let at = self.span(value);
        self.out.push(
            Diagnostic::new(
                &rule::LATER_NOT_STORABLE,
                format!("`{written}` can't save `{shown}`"),
            )
            .at(at, format!("`{offending}` has no stored form"))
            .reason(format!(
                "{place} is worked out now and saved with the run, as its type's JSON, so the run can start after a crash or a deploy; {held}, {what}."
            ))
            .next(format!(
                "Pass something an entity field could hold instead, such as the `id` that finds `{shown}`"
            )),
        );
    }
}
