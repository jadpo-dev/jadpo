//! `audit: { retention: { after: } }` on an entity (area 16, "Audit
//! trail"; chunk B11): every change to one of its records is kept in its
//! history, written in the transaction that makes the change, and read
//! back with the generated `Entity.history(id)`. `retention:` says how
//! long each entry is kept, a `Duration` setting as area 15's periods
//! are, always counted from the entry's own time, so it names no
//! `since:`. Without it an entry is kept until its record is erased.
//!
//! Read once per entity by [`read`], once its fields are, into the
//! [`AuditModel`] the schema, the purge schedule, the graph, the plan and
//! the permissions report read. [`audit_problems`] is what only the
//! project's transitions show: a transition can't take the name of the
//! generated `history`. What a history keeps of a marked field, a `File`,
//! a field with its own retention, a person's record, a cascade's changes
//! and an erasure that keeps a record (chunk B16) is the plan's and the
//! runtime's to keep, as area 16 says, so none of them is refused.

use std::collections::BTreeSet;

use jadpo_db::{Db, File, ItemKind, Project, item_tree};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{self, AstNode, MemberItem};

use super::retention::{On, period};
use super::{EntityModel, entity_read};
use crate::lookups::Name;
use crate::tree::{self, node_span};
use crate::types::TypeView;

/// One entity's `audit:`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct AuditModel {
    /// How long each entry is kept; `None` keeps it until its record is
    /// erased.
    pub retention: Option<AuditRetention>,
}

/// `audit: { retention: { after: } }`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AuditRetention {
    /// As written: `config.audit_retention`.
    pub after_written: String,
    /// The `Duration` setting that gives the period.
    pub setting: String,
}

impl AuditModel {
    /// How the manifest and the editor show it: `kept after
    /// config.audit_retention`, or `kept until erased`.
    pub fn shown(&self) -> String {
        match &self.retention {
            Some(retention) => format!("kept after {}", retention.after_written),
            None => "kept until erased".to_string(),
        }
    }
}

const TAKES: &str = "`audit:` keeps a history of every change to the entity's records; its `retention:` says how long each entry is kept, `after:`, a `Duration` setting, counted from when the entry was written.";

/// Reads `audit: { ... }` on `entity`, whose fields are read already: its
/// model, and where its `retention:` is written when that reads cleanly.
pub(super) fn read(
    lookup: &dyn TypeView,
    settings: &dyn Fn(&str) -> Option<crate::config::SettingFact>,
    path: &str,
    entity: &EntityModel,
    member: &ast::Member,
    key_span: &Span,
    out: &mut Vec<Diagnostic>,
) -> Option<(AuditModel, Option<Span>)> {
    let Some(block) = member.block() else {
        let at = member
            .value()
            .map_or_else(|| key_span.clone(), |value| node_span(path, value.syntax()));
        out.push(
            Diagnostic::new(&rule::TYPE_SETTING_VALUE, "`audit:` takes `{ retention: }`")
                .at(at, "not an audit block")
                .reason(TAKES)
                .next("Write `audit: { retention: { after: config.<setting> } }`, or `audit: {}` to keep entries until their record is erased"),
        );
        return None;
    };
    let mut model = AuditModel::default();
    let mut retention_span = None;
    let mut seen: Vec<(String, Span)> = Vec::new();
    for (word, span, item) in parts(path, &block) {
        if repeated(&mut seen, &word, &span, "an audit", out) {
            continue;
        }
        match (&item, word.as_str()) {
            (MemberItem::Member(found), "retention") => {
                let read = retention(lookup, settings, path, entity, found, &span, out);
                if read.is_some() {
                    retention_span = Some(span);
                }
                model.retention = read;
            }
            _ => unknown(&word, span, &["retention"], "`audit:`", out),
        }
    }
    Some((model, retention_span))
}

