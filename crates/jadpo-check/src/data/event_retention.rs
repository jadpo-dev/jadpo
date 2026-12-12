//! `retention:` on an event's or an email's field (area 15, "On a field";
//! area 12, "Where the event is kept"; area 16, "Email"; chunk P13): the
//! value is replaced with `none` in every copy Jadpo keeps once its time
//! is up, the event's or email's outbox row and a parked queue message
//! holding it, and the event or email itself stays. It is read as an
//! entity's field's is ([`super::retention::read`]): `after:` a `Duration`
//! setting, `since:` one of the event's or email's own `Instant` fields,
//! and the field one that can be `none` (`data.retention_field_required`),
//! so a delivery still waiting reads `none`. Each event or email type with
//! one gets a built-in purge schedule of its own (area 12, "The purge
//! schedule"), which `jadpo_plan` gives the statements.
//!
//! A package's event is the package's, and how long an app keeps what it
//! received is the app's to say, so `retention:` there is refused where it
//! is written ([`crate::types`]).

use std::sync::Arc;

use jadpo_db::{Db, File, Project, location};
use jadpo_diag::{Diagnostic, Span, rule};
use jadpo_graph::{Key, Kind};
use jadpo_syntax::ast::{AstNode, Decl, Expr, MemberItem};

use super::retention::{HeldField, Holder, On, RetentionModel};
use crate::lookups::Lookup;
use crate::tree::{self, node_span};
use crate::types::{FieldsBase, Line, ShapeKind, TypeView};

/// One `retention:` on an event's or an email's field that reads cleanly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventRetention {
    /// The event or email type, as declared: `VisitorArrived`.
    pub host: String,
    /// Its identity key, which each of its outbox rows names.
    pub key: Key,
    /// Whether it is an email (`EmailMessage`) rather than an event.
    pub email: bool,
    /// Its project-relative file.
    pub path: String,
    /// The field it is on, by name, as its payload names it.
    pub field: String,
    /// The field's key.
    pub field_key: Key,
    pub retention: RetentionModel,
    /// Where `retention` is written.
    pub span: Span,
}

impl EventRetention {
    /// What its purge schedule runs, by name: the type's identity, its
    /// born name, so two domains' events of one name never share one
    /// (`club.VisitorArrived`).
    pub fn target(&self) -> &str {
        self.key.name()
    }
}

/// What one file's event and email types hold of retention.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventRetentionsRead {
    pub kept: Vec<EventRetention>,
    pub problems: Vec<Diagnostic>,
}

/// Each `retention:` on a field of an event or an email `file` declares,
/// read and checked.
#[salsa::tracked(returns(ref))]
pub fn event_retentions_in(db: &dyn Db, project: Project, file: File) -> EventRetentionsRead {
    let mut out = EventRetentionsRead::default();
    // A package's own events are refused where `retention:` is written.
    if location(db, project, file).ownership.package().is_some() {
        return out;
    }
    let Some(source) = tree::source(db, file) else {
        return out;
    };
    let path = file.path(db).clone();
    let lookup = Lookup::for_file(db, project, file);
    let settings = |name: &str| lookup.setting(name).cloned();
    for decl in source.decls() {
        let Decl::TypeDecl(declared) = &decl else {
            continue;
        };
        let Some(shape) = crate::types::shape(&decl) else {
            continue;
        };
        let ShapeKind::Fields {
            base: base @ (FieldsBase::Event | FieldsBase::EmailMessage),
            lines,
        } = &shape.kind
        else {
            continue;
        };
        let host = lookup.canonical(&shape.name);
        let items: Vec<MemberItem> = declared
            .member_list()
            .iter()
            .flat_map(|list| list.member_items())
            .collect();
        let mut holder: Option<Holder> = None;
        for (at, line) in lines.iter().enumerate() {
            let Line::Field {
                name,
                settings: written,
                ..
            } = line
            else {
                continue;
            };
            if !written.iter().any(|(key, _)| key == "retention") {
                continue;
            }
            let Some(MemberItem::Member(member)) = items.get(at) else {
                continue;
            };
            // The field's settings block: `IpAddress? { retention: ... }`.
            let block = match member.value() {
                Some(Expr::RecordExpr(record)) => record.member_list(),
                _ => None,
            };
            let Some((key, setting)) = tree::members(block)
                .into_iter()
                .find(|(key, _)| tree::name_text(key).as_deref() == Some("retention"))
            else {
                continue;
            };
            let key_span = node_span(&path, key.syntax());
            let holder = holder.get_or_insert_with(|| fields_of(&lookup, &host));
            let read = super::retention::read(
                &lookup,
                &settings,
                &path,
                holder,
                On::Field(name),
                &setting,
                &key_span,
                &mut out.problems,
            );
            let kept = can_be_none(&lookup, &host, name, *base, &key_span, &mut out.problems);
            let (Some(retention), true) = (read, kept) else {
                continue;
            };
            let key = Key::new(Kind::Type, &crate::graph::type_born(&lookup, &host));
            out.kept.push(EventRetention {
                host: shape.name.clone(),
                key,
                email: *base == FieldsBase::EmailMessage,
                path: path.clone(),
                field: name.clone(),
                field_key: crate::graph::field_key(&lookup, &host, std::slice::from_ref(name)),
                retention,
                span: key_span,
            });
        }
    }
    out
}

