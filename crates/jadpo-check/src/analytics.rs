//! Whether an app keeps analytics of itself (area 16, "Analytics"; chunk
//! AN1): `application { analytics: true }`, which `jadpo new` writes. An
//! app without the line keeps none, so taking a new Jadpo never starts an
//! existing app recording. This is the one place that is decided.

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, rule};
use jadpo_syntax::ast::AstNode;

use crate::emails::application;
use crate::tree::{name_text, node_span};
use crate::types::Const;

/// `analytics:` as read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Analytics {
    /// Whether it says `true`; an app that says nothing has none.
    pub on: bool,
    pub problems: Vec<Diagnostic>,
}

/// `application { analytics: }`.
#[salsa::tracked(returns(ref))]
pub fn analytics(db: &dyn Db, project: Project) -> Analytics {
    let mut out = Analytics::default();
    for (path, key, member) in application(db, project) {
        if name_text(&key).as_deref() != Some("analytics") {
            continue;
        }
        match member.value().map(|value| Const::from_expr(&value)) {
            Some(Const::Bool(on)) => out.on = on,
            _ => out.problems.push(
                Diagnostic::new(
                    &rule::ANALYTICS_INVALID,
                    "`analytics:` is `true` or `false`",
                )
                .at(
                    node_span(&path, member.syntax()),
                    "neither `true` nor `false`",
                )
                .reason("`analytics: true` has Jadpo count what your app answers, in your app's own database. There is nothing else to set here.")
                .next("Write `analytics: true`, or remove the line to keep none"),
            ),
        }
    }
    out
}

/// The database they are kept in: `None` for an app that keeps none, or that
/// has no database to keep them in.
pub fn store(db: &dyn Db, project: Project) -> Option<String> {
    if !analytics(db, project).on {
        return None;
    }
    crate::page_script::records_store(db, project)
}