/// `audit: { retention: { after: } }`'s period, read as area 15's are.
fn retention(
    lookup: &dyn TypeView,
    settings: &dyn Fn(&str) -> Option<crate::config::SettingFact>,
    path: &str,
    entity: &EntityModel,
    member: &ast::Member,
    key_span: &Span,
    out: &mut Vec<Diagnostic>,
) -> Option<AuditRetention> {
    let Some(block) = member.block() else {
        let at = member
            .value()
            .map_or_else(|| key_span.clone(), |value| node_span(path, value.syntax()));
        out.push(
            Diagnostic::new(
                &rule::TYPE_SETTING_VALUE,
                "An audit's `retention:` takes `{ after: }`",
            )
            .at(at, "not a retention block")
            .reason(TAKES)
            .next("Write `retention: { after: config.<setting> }`"),
        );
        return None;
    };
    let mut after = None;
    let mut seen: Vec<(String, Span)> = Vec::new();
    for (word, span, item) in parts(path, &block) {
        if repeated(&mut seen, &word, &span, "a retention", out) {
            continue;
        }
        match (&item, word.as_str()) {
            (MemberItem::Member(found), "after") => after = Some(found.clone()),
            (MemberItem::Member(found), "since") => {
                let removal = tree::removal(path, found);
                out.push(
                    Diagnostic::new(
                        &rule::TYPE_UNKNOWN_SETTING,
                        "An audit's retention counts from each entry's own time",
                    )
                    .at(span, "not a part of an audit's `retention:`")
                    .reason("Each entry of a history is kept for `after:` from when it was written, so an audit's `retention:` names no `since:` field.")
                    .next("Remove `since:`")
                    .edit(removal, ""),
                );
            }
            _ => unknown(&word, span, &["after"], "an audit's `retention:`", out),
        }
    }
    let Some(after) = after else {
        out.push(
            Diagnostic::new(
                &rule::DATA_RETENTION_PERIOD,
                "The retention has no `after:`",
            )
            .at(key_span.clone(), "no `after:`")
            .reason(TAKES)
            .next(format!(
                "Add `after: config.{}_audit_retention`, a `Duration` setting in `config.jadpo`",
                crate::case::to_snake(&entity.name)
            )),
        );
        return None;
    };
    let (after_written, setting) =
        period(lookup, settings, path, &entity.name, On::Audit, &after, out)?;
    Some(AuditRetention {
        after_written,
        setting,
    })
}

/// A block's parts, each by its word and where it is written.
fn parts(path: &str, block: &ast::MemberList) -> Vec<(String, Span, MemberItem)> {
    let mut out = Vec::new();
    for item in block.member_items() {
        let (word, node) = match &item {
            MemberItem::Member(found) => match found.member_key() {
                Some(key) => (tree::written(key.syntax()), key.syntax().clone()),
                None => continue,
            },
            MemberItem::Elision(_) => continue,
            other => (tree::written(other.syntax()), other.syntax().clone()),
        };
        out.push((word, node_span(path, &node), item));
    }
    out
}

/// Whether `word` was given already, reporting it if so.
fn repeated(
    seen: &mut Vec<(String, Span)>,
    word: &str,
    span: &Span,
    what: &str,
    out: &mut Vec<Diagnostic>,
) -> bool {
    if let Some((_, first)) = seen.iter().find(|(name, _)| name == word) {
        out.push(
            Diagnostic::new(
                &rule::TYPE_CONSTRAINT_REPEATED,
                format!("`{word}` is given twice"),
            )
            .at(span.clone(), "given again")
            .also(first.clone(), "first given here")
            .reason(format!(
                "Each part of {what} is given once, so there is never a question of which counts."
            ))
            .next(format!("Remove one `{word}:`")),
        );
        return true;
    }
    seen.push((word.to_string(), span.clone()));
    false
}

fn unknown(word: &str, span: Span, takes: &[&str], what: &str, out: &mut Vec<Diagnostic>) {
    let near = nearest(word, takes.iter().copied());
    let problem = Diagnostic::new(
        &rule::TYPE_UNKNOWN_SETTING,
        format!("`{word}` isn't part of {what}"),
    )
    .at(span.clone(), format!("not a part of {what}"))
    .reason(match near {
        Some(near) => format!("{TAKES} Did you mean `{near}`?"),
        None => TAKES.to_string(),
    });
    out.push(match near {
        Some(near) => problem.next(format!("Use `{near}`")).edit(span, near),
        None => problem.next(format!("Remove `{word}` from {what}")),
    });
}

/// Area 16's audit problems in one file that only the whole data model
/// shows, for each entity it declares with an `audit:`: a transition that
/// takes the name of its generated `history`.
#[salsa::tracked(returns(ref))]
pub fn audit_problems(db: &dyn Db, project: Project, file: File) -> Vec<Diagnostic> {
    let path = file.path(db);
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for item in &item_tree(db, file).items {
        if item.kind != ItemKind::Entity || !seen.insert(item.name.as_str()) {
            continue;
        }
        let Some(read) = entity_read(db, project, Name::new(db, item.name.clone())) else {
            continue;
        };
        let entity = &read.model;
        let (true, Some(span)) = (
            entity.path == *path && entity.audit.is_some(),
            read.spans.audit.as_ref(),
        ) else {
            continue;
        };
        let name = &entity.name;
        // Its generated `history` takes the name, as a person's `erase`
        // does.
        if entity
            .lifecycle
            .as_ref()
            .is_some_and(|lifecycle| lifecycle.transition(jadpo_std::audit::HISTORY).is_some())
        {
            out.push(
                Diagnostic::new(
                    &rule::DATA_LIFECYCLE_TRANSITION_NAME,
                    "A transition can't be called `history`",
                )
                .at(span.clone(), "keeps a history")
                .reason(format!(
                    "`{name}` is audited, and `{name}.history` is the query the audit trail generates for it, so a transition can't take its name."
                ))
                .next("Rename the transition"),
            );
        }
    }
    out
}