/// Every `retention:` on an event's or an email's field that reads
/// cleanly, in the project's file order.
#[salsa::tracked(returns(ref))]
pub fn event_retentions(db: &dyn Db, project: Project) -> Arc<Vec<EventRetention>> {
    Arc::new(
        project
            .files(db)
            .iter()
            .flat_map(|&file| event_retentions_in(db, project, file).kept.iter().cloned())
            .collect(),
    )
}

/// Each event or email type with a field's retention, once, in the order
/// [`event_retentions`] first names it, with where its first is written.
pub fn retained_types(db: &dyn Db, project: Project) -> Vec<&EventRetention> {
    let mut out: Vec<&EventRetention> = Vec::new();
    for found in event_retentions(db, project).iter() {
        if !out.iter().any(|seen| seen.key == found.key) {
            out.push(found);
        }
    }
    out
}

/// The fields of `host`, as its retention's `since:` reads them.
fn fields_of(lookup: &dyn TypeView, host: &str) -> Holder {
    let fields = lookup.fields(host).unwrap_or_default();
    Holder {
        name: crate::types::shown(host).to_string(),
        fields: fields
            .iter()
            .map(|field| HeldField {
                name: field.name.clone(),
                ty: field.declared.strip_nullable().clone(),
                shown: field.declared.strip_nullable().clone(),
                error: field.declared.has_error(),
                sealed: false,
            })
            .collect(),
    }
}

/// `data.retention_field_required`: a retention clears the value to
/// `none`, so the field must be one that can be.
fn can_be_none(
    lookup: &dyn TypeView,
    host: &str,
    field: &str,
    base: FieldsBase,
    key_span: &Span,
    out: &mut Vec<Diagnostic>,
) -> bool {
    let Some(found) = lookup.field(host, std::slice::from_ref(&field.to_string())) else {
        return false;
    };
    if found.declared.has_error() {
        return false;
    }
    if matches!(found.declared, crate::types::Ty::Nullable(_)) {
        return true;
    }
    let shown = crate::types::shown(host);
    let ty = found.declared.strip_nullable();
    let what = if base == FieldsBase::EmailMessage {
        "an email"
    } else {
        "an event"
    };
    out.push(
        Diagnostic::new(
            &rule::DATA_RETENTION_FIELD_REQUIRED,
            format!("`{shown}.{field}` can't be cleared"),
        )
        .at(key_span.clone(), "on a field that can't be `none`")
        .reason(format!(
            "A field's `retention:` replaces its value with `none` in every copy Jadpo keeps of {what} once its time is up, and a delivery still waiting reads it as `none`, which only an optional field (`{ty}?`) can be."
        ))
        .next(format!("Make it `{ty}?`")),
    );
    false
}

/// The problems of the retentions on `file`'s events' and emails' fields.
pub fn event_retention_problems(db: &dyn Db, project: Project, file: File) -> &[Diagnostic] {
    &event_retentions_in(db, project, file).problems
}
