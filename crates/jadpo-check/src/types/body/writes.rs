//! An entity's operations in a body (area 6, "The operations every entity
//! gets"): `Entity.get(id)` reads one record or fails with the entity's
//! not-found failure; `create`, `update` and `delete` write, each with a
//! block saying what it changes and how its refusals map. A query or `get`
//! inside a `for` loop is refused (area 6, "Reading in a loop"); the
//! lifecycle's transitions come with chunk 3.4.
//!
//! What a write can fail with is known here (area 6, "When a write is
//! refused"): an `update` or `delete` by `id` finds no record; a reference
//! names a record that isn't there, unless its value is read from a
//! record loaded earlier, which holds; and each unique rule and
//! restricting reference it can break, which its `conflict:` maps, keyed
//! by the rule, with no catch-all.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::ItemKind;
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_std::write::WriteOp;
use jadpo_syntax::ast::{self, AstNode, Expr, MemberItem};
use jadpo_syntax::{SyntaxKind, SyntaxNode};

use super::super::shape::FieldsBase;
use super::super::table::{Def, FieldDef};
use super::super::ty::{Prim, Ty};
use super::facts::Reach;
use super::failing::Arm;
use super::{Body, Fallible, LocalKind, did_you_mean, node_key, text};
use crate::data::{TransitionRule, WriteRules};
use crate::tree::{self, dotted};

/// What the walk decided about one write, for its typed form.
#[derive(Clone, Debug)]
pub(crate) struct WriteFact {
    pub entity: String,
    pub op: WriteOp,
    /// The lifecycle transition it runs: a transition's own operation, or
    /// a `delete` of an entity whose lifecycle has a `delete` transition.
    pub transition: Option<String>,
    /// An `update` or `delete` naming its record by `id`.
    pub by_id: bool,
    /// The block after the write.
    pub block: Option<ast::MemberList>,
    /// The `conflict:` arms that map a rule the write can break: each
    /// arm's member, the rule and the failure.
    pub arms: Vec<(ast::Member, Breach, String)>,
    /// Each reference whose value may name a record that isn't there, with
    /// that entity's not-found failure.
    pub missing: Vec<(String, String)>,
    /// By `id`: the entity's not-found failure.
    pub not_found: Option<String>,
    pub fallible: Fallible,
    /// A person's erasure, `User.erase(user_id)` (area 15; chunk P3): a
    /// `delete` of the person's record by `id`, as policy sees it, which
    /// decides what happens to every record of theirs too.
    pub erase: bool,
    /// Whether it attaches an upload: a `FileUpload` set on a `File`
    /// field, checked with the store before the write (area 16,
    /// "Uploading").
    pub attaches: bool,
    /// Whether its `expected_version:` reads, compared with the entity's
    /// `RecordVersion` in its statement (chunk Q16).
    pub expected_version: bool,
}

/// Whether `ty` is a `FileUpload`.
fn is_upload(ty: &Ty) -> bool {
    matches!(ty, Ty::Opaque(name, _) if name == jadpo_std::files::FILE_UPLOAD)
}

/// `field` as a write's `set:` and `patch:` see it: a `File` field takes a
/// stored file or a finished upload (area 16, "Uploading").
pub(super) fn attachable(mut field: FieldDef) -> FieldDef {
    if matches!(field.declared.strip_nullable(), Ty::Opaque(name, _) if name == jadpo_std::files::FILE)
    {
        let nullable = matches!(field.declared, Ty::Nullable(_));
        let wanted = Ty::Opaque(super::ATTACHED.to_string(), Vec::new());
        field.declared = if nullable { wanted.nullable() } else { wanted };
    }
    field
}

/// A rule a write can break (area 6, "When a write is refused").
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Breach {
    /// A unique rule: a field's own (`User.email`, `field`) or a named one
    /// (`Project.name_per_owner`).
    Unique {
        entity: String,
        name: String,
        field: bool,
    },
    /// A reference that refuses a delete: `Todo.project_id`.
    Reference { entity: String, field: String },
    /// A lifecycle transition whose `when:` doesn't hold: `Loan.check_in`
    /// (area 5, "Lifecycle"; chosen in chunk 3.4).
    Transition { entity: String, name: String },
    /// A record whose version isn't the one `expected_version:` gives:
    /// `Todo.version` (area 6, "A change made from an old copy"; chunk
    /// Q16).
    Version { entity: String, field: String },
    /// A rule across the entity's fields the values a write gives don't
    /// prove: `Booking.ends_after_start` (area 5, "Rules across an
    /// entity's fields"; chunk Q14).
    Rule { entity: String, name: String },
    /// A total's bound, which a record added to what it counts can pass:
    /// `Project.todo_count` (area 5, "Totals the runtime keeps"; chunk
    /// Q17). Its entity is the one the total is kept on.
    Total { entity: String, field: String },
}

impl Breach {
    /// As a `conflict:` arm writes it: `Project.name_per_owner`.
    pub fn written(&self) -> String {
        match self {
            Breach::Unique { entity, name, .. } => format!("{entity}.{name}"),
            Breach::Reference { entity, field } => format!("{entity}.{field}"),
            Breach::Transition { entity, name } => format!("{entity}.{name}"),
            Breach::Version { entity, field } => format!("{entity}.{field}"),
            Breach::Rule { entity, name } => format!("{entity}.{name}"),
            Breach::Total { entity, field } => format!("{entity}.{field}"),
        }
    }

    /// The entity whose rule it is.
    pub fn holder(&self) -> &str {
        match self {
            Breach::Unique { entity, .. }
            | Breach::Reference { entity, .. }
            | Breach::Transition { entity, .. }
            | Breach::Version { entity, .. } => entity,
            Breach::Rule { entity, .. } | Breach::Total { entity, .. } => entity,
        }
    }
}

/// The sections each write takes, in the order a reader meets them: a
/// lifecycle transition's changes are fixed in the lifecycle, so it takes
/// only `conflict:`.
fn sections(op: WriteOp, transition: bool) -> &'static [&'static str] {
    match op {
        _ if transition => &["expected_version", "conflict"],
        WriteOp::Create => &["set", "conflict"],
        WriteOp::Update => &[
            "expected_version",
            "set",
            "patch",
            "when_supplied",
            "conflict",
        ],
        WriteOp::Delete => &["expected_version", "conflict"],
    }
}

/// "`set:` and `conflict:`".
fn sections_list(op: WriteOp, transition: bool) -> String {
    let listed: Vec<String> = sections(op, transition)
        .iter()
        .map(|s| format!("`{s}:`"))
        .collect();
    crate::and_list(&listed)
}

/// The fields a write sets, with where.
struct Sets {
    /// Each field set in `set:`, `patch:` or `when_supplied:`.
    fields: BTreeSet<String>,
}

impl Body<'_> {
    // --- history ------------------------------------------------------------

    /// `Entity.history(id)` and `Entity.history(id, after: cursor)` (area
    /// 16, "Audit trail"; chunk B11): a page of an audited record's
    /// entries, newest first.
    pub(super) fn entity_history(&mut self, entity: &str, call: &ast::CallExpr, span: Span) -> Ty {
        let written = format!("{entity}.{}", jadpo_std::audit::HISTORY);
        self.read_in_loop(span.clone(), &written);
        let audited = self
            .writes
            .write_rules(entity)
            .is_some_and(|rules| rules.audited);
        if !audited {
            self.args_only(call);
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_UNKNOWN_CALLEE,
                    format!("`{entity}` keeps no history"),
                )
                .at(span, "not audited")
                .reason(format!(
                    "`{written}` reads the history of changes an entity's `audit:` keeps (Built-in services, \"Audit trail\"), and `{entity}` has no `audit:`."
                ))
                .next(format!(
                    "Give `{entity}` an `audit:` section to keep a history of its changes"
                )),
            );
            return Ty::Error;
        }
        let id = Ty::Field(entity.to_string(), vec!["id".to_string()]);
        let args = Self::arguments(call);
        let after = args.get(1);
        let fits = match args.as_slice() {
            [_] => true,
            [_, after] => Self::arg_name(after).as_deref() == Some("after"),
            _ => false,
        };
        if !fits || args.first().is_some_and(|arg| arg.name().is_some()) {
            self.args_only(call);
            let snake = crate::case::to_snake(entity);
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_ARGUMENT_COUNT,
                    format!("`{written}` takes a record's `id` and, for a later page, `after:`"),
                )
                .at(self.span(call), "an `id`, then `after:`")
                .reason(format!(
                    "`{written}` reads one page of the history of the `{entity}` with the `{entity}.id` it is given, newest first; the page's `next`, given back as `after:`, reads the page after it."
                ))
                .next(format!(
                    "Call `{written}({snake}_id)`, or `{written}({snake}_id, after: page.next)`"
                )),
            );
            return Ty::Error;
        }
        if let Some(value) = args.first().and_then(|arg| arg.expr()) {
            self.check(&value, &id);
        }
        if let Some(value) = after.and_then(|arg| arg.expr()) {
            self.check(&value, &Ty::Prim(crate::types::Prim::PageCursor).nullable());
        }
        Ty::Opaque(
            super::expr::PAGE.to_string(),
            vec![Ty::Opaque(
                jadpo_std::audit::AUDIT_ENTRY.to_string(),
                Vec::new(),
            )],
        )
    }

    // --- get ----------------------------------------------------------------

    /// `Entity.get(id)`: its type, and whether it can be called.
    pub(super) fn entity_get(&mut self, entity: &str, call: &ast::CallExpr, span: Span) -> Ty {
        let written = format!("{entity}.get");
        self.read_in_loop(span.clone(), &written);
        let id = Ty::Field(entity.to_string(), vec!["id".to_string()]);
        let args = Self::arguments(call);
        match args.as_slice() {
            [arg] => {
                if let Some(value) = arg.expr() {
                    self.check(&value, &id);
                }
            }
            _ => {
                self.args_only(call);
                self.argument_count(call, &written, entity, args.len());
                return Ty::Error;
            }
        }
        self.not_found_of(entity, span, &written);
        Ty::Named(entity.to_string())
    }

    /// `Entity.lookup(email: x)` (area 15, "Looking up one person by
    /// email"; chunk 10.13b): one record found by an exact match on a
    /// field that is `unique: true` and built on `Email`, or `none`; only
    /// in an action. Its one argument is named for the field it finds by.
    /// The field it finds by, when the call reads cleanly; the action's
    /// own permission check before it is policy's
    /// (`policy.lookup_unchecked`), as is a tenant's entity, whose unique
    /// rule holds only within each tenant.
    pub(super) fn entity_lookup(
        &mut self,
        entity: &str,
        call: &ast::CallExpr,
        span: Span,
    ) -> (Ty, Option<String>) {
        let written = format!("{entity}.{}", jadpo_std::read::LOOKUP);
        let found = Ty::Nullable(Box::new(Ty::Named(entity.to_string())));
        if self.context != super::Context::Action {
            let who = super::capital(self.context.with_a());
            self.args_only(call);
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_LOOKUP_CONTEXT,
                    format!("{who} can't call `{written}`"),
                )
                .at(span, "outside an action")
                .reason(format!(
                    "`{written}` finds one person by their exact email address behind the permission check of the action that calls it, so only an action calls it, never a function, a query, a test or a schedule's code."
                ))
                .next(format!(
                    "Call `{written}` in an action listed under `policy {{ actions: }}`, and call that action from here"
                )),
            );
            return (found, None);
        }
        self.read_in_loop(span.clone(), &written);
        let args = Self::arguments(call);
        let named = match args.as_slice() {
            [arg] => Self::arg_name(arg).zip(arg.expr()),
            _ => None,
        };
        let Some((field, value)) = named else {
            self.args_only(call);
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_ARGUMENT_COUNT,
                    format!("`{written}` takes one argument, named for the field it finds by"),
                )
                .at(self.span(call), "one named argument")
                .reason(format!(
                    "`{written}(<field>: address)` finds the one `{entity}` whose `<field>`, `unique: true` and built on `Email`, is exactly `address`."
                ))
                .next(format!("Call `{written}(email: address)`, naming the field")),
            );
            return (found, None);
        };
        let fields: Vec<String> = self
            .table
            .fields(entity)
            .unwrap_or(&[])
            .iter()
            .map(|field| field.name.clone())
            .collect();
        if !fields.contains(&field) {
            let defs = self.table.fields(entity).unwrap_or(&[]).to_vec();
            let at = args
                .first()
                .and_then(|arg| arg.name())
                .map_or_else(|| self.span(call), |name| self.span(&name));
            self.unknown_field(entity, &field, &defs, at, false);
            self.infer(&value);
            return (found, None);
        }
        let ty = self.table.field_type(entity, std::slice::from_ref(&field));
        let at = args
            .first()
            .and_then(|arg| arg.name())
            .map_or_else(|| self.span(call), |name| self.span(&name));
        if self.table.base_prim(&ty) != Some(Prim::Email) {
            let ty = self
                .table
                .field(entity, std::slice::from_ref(&field))
                .map_or(ty, |found| found.declared.clone());
            self.infer(&value);
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_LOOKUP_NOT_EMAIL,
                    format!("`{written}` finds by `{field}`, which isn't built on `Email`"),
                )
                .at(at, format!("`{ty}`"))
                .reason(format!(
                    "A lookup finds one person by their exact email address, the one thing about them a person is given to find them by. Any other field would let an action find records by what they hold. `{entity}.{field}` is `{ty}`."
                ))
                .next(format!(
                    "Find the `{entity}` by a field built on `Email`, or by its `id` with `{entity}.get`"
                )),
            );
            return (found, None);
        }
        let unique = self.writes.write_rules(entity).is_some_and(|rules| {
            rules
                .unique
                .iter()
                .any(|rule| rule.field && rule.fields == [field.clone()])
        });
        if !unique {
            self.infer(&value);
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_LOOKUP_NOT_UNIQUE,
                    format!("`{written}` finds by `{field}`, which isn't `unique: true`"),
                )
                .at(at, "not unique")
                .reason(format!(
                    "A lookup gives one record or none. Without `unique: true` several `{entity}` records could hold one address, and which came back would show more than one person's."
                ))
                .next_for(
                    format!("Make `{entity}.{field}` `unique: true`, if one address is one person's"),
                    jadpo_diag::Decider::Human,
                ),
            );
            return (found, None);
        }
        let key = Ty::Field(entity.to_string(), vec![field.clone()]);
        self.check(&value, &key);
        (found, Some(field))
    }

    /// `Entity.redeem(token)` (area 9, "Joining by an invitation"; chunk
    /// F3): for an entity with `invitation:`, deletes the record whose
    /// token's digest matches and hasn't expired and gives it back, or
    /// fails with the entity's not-found failure; only in an action. Its
    /// one argument is the token, text.
    pub(super) fn entity_redeem(&mut self, entity: &str, call: &ast::CallExpr, span: Span) -> Ty {
        let written = format!("{entity}.{}", crate::policy::invitations::REDEEM);
        if !crate::policy::invitations::declares(self.db, self.project, entity) {
            self.args_only(call);
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_UNKNOWN_CALLEE,
                    format!("`{entity}` has no operation `redeem`"),
                )
                .at(span, "not an invitation")
                .reason(format!(
                    "`redeem` is the operation generated for an entity with an `invitation:` section: it uses one invitation's token to join its tenant. `{entity}` has no `invitation:`, so it has `get`, `create`, `update` and `delete`, with one more for each transition its lifecycle names."
                ))
                .next(format!(
                    "Redeem an invitation entity's token, or give `{entity}` an `invitation:` if each record is an invitation"
                )),
            );
            return Ty::Error;
        }
        let redeemed = Ty::Named(entity.to_string());
        if self.context != super::Context::Action {
            let who = super::capital(self.context.with_a());
            self.args_only(call);
            self.out.push(
                Diagnostic::new(
                    &rule::TYPE_REDEEM_CONTEXT,
                    format!("{who} can't call `{written}`"),
                )
                .at(span, "outside an action")
                .reason(format!(
                    "`{written}` uses an invitation once, for the person signed in who holds its token, and the membership it lets in is created in the same action, so only an action calls it, never a function, a query, a test or a schedule's code."
                ))
                .next(format!(
                    "Call `{written}` in an action that creates the membership, and call that action from here"
                )),
            );
            return redeemed;
        }
        self.read_in_loop(span.clone(), &written);
        let args = Self::arguments(call);
        match args.as_slice() {
            [arg] if arg.name().is_none() => {
                if let Some(value) = arg.expr() {
                    // Any text: the token, of whatever type the app gave it.
                    let given = self.infer(&value);
                    if !matches!(given, Ty::Error)
                        && self.table.base_prim(&given) != Some(Prim::Text)
                    {
                        self.check(&value, &Ty::Prim(Prim::Text));
                    }
                }
            }
            _ => {
                self.args_only(call);
                self.out.push(
                    Diagnostic::new(
                        &rule::TYPE_ARGUMENT_COUNT,
                        format!("`{written}` takes one argument, the token"),
                    )
                    .at(self.span(call), "the token")
                    .reason(format!(
                        "`{written}(token)` uses the `{entity}` whose token's digest is `hash.sha256(token)`, if it hasn't expired."
                    ))
                    .next(format!("Call `{written}(token)`")),
                );
                return redeemed;
            }
        }
        self.not_found_of(entity, span, &written);
        redeemed
    }

    fn argument_count(&mut self, call: &ast::CallExpr, written: &str, entity: &str, given: usize) {
        let snake = crate::case::to_snake(entity);
        self.out.push(
            Diagnostic::new(
                &rule::TYPE_ARGUMENT_COUNT,
                format!("`{written}` takes one argument, and {given} given"),
            )
            .at(self.span(call), "one argument")
            .reason(if written.ends_with(".get") {
                format!("`{written}` reads the one record with the `{entity}.id` it is given.")
            } else {
                format!(
                    "`{written}` takes the `{entity}` loaded earlier in the action, or its `{entity}.id`."
                )
            })
            .next(if written.ends_with(".get") {
                format!("Call `{written}({snake}_id)`")
            } else {
                format!("Call `{written}({snake})`")
            }),
        );
    }

    /// `<Entity>NotFound`: the domain's failure of that name, or the one
    /// the compiler provides when it declares none (area 6, "Write failures"). A
    /// read or write fills each of its fields typed `<Entity>.id` with the
    /// `id` it looked for; a declared one with other fields can't be
    /// raised yet.
    pub(super) fn not_found_of(&mut self, entity: &str, span: Span, written: &str) -> String {
        let missing = format!("{entity}NotFound");
        let id = Ty::Field(entity.to_string(), vec!["id".to_string()]);
        let unfilled: Vec<String> = self
            .table
            .fields(&missing)
            .unwrap_or(&[])
            .iter()
            .filter(|field| !self.table.assignable(&id, field.declared.strip_nullable()))
            .map(|field| format!("`{}`", field.name))
            .collect();
        if !unfilled.is_empty() {
            self.out.push(
                Diagnostic::new(
                    &rule::TOOLCHAIN_NOT_BUILT_YET,
                    format!("`{written}` can't fill {} of `{missing}`", crate::and_list(&unfilled)),
                )
                .at(span, "fields it can't fill")
                .reason(format!(
                    "`{written}` raises `{missing}` with the `{entity}.id` it looked for in each field of that type; filling other fields isn't built."
                ))
                .next(format!(
                    "Give `{missing}` only fields typed `{entity}.id`, or read with a query whose `missing:` fills them"
                )),
            );
        }
        missing
    }

    /// A read inside a `for` loop reads once per item (area 6, "Reads in loops").
    pub(super) fn read_in_loop(&mut self, span: Span, written: &str) {
        if self.loops == 0 {
            return;
        }
        self.out.push(
            Diagnostic::new(
                &rule::DATA_READ_IN_LOOP,
                format!("`{written}` reads once for every item of the loop"),
            )
            .at(span, "inside `for`")
            .reason("A read inside a loop makes one database query per item. Read the whole set with one query, testing the field with `in` a list of the values, before the loop.")
            .next("Read the records with one query using `in` before the loop"),
        );
    }

    // --- finding writes ---------------------------------------------------

    /// `X.update(...)` or `X.delete(...)` where `X` names a type: the type
    /// and the operation, whether or not `X` is an entity.
    pub(super) fn write_call(&self, call: &ast::CallExpr) -> Option<(String, WriteOp)> {
        let callee = call.expr()?;
        let (first, rest) = dotted(&callee)?;
        let [operation] = rest.as_slice() else {
            return None;
        };
        let head = text(&first);
        if !crate::case::starts_upper(&head) || self.is_local(&head) {
            return None;
        }
        let op = match text(operation).as_str() {
            "update" => WriteOp::Update,
            "delete" => WriteOp::Delete,
            // A person's erasure deletes their record (area 15; chunk P3),
            // and a block after it is its own, which it refuses.
            crate::resolve::ERASE
                if self.callable_kind(&head) == Some(ItemKind::Entity)
                    && self
                        .writes
                        .write_rules(&head)
                        .is_some_and(|rules| rules.person) =>
            {
                WriteOp::Delete
            }
            // A lifecycle transition is an update of the fields it sets.
            name if self.callable_kind(&head) == Some(ItemKind::Entity)
                && self
                    .writes
                    .write_rules(&head)
                    .is_some_and(|rules| rules.transition(name).is_some()) =>
            {
                WriteOp::Update
            }
            _ => return None,
        };
        // `Todo.update(value)` builds a field called `update`.
        if self
            .table
            .field(&head, &rest.iter().map(text).collect::<Vec<_>>())
            .is_some()
        {
            return None;
        }
        let entity = self.callable_kind(&head) == Some(ItemKind::Entity);
        (entity || self.table.def(&head).is_some()).then_some((head, op))
    }

    /// `Draft.create`, `Draft.update` or `Draft.delete` where `Draft` is a
    /// type but not an entity.
    pub(super) fn write_not_entity(&mut self, name: &str, op: WriteOp, span: Span) {
        let kind = match self.table.def(name) {
            Some(Def::Fields { base, .. }) => match base {
                FieldsBase::Input => "input",
                FieldsBase::Output => "output",
                FieldsBase::Event => "event",
                FieldsBase::EmailMessage => "email",
                FieldsBase::EmailPartial => "email partial",
                FieldsBase::Message => "message",
                FieldsBase::Prompt => "prompt",
                FieldsBase::Document => "document",
                FieldsBase::Failure => "failure",
                FieldsBase::Object | FieldsBase::Entity => "object",
            },
            Some(Def::Enum { .. }) => "enum",
            _ => "type",
        };
        let an = if kind.starts_with(['a', 'e', 'i', 'o', 'u']) {
            "an"
        } else {
            "a"
        };
        self.out.push(
            Diagnostic::new(
                &rule::DATA_WRITE_NOT_ENTITY,
                format!("`{name}` isn't an entity, so it has no `{}`", op.word()),
            )
            .at(span, format!("{an} {kind}"))
            .reason(format!(
                "Only an entity is stored, so only an entity has `create`, `update` and `delete`; `{name}` is {an} {kind}, a value built with `{name} {{ ... }}`."
            ))
            .next(format!(
                "Write the entity this value is stored as, or build the value with `{name} {{ ... }}`"
            )),
        );
    }

    // --- a write ----------------------------------------------------------

    /// `Entity.create { ... }`, `Entity.update(target) { ... }` or
    /// `Entity.delete(target) { ... }`: `node` is the record for a create
    /// and the call otherwise, `block` the block after it. Its type.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn write(
        &mut self,
        entity: &str,
        op: WriteOp,
        node: &SyntaxNode,
        call: Option<&ast::CallExpr>,
        block: Option<ast::MemberList>,
        head_span: Span,
        transition: Option<&str>,
    ) -> Ty {
        let rules = self.writes.write_rules(entity).cloned().unwrap_or_default();
        // A delete runs the lifecycle's `delete` transition; with none, code
        // can't remove a record whose lifecycle keeps it (area 5).
        let mut transition = transition.map(str::to_string);
        if op == WriteOp::Delete && transition.is_none() {
            if rules.transition("delete").is_some() {
                transition = Some("delete".to_string());
            } else {
                self.hard_delete(entity, &rules, head_span.clone());
            }
        }
        let written = match &transition {
            Some(name) => format!("{entity}.{name}"),
            None => format!("{entity}.{}", op.word()),
        };
        if self.test {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_NOT_CALLABLE,
                    format!("A test can't call `{written}`"),
                )
                .at(head_span.clone(), "writes a record")
                .reason(format!(
                    "Only actions write records (Reads and writes), so a test changes data through the action that does it, which is what it proves; a fixture, a test-only action, or a data builder, `make.{entity} {{ ... }}`, builds the data a test starts from. A test may still read, with `{entity}.get` and queries."
                ))
                .next(if op == WriteOp::Create {
                    format!(
                        "Build the record with `make.{entity} {{ ... }}`, giving it the fields `set:` gives, with no `conflict:`"
                    )
                } else {
                    format!(
                        "Call the action that writes `{entity}`, or make the record it starts from with `make.{entity} {{ ... }}`"
                    )
                }),
            );
        }
        let result = match op {
            WriteOp::Delete => Ty::Prim(Prim::Unit),
            _ => Ty::Named(entity.to_string()),
        };
        let fields: Vec<FieldDef> = self
            .table
            .fields(entity)
            .map(<[_]>::to_vec)
            .unwrap_or_default();
        // The record it writes, loaded earlier or named by `id`.
        let mut by_id = false;
        if let Some(call) = call {
            let args = Self::arguments(call);
            match args.as_slice() {
                [arg] => {
                    if let Some(value) = arg.expr() {
                        by_id = self.write_target(entity, &written, &value);
                    }
                }
                _ => {
                    self.args_only(call);
                    self.argument_count(call, &written, entity, args.len());
                }
            }
        }
        let members = self.write_sections(
            entity,
            op,
            block.as_ref(),
            &head_span,
            &written,
            transition.is_some(),
        );
        let mut sets = Sets {
            fields: BTreeSet::new(),
        };
        if let Some(rule) = transition
            .as_deref()
            .and_then(|name| rules.transition(name))
        {
            sets.fields.extend(rule.sets.iter().cloned());
        }
        let mut missing: Vec<(String, String)> = Vec::new();
        // The failures a construction over stored fields maps (chunk Q2b).
        let mut refused: Vec<String> = Vec::new();
        // The fields a write gives: not the store's own, and not those only
        // the lifecycle's transitions change.
        let settable: Vec<FieldDef> = fields
            .iter()
            .filter(|field| field.name != "id" && !field.generated)
            .filter(|field| !rules.owned.contains(&field.name))
            .cloned()
            .map(attachable)
            .collect();
        // `set:`.
        if let Some(set) = members.get("set") {
            refused = self.write_set(
                entity, op, by_id, set, &fields, &settable, &head_span, &written, &rules,
            );
            for (name, member) in tree::members(set.block()) {
                let Some(field) = tree::name_text(&name) else {
                    continue;
                };
                // A supplied `id` (chunk F2), which the identity can refuse.
                if field == "id" && op == WriteOp::Create && rules.supplied {
                    sets.fields.insert(field);
                    continue;
                }
                if !settable.iter().any(|f| f.name == field) {
                    continue;
                }
                if let (Some(target), Some(value)) = (rules.reference(&field), member.value())
                    && !self.holds(&value, target)
                {
                    missing.push((field.clone(), target.to_string()));
                }
                sets.fields.insert(field);
            }
        }
        // `patch:` and `when_supplied:`.
        let patch_input = members
            .get("patch")
            .and_then(|patch| self.write_patch(entity, by_id, patch, &settable, &written, &rules));
        let mut attaches = members.get("set").is_some_and(|set| {
            tree::members(set.block())
                .iter()
                .filter_map(|(_, member)| member.value())
                .any(|value| self.attaches(&value))
        }) || patch_input.as_ref().is_some_and(|(input, _)| {
            self.table.fields(input).is_some_and(|fields| {
                fields
                    .iter()
                    .any(|field| is_upload(self.table.structure(&field.declared).strip_nullable()))
            })
        });
        if let Some((_, input_fields)) = &patch_input {
            for field in input_fields {
                if settable.iter().any(|f| f.name == *field) {
                    if let Some(target) = rules.reference(field) {
                        missing.push((field.clone(), target.to_string()));
                    }
                    sets.fields.insert(field.clone());
                }
            }
        }
        if let Some(supplied) = members.get("when_supplied") {
            let input = patch_input
                .as_ref()
                .map(|(input, fields)| (input.as_str(), fields.as_slice()));
            for (field, value) in
                self.when_supplied(entity, by_id, supplied, input, &settable, &rules)
            {
                attaches |= self.attaches(&value);
                if let Some(target) = rules.reference(&field)
                    && !self.holds(&value, target)
                {
                    missing.push((field.clone(), target.to_string()));
                }
                sets.fields.insert(field);
            }
        }
        // What it can fail with: a record by `id` that isn't there, a
        // reference naming one that isn't, and the rules it can break.
        let not_found = by_id.then(|| self.not_found_of(entity, head_span.clone(), &written));
        let mut seen = BTreeSet::new();
        missing.retain(|(field, _)| seen.insert(field.clone()));
        let missing: Vec<(String, String)> = missing
            .into_iter()
            .map(|(field, target)| {
                let failure = self.not_found_of(&target, head_span.clone(), &written);
                (field, failure)
            })
            .collect();
        // `expected_version:` (area 6, "A change made from an old copy";
        // chunk Q16): the version the change was made from, compared in
        // its statement, which a stale copy breaks.
        let expected = members
            .get("expected_version")
            .and_then(|member| self.expected_version(entity, member, &rules, &written));
        let mut breakable = breakable(entity, op, &rules, &sets.fields, transition.as_deref());
        // Each rule across the entity's fields the write can break (area 5,
        // "Rules across an entity's fields"; chunk Q14).
        let given_set: BTreeMap<String, Expr> = members
            .get("set")
            .map(|set| {
                tree::members(set.block())
                    .into_iter()
                    .filter_map(|(name, member)| Some((tree::name_text(&name)?, member.value()?)))
                    .collect()
            })
            .unwrap_or_default();
        let (rule_breaches, proved) = self.rule_breaches(
            entity,
            op,
            &rules,
            &sets.fields,
            &given_set,
            by_id,
            transition.as_deref(),
            &head_span,
            &written,
        );
        breakable.extend(rule_breaches);
        // A total whose condition the write's fixed values make false
        // leaves the record out, so the write can only take it off (area 5,
        // "Totals the runtime keeps"; chunk Q17): withdrawing a pledge, or
        // a soft delete a total leaves out, takes no arm.
        let fixed: BTreeMap<String, Fixed> = match transition.as_deref() {
            Some(name) => rules
                .transition(name)
                .map(|t| {
                    t.values
                        .iter()
                        .filter_map(|(field, value)| Some((field.clone(), Fixed::of_value(value)?)))
                        .collect()
                })
                .unwrap_or_default(),
            None => given_set
                .iter()
                .filter_map(|(field, value)| Some((field.clone(), Fixed::of_expr(value)?)))
                .collect(),
        };
        breakable.retain(|breach| {
            let Breach::Total {
                entity: holder,
                field,
            } = breach
            else {
                return true;
            };
            !rules
                .counted_in
                .iter()
                .find(|total| total.entity == *holder && total.field == *field)
                .and_then(|total| total.condition.as_ref())
                .is_some_and(|condition| surely_false(condition, &fixed))
        });
        if let Some(field) = expected.clone() {
            breakable.push(Breach::Version {
                entity: entity.to_string(),
                field,
            });
        }
        let before = self.out.len();
        let arms = self.conflicts(
            entity,
            op,
            members.get("conflict"),
            &breakable,
            &rules,
            &head_span,
            &written,
            &proved,
        );
        // A mapping already reported leaves what the write fails with
        // unknown, so nothing reports a knock-on of it (an `attempt` that
        // looks needless, a `fails` entry that looks stale).
        let mapping_reported = self.out.len() > before;
        let mut failures: Vec<String> = Vec::new();
        for failure in not_found
            .iter()
            .chain(missing.iter().map(|(_, failure)| failure))
            .chain(arms.iter().map(|(_, _, failure)| failure))
            .chain(refused.iter())
        {
            if !failures.contains(failure) {
                failures.push(failure.clone());
            }
        }
        let fallible = if mapping_reported {
            self.flow.open = true;
            Fallible::Unknown
        } else if failures.is_empty() {
            Fallible::Never
        } else {
            Fallible::Fails(failures)
        };
        self.facts.writes.insert(
            node_key(node),
            WriteFact {
                entity: entity.to_string(),
                op,
                transition,
                by_id,
                block,
                arms,
                missing,
                not_found,
                fallible,
                erase: false,
                attaches,
                expected_version: expected.is_some(),
            },
        );
        result
    }

    /// Whether `value`, written to a field, is a finished upload.
    pub(super) fn attaches(&self, value: &ast::Expr) -> bool {
        self.facts
            .types
            .get(&node_key(value.syntax()))
            .is_some_and(|ty| is_upload(self.table.structure(ty).strip_nullable()))
    }

    // --- a person's erasure -----------------------------------------------

    /// `Person.erase(person_id)` (area 15, "Erasure"; chunk P3): deletes
    /// the person's record and decides what happens to every record of
    /// theirs, in one statement. It takes the person's `id` and no block,
    /// needs `delete` on the person's record as policy sees it, and fails
    /// with the person's not-found failure. An erasure reaching what isn't
    /// built yet is refused here, where it is written, so none is ever
    /// partial. Its type.
    pub(super) fn erase(
        &mut self,
        entity: &str,
        call: &ast::CallExpr,
        block: Option<ast::MemberList>,
        head_span: Span,
    ) -> Ty {
        let written = format!("{entity}.erase");
        let person = self
            .writes
            .write_rules(entity)
            .is_some_and(|rules| rules.person);
        if !person {
            self.args_only(call);
            self.walk(|walk| walk.member_values(block));
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_UNKNOWN_CALLEE,
                    format!("`{entity}` has no operation `erase`"),
                )
                .at(head_span, "not a person")
                .reason(format!(
                    "`erase` is the operation generated for an entity marked `person: true`: it deletes the person's record and decides what happens to every record of theirs. `{entity}` isn't a person, so it has `get`, `create`, `update` and `delete`, with one more for each transition its lifecycle names."
                ))
                .next(format!(
                    "Delete the record with `{entity}.delete`, or mark `{entity}` `person: true` if each record is a person"
                )),
            );
            return Ty::Error;
        }
        if self.test {
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_NOT_CALLABLE,
                    format!("A test can't call `{written}`"),
                )
                .at(head_span.clone(), "erases a person")
                .reason(format!(
                    "Only actions write records (Reads and writes), so a test erases a person through the action that does it, which is what it proves. A test may still read, with `{entity}.get` and queries, to see what erasure left."
                ))
                .next(format!("Call the action that erases the `{entity}`")),
            );
        }
        let id = Ty::Field(entity.to_string(), vec!["id".to_string()]);
        let args = Self::arguments(call);
        match args.as_slice() {
            [arg] => {
                if let Some(value) = arg.expr() {
                    self.erase_target(entity, &written, &id, &value);
                }
            }
            _ => {
                self.args_only(call);
                let snake = crate::case::to_snake(entity);
                self.out.push(
                    Diagnostic::new(
                        &rule::TYPE_ARGUMENT_COUNT,
                        format!("`{written}` takes one argument, and {} given", args.len()),
                    )
                    .at(self.span(call), "one argument")
                    .reason(format!(
                        "`{written}` erases the person with the `{entity}.id` it is given."
                    ))
                    .next(format!("Call `{written}({snake}_id)`")),
                );
            }
        }
        // `erase` takes no block: nothing it does is written at the call.
        for item in block.iter().flat_map(|list| list.member_items()) {
            let MemberItem::Member(member) = item else {
                continue;
            };
            let Some(key) = member.member_key() else {
                continue;
            };
            let word = tree::written(key.syntax());
            let span = self.span(&key);
            let removal = crate::tree::removal(self.path, &member);
            self.walk(|walk| walk.member(&member));
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_WRITE_SECTION_UNEXPECTED,
                    format!("`{written}` takes no `{word}:`"),
                )
                .at(span, "not a section here")
                .reason(format!(
                    "What `{written}` does to each record is written once, on the references that link it to the person (`erase:` and `on_delete:`), and nothing can refuse it, so it takes no block."
                ))
                .next(format!("Remove `{word}: ...`"))
                .edit(removal, ""),
            );
        }
        // An entry in the log is what keeps them erased after a restore.
        if !self.writes.names_an_erasure_log() {
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_ERASURE_LOG_REQUIRED,
                    format!("Erasing a `{entity}` needs an erasure log, and the application names none"),
                )
                .at(head_span.clone(), "leaves an entry in the log")
                .reason(
                    "Restoring a backup would bring back everyone erased since it was taken. The log is what erases them again as the app starts, so it is kept where the restore can't take it back: a database that holds no person's records, or a store of files.",
                )
                .next("Add `privacy: { erasure_log: { store: <connection> } }` to `application { }`, naming a connection for it"),
            );
        }
        let not_found = self.not_found_of(entity, head_span, &written);
        self.facts.writes.insert(
            node_key(call.syntax()),
            WriteFact {
                entity: entity.to_string(),
                op: WriteOp::Delete,
                transition: None,
                by_id: true,
                block,
                arms: Vec::new(),
                missing: Vec::new(),
                not_found: Some(not_found.clone()),
                fallible: Fallible::Fails(vec![not_found]),
                erase: true,
                attaches: false,
                expected_version: false,
            },
        );
        Ty::Prim(Prim::Unit)
    }

    /// `Person.export(person_id)` (area 15, "Export"): reads everything
    /// held about the person and gives a `PersonalDataExport`. It takes
    /// the person's `id` and no block, needs read access to the person's
    /// record as policy sees it, and can't fail: a caller who may not read
    /// it, like someone not there, gets an empty export, as a history is an
    /// empty page. An export reaching what isn't built yet is refused here,
    /// so none is ever partial. Its type.
    pub(super) fn export(
        &mut self,
        entity: &str,
        call: &ast::CallExpr,
        block: Option<ast::MemberList>,
        head_span: Span,
    ) -> Ty {
        let written = format!("{entity}.export");
        self.read_in_loop(head_span.clone(), &written);
        let person = self
            .writes
            .write_rules(entity)
            .is_some_and(|rules| rules.person);
        if !person {
            self.args_only(call);
            self.walk(|walk| walk.member_values(block));
            self.out.push(
                Diagnostic::new(
                    &rule::SEMANTIC_UNKNOWN_CALLEE,
                    format!("`{entity}` has no operation `export`"),
                )
                .at(head_span, "not a person")
                .reason(format!(
                    "`export` is the operation generated for an entity marked `person: true`: it reads everything held about the person. `{entity}` isn't a person, so it has `get`, `create`, `update` and `delete`, with one more for each transition its lifecycle names."
                ))
                .next(format!(
                    "Read the record with `{entity}.get`, or mark `{entity}` `person: true` if each record is a person"
                )),
            );
            return Ty::Error;
        }
        let id = Ty::Field(entity.to_string(), vec!["id".to_string()]);
        let args = Self::arguments(call);
        match args.as_slice() {
            [arg] => {
                if let Some(value) = arg.expr() {
                    self.erase_target(entity, &written, &id, &value);
                }
            }
            _ => {
                self.args_only(call);
                let snake = crate::case::to_snake(entity);
                self.out.push(
                    Diagnostic::new(
                        &rule::TYPE_ARGUMENT_COUNT,
                        format!("`{written}` takes one argument, and {} given", args.len()),
                    )
                    .at(self.span(call), "one argument")
                    .reason(format!(
                        "`{written}` reads everything held about the person with the `{entity}.id` it is given."
                    ))
                    .next(format!("Call `{written}({snake}_id)`")),
                );
            }
        }
        // `export` takes no block: nothing it does is written at the call.
        for item in block.iter().flat_map(|list| list.member_items()) {
            let MemberItem::Member(member) = item else {
                continue;
            };
            let Some(key) = member.member_key() else {
                continue;
            };
            let word = tree::written(key.syntax());
            let span = self.span(&key);
            let removal = crate::tree::removal(self.path, &member);
            self.walk(|walk| walk.member(&member));
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_WRITE_SECTION_UNEXPECTED,
                    format!("`{written}` takes no `{word}:`"),
                )
                .at(span, "not a section here")
                .reason(format!(
                    "What `{written}` holds is worked out from the references that link each record to the person, so it takes no block."
                ))
                .next(format!("Remove `{word}: ...`"))
                .edit(removal, ""),
            );
        }
        Ty::Opaque(
            jadpo_std::erasure::PERSONAL_DATA_EXPORT.to_string(),
            Vec::new(),
        )
    }

    /// The person an erasure erases: their `id`. A record loaded earlier
    /// is passed by its `id`, so the call says which person whatever was
    /// read.
    fn erase_target(&mut self, entity: &str, written: &str, id: &Ty, value: &Expr) {
        if super::is_literal(value) {
            self.check(value, id);
            return;
        }
        let actual = self.infer(value);
        if self.table.assignable(&actual, id) || actual.has_error() {
            return;
        }
        let span = self.span(value);
        let record = Ty::Named(entity.to_string());
        let problem = Diagnostic::new(
            &rule::TYPE_MISMATCH,
            format!("`{written}` takes a `{entity}.id`, and this is `{actual}`"),
        )
        .at(span.clone(), format!("this is `{actual}`"))
        .reason(format!(
            "`{written}` erases the person with the `{entity}.id` it is given."
        ));
        self.out.push(if self.table.assignable(&actual, &record) {
            let shown = crate::tree::written(value.syntax());
            problem
                .next(format!("Pass `{shown}.id`"))
                .edit(span, format!("{shown}.id"))
        } else {
            problem.next(format!("Pass the `{entity}`'s `id` here"))
        });
    }

    /// The record an `update` or `delete` writes: one loaded earlier in
    /// the action (`todo: Todo`), or its `id`. Whether it is the `id`.
    fn write_target(&mut self, entity: &str, written: &str, value: &Expr) -> bool {
        let id = Ty::Field(entity.to_string(), vec!["id".to_string()]);
        let record = Ty::Named(entity.to_string());
        if super::is_literal(value) {
            self.check(value, &id);
            return true;
        }
        let actual = self.infer(value);
        if self.table.assignable(&actual, &record) {
            return false;
        }
        if self.table.assignable(&actual, &id) {
            return true;
        }
        let span = self.span(value);
        self.out.push(
            Diagnostic::new(
                &rule::TYPE_MISMATCH,
                format!("`{written}` takes a `{entity}` or a `{entity}.id`, and this is `{actual}`"),
            )
            .at(span, format!("this is `{actual}`"))
            .reason(format!(
                "`{written}` writes the `{entity}` loaded earlier in the action, which it checks nobody changed since, or the record with the `{entity}.id` it is given."
            ))
            .next(format!("Pass the `{entity}` or its `id` here")),
        );
        false
    }

    /// The sections of a write's block, each once and only those it takes,
    /// by name.
    fn write_sections(
        &mut self,
        entity: &str,
        op: WriteOp,
        block: Option<&ast::MemberList>,
        head_span: &Span,
        written: &str,
        transition: bool,
    ) -> BTreeMap<String, ast::Member> {
        let mut found: BTreeMap<String, ast::Member> = BTreeMap::new();
        for item in block.iter().flat_map(|list| list.member_items()) {
            let MemberItem::Member(member) = item else {
                continue;
            };
            let Some(key) = member.member_key() else {
                continue;
            };
            let word = tree::written(key.syntax());
            let span = self.span(&key);
            let removal = crate::tree::removal(self.path, &member);
            if word == "invalid" {
                self.walk(|walk| walk.member(&member));
                self.out.push(
                    Diagnostic::new(
                        &rule::FAILURE_INVALID_OUTSIDE_CONSTRUCTION,
                        format!("`{written}` isn't a construction, so `invalid:` covers nothing"),
                    )
                    .at(span, "not a construction")
                    .reason(format!(
                        "`{written}` is an entity's write: each rule it can break is mapped in `conflict:`, keyed by the rule; `invalid:` is the catch-all only for the rules a construction's value can break."
                    ))
                    .next("Remove `invalid: ...`, and map each rule in `conflict:`")
                    .edit(removal, ""),
                );
                continue;
            }
            let known = sections(op, transition).contains(&word.as_str());
            let reason = if let Some(first) = found.get(&word) {
                let first = self.span(first);
                self.walk(|walk| walk.member(&member));
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_WRITE_SECTION_UNEXPECTED,
                        format!("`{word}:` is given twice"),
                    )
                    .at(span, "given again")
                    .also(first, "first given here")
                    .reason(format!(
                        "Each section of `{written}` is given once, so there is never a question of which counts."
                    ))
                    .next(format!("Remove one `{word}:`"))
                    .edit(removal, ""),
                );
                continue;
            } else if !known
                && transition
                && matches!(word.as_str(), "set" | "patch" | "when_supplied")
            {
                format!(
                    "`{written}` is a lifecycle transition: the fields it changes are fixed in the lifecycle's `set:`, so it takes only `expected_version:` and `conflict:`."
                )
            } else if !known {
                match word.as_str() {
                    "missing" => format!(
                        "A record that isn't there reports `{entity}NotFound` itself; `missing:` maps a query's \"nothing matched\"."
                    ),
                    "where" => format!(
                        "`{written}` writes one record: the one loaded earlier, or the one with the `id` it is given, never the records a condition finds."
                    ),
                    "empty" => "A patch that supplies no fields changes nothing and succeeds, as JSON Merge Patch does, so nothing maps it.".to_string(),
                    "set" | "patch" | "when_supplied" => format!(
                        "`{written}` takes {}.",
                        sections_list(op, transition)
                    ),
                    _ => format!("`{written}` takes {}.", sections_list(op, transition)),
                }
            } else if word == "patch" && found.contains_key("set")
                || word == "set" && found.contains_key("patch")
            {
                "An update gives its fields in `set:`, or changes the fields a request supplied with `patch:`, never both.".to_string()
            } else {
                found.insert(word, member);
                continue;
            };
            self.walk(|walk| walk.member(&member));
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_WRITE_SECTION_UNEXPECTED,
                    format!("`{written}` takes no `{word}:`"),
                )
                .at(span, "not a section here")
                .reason(reason)
                .next(format!("Remove `{word}: ...`"))
                .edit(removal, ""),
            );
        }
        if let Some(supplied) = found.get("when_supplied")
            && !found.contains_key("patch")
        {
            let key = supplied.member_key();
            let span = key.map_or_else(|| self.span(supplied), |key| self.span(&key));
            self.walk(|walk| walk.member(supplied));
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_WRITE_SECTION_UNEXPECTED,
                    format!("`{written}` has `when_supplied:` and no `patch:`"),
                )
                .at(span, "nothing supplied")
                .reason("`when_supplied:` sets further fields when the patch's request supplied a field; without `patch:` nothing is supplied.")
                .next("Change the fields with `patch: input`, or give them in `set:`"),
            );
            found.remove("when_supplied");
        }
        let required = match op {
            _ if transition => None,
            WriteOp::Create if !found.contains_key("set") => Some((
                format!("`{written}` gives no fields"),
                format!(
                    "A new `{entity}` gets every field the store doesn't generate, given in `set:`."
                ),
                "Add `set: { ... }` with the record's fields".to_string(),
            )),
            WriteOp::Update if !found.contains_key("set") && !found.contains_key("patch") => {
                Some((
                    format!("`{written}` doesn't say what it changes"),
                    "An update gives the fields it changes in `set:`, or the request's changes with `patch:`.".to_string(),
                    "Add `set: { ... }` with the fields it changes".to_string(),
                ))
            }
            _ => None,
        };
        if let Some((message, reason, next)) = required {
            self.out.push(
                Diagnostic::new(&rule::DATA_WRITE_SECTION_REQUIRED, message)
                    .at(head_span.clone(), "nothing to change")
                    .reason(reason)
                    .next(next),
            );
        }
        found
    }

    /// `set:`: each field once, none the store generates, each value of its
    /// field's type. A create gives every field the store doesn't
    /// generate; an update at least one. By `id`, a value may read the
    /// stored ones (area 6, "Counters and other one-step updates"), and a
    /// construction over them map the rules it can break, whose failures
    /// it gives (area 6, "A one-step update that refuses"; chunk Q2b).
    #[allow(clippy::too_many_arguments)]
    fn write_set(
        &mut self,
        entity: &str,
        op: WriteOp,
        by_id: bool,
        set: &ast::Member,
        fields: &[FieldDef],
        settable: &[FieldDef],
        head_span: &Span,
        written: &str,
        rules: &WriteRules,
    ) -> Vec<String> {
        // A create of an entity whose `id` says `supplied: true` may give it
        // (area 5, "Ids the client makes"; chunk F2).
        let supplied = op == WriteOp::Create && rules.supplied;
        let generated: BTreeSet<&str> = fields
            .iter()
            .filter(|field| (field.name == "id" && !supplied) || field.generated)
            .map(|field| field.name.as_str())
            .collect();
        let given = tree::members(set.block());
        if op == WriteOp::Update && given.is_empty() {
            let span = set
                .member_key()
                .map_or_else(|| self.span(set), |key| self.span(&key));
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_WRITE_SECTION_REQUIRED,
                    format!("`{written}`'s `set:` gives no fields"),
                )
                .at(span, "nothing to change")
                .reason(
                    "An update changes at least one field: an empty `set:` would write nothing.",
                )
                .next("Add the fields it changes to `set:`"),
            );
        }
        for (name, _) in &given {
            let Some(field) = tree::name_text(name) else {
                continue;
            };
            if generated.contains(field.as_str()) {
                let span = self.span(name);
                self.set_generated(entity, &field, span, written, "`set:`");
            }
        }
        let mut skip: Vec<&str> = generated.iter().copied().collect();
        if op == WriteOp::Update {
            for (name, _) in &given {
                let Some(field) = tree::name_text(name) else {
                    continue;
                };
                let span = self.span(name);
                self.fixed_field(entity, &field, span, written, rules);
            }
        }
        for (name, _) in &given {
            let Some(field) = tree::name_text(name) else {
                continue;
            };
            if rules.owned.contains(&field) {
                let span = self.span(name);
                self.owned_field(entity, &field, span, written, rules);
                if let Some(owned) = rules.owned.iter().find(|owned| **owned == field) {
                    skip.push(owned.as_str());
                }
            }
        }
        let required = match op {
            WriteOp::Create if supplied => super::expr::Required::AllButId,
            WriteOp::Create => super::expr::Required::All,
            _ => super::expr::Required::None,
        };
        // The id it may give is checked as the field's type, as any field
        // is, so its version is.
        let identity: Vec<FieldDef>;
        let settable = if supplied {
            identity = fields
                .iter()
                .filter(|field| field.name == "id")
                .chain(settable)
                .cloned()
                .collect();
            identity.as_slice()
        } else {
            settable
        };
        let stored = by_id.then(|| entity.to_string());
        let outer = std::mem::replace(&mut self.stored, stored);
        // A key-type field keeps a key held as data sealed (area 19; chunk
        // P9): one of the two places it may go.
        for (name, member) in &given {
            let target = tree::name_text(name)
                .and_then(|name| fields.iter().find(|field| field.name == name));
            if let (Some(target), Some(value)) = (target, member.value())
                && self
                    .table
                    .base_prim(&target.declared)
                    .is_some_and(|prim| prim.is_key())
            {
                self.facts.key_sinks.insert(node_key(value.syntax()));
            }
        }
        // A construction over stored fields may map the rules it can break
        // (area 6, "A one-step update that refuses"; chunk Q2b).
        let outer_refusing = std::mem::replace(&mut self.refusing, by_id.then(Vec::new));
        self.fields_given(
            set.block(),
            entity,
            &[],
            settable,
            required,
            head_span.clone(),
            &skip,
        );
        let refused = std::mem::replace(&mut self.refusing, outer_refusing).unwrap_or_default();
        self.stored = outer;
        if by_id {
            for (name, member) in &given {
                if let Some(value) = member.value() {
                    self.one_step(entity, &value, written);
                    if let Some(field) = tree::name_text(name) {
                        self.stored_scale(entity, &field, &value, written);
                        self.stored_into_sealed(entity, &field, &value, written);
                    }
                }
            }
        }
        refused
    }

    /// A value the database works out from stored fields, set on a field
    /// kept sealed: only the application seals a value, so no statement
    /// can write one it works out there (area 15, "Encrypted fields";
    /// chunk Q2).
    fn stored_into_sealed(&mut self, entity: &str, field: &str, value: &Expr, written: &str) {
        let reads_stored = std::iter::once(value.syntax().clone())
            .chain(value.syntax().descendants())
            .any(|node| self.facts.stored.contains(&node_key(&node)));
        if !reads_stored || !crate::data::sealed::is_sealed(self.db, self.project, entity, field) {
            return;
        }
        let span = self.span(value);
        self.out.push(
            Diagnostic::new(
                &rule::DATA_ENCRYPTED_FIELD_USED,
                format!("`{written}` by `id` can't work out `{entity}.{field}`, which is encrypted"),
            )
            .at(span, "worked out by the database")
            .reason(format!(
                "`{entity}.{field}` is kept sealed: its column holds bytes only the application seals, so a value the database works out from stored fields can't be written there."
            ))
            .next(format!(
                "Load the record and update it, `{written}({}) {{ set: {{ ... }} }}`",
                crate::case::to_snake(entity)
            )),
        );
    }

    /// An update changing a field that never changes (`immutable: true`),
    /// or one policy reaches the caller or the tenant through, which only
    /// an action listed in root `policy { actions: }` changes (area 9).
    /// Whether it reported one.
    fn fixed_field(
        &mut self,
        entity: &str,
        field: &str,
        span: Span,
        written: &str,
        rules: &WriteRules,
    ) -> bool {
        // A time-series entity's time field (area 5, "Time-series
        // entities on TimescaleDB"; chunk TS1).
        if rules.time.as_deref() == Some(field) {
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_TIME_SERIES_INVALID,
                    format!("`{written}` changes `{entity}.{field}`, the time its records are kept by"),
                )
                .at(span, "the time field")
                .reason(format!(
                    "`{entity}` is a time-series entity kept by `{field}`: a record's time decides which partition holds it, so no update sets it once the record is created."
                ))
                .next(format!("Remove `{field}` from the update, or create a new record with the time it should have")),
            );
            return true;
        }
        let immutable = rules.immutable.iter().any(|f| f == field);
        let fixed = rules.fixed.iter().any(|f| f == field)
            && !self
                .action
                .as_deref()
                .is_some_and(|action| crate::policy::listed(self.db, self.project, action));
        if !immutable && !fixed {
            return false;
        }
        let problem = Diagnostic::new(
            &rule::TYPE_FIELD_UPDATE_FORBIDDEN,
            format!("`{written}` changes `{entity}.{field}`, which an update can't change"),
        )
        .at(
            span,
            if immutable {
                "immutable"
            } else {
                "named in policy"
            },
        );
        self.out.push(if immutable {
            problem
                .reason(format!(
                    "`{entity}.{field}` says `immutable: true`: it keeps the value its record was created with. Letting it change is the app owner's decision: removing `immutable: true` is a widening a person accepts."
                ))
                .next(format!("Remove `{field}` from the update, or ask the app's owner whether `{field}` may change"))
        } else if rules.decides.iter().any(|f| f == field) {
            problem
                .reason(format!(
                    "`{entity}.{field}` decides who may reach its record, through a grant's `when:` or another record's grant, so changing it changes who may read or change the record. That is a named action, listed with who may call it under `actions:` in `policy.jadpo`."
                ))
                .next(match &self.action {
                    Some(action) => format!(
                        "Remove `{field}` from the update, or list `{action}` under `actions:` in `policy.jadpo`"
                    ),
                    None => format!("Remove `{field}` from the update"),
                })
        } else {
            problem
                .reason(format!(
                    "`{entity}`'s policy reaches the caller or the tenant through `{field}`, so changing it hands the record to someone else. That is a named action, listed with who may call it under `actions:` in `policy.jadpo`."
                ))
                .next(match &self.action {
                    Some(action) => format!(
                        "Remove `{field}` from the update, or list `{action}` under `actions:` in `policy.jadpo`"
                    ),
                    None => format!("Remove `{field}` from the update"),
                })
        });
        true
    }

    /// A write giving a field only the lifecycle's transitions change
    /// (area 5, "Lifecycle").
    fn owned_field(
        &mut self,
        entity: &str,
        field: &str,
        span: Span,
        written: &str,
        rules: &WriteRules,
    ) {
        let by: Vec<&TransitionRule> = rules
            .transitions
            .iter()
            .filter(|t| t.sets.iter().any(|set| set == field))
            .collect();
        let listed: Vec<String> = by.iter().map(|t| format!("`{}`", t.name)).collect();
        let changed_by = match listed.as_slice() {
            [] => format!("`{field}` keeps the value `initial:` gives it"),
            [one] => format!("only its transition {one} changes it"),
            _ => format!(
                "only its transitions {} change it",
                crate::and_list(&listed)
            ),
        };
        let start = if written.ends_with(".create") {
            " A new record gets it from `initial:`, or `none` when the lifecycle gives none."
        } else {
            ""
        };
        let snake = crate::case::to_snake(entity);
        self.out.push(
            Diagnostic::new(
                &rule::DATA_LIFECYCLE_OWNED_FIELD,
                format!("`{written}` sets `{field}`, which only `{entity}`'s lifecycle changes"),
            )
            .at(span, "owned by the lifecycle")
            .reason(format!(
                "`{entity}`'s lifecycle owns `{field}`: {changed_by}, so the record's stages always move as the lifecycle says.{start}"
            ))
            .next(match by.first() {
                Some(t) if !written.ends_with(".create") => format!(
                    "Remove `{field}`, and call `{entity}.{}({snake})` to change it",
                    t.name
                ),
                _ => format!("Remove `{field}` here"),
            }),
        );
    }

    /// A delete that would remove a record whose lifecycle keeps it: the
    /// entity has a lifecycle with no `delete` transition, or removing the
    /// record cascades to one that has a lifecycle (area 5: code cannot
    /// hard-delete a record that has a lifecycle).
    fn hard_delete(&mut self, entity: &str, rules: &WriteRules, span: Span) {
        let written = format!("{entity}.delete");
        let (message, reason, next) = if rules.lifecycle {
            (
                format!("`{written}` would remove a record `{entity}`'s lifecycle keeps"),
                format!(
                    "Code never removes a record that has a lifecycle: `delete` runs its `delete` transition, and `{entity}`'s lifecycle has none. Only purge, the compiler's own, removes such records, once they have been hidden long enough."
                ),
                format!(
                    "Add a `delete` transition to `{entity}`'s lifecycle, saying what deleting one changes"
                ),
            )
        } else if let Some((holder, field)) = &rules.cascades_to_lifecycle {
            (
                format!("`{written}` would remove `{holder}` records their lifecycle keeps"),
                format!(
                    "Removing a `{entity}` removes the `{holder}` records whose `{field}` points at it (`on_delete: OnDelete.cascade`), and `{holder}` has a lifecycle; code never removes a record that has one."
                ),
                format!(
                    "Give `{entity}` a lifecycle with a `delete` transition, or change `{holder}.{field}`'s `on_delete:`"
                ),
            )
        } else if let Some((person, holder, field)) = &rules.removes_across {
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_PERSON_REMOVAL_ACROSS_STORES,
                    format!(
                        "`{written}` would delete a `{person}` that `{holder}.{field}` refers to from another store"
                    ),
                )
                .at(span, "deletes outside erasure")
                .reason(format!(
                    "`{holder}.{field}` isn't a foreign key: only erasing a `{person}` applies what its `erase:` says, after the commit, in its store. Deleted any other way, the `{person}` would be gone and the `{holder}` records would stay, out of reach of any erasure."
                ))
                .next(format!(
                    "Call `{person}.erase`, or give `{person}` a lifecycle whose `delete` transition hides them"
                )),
            );
            return;
        } else {
            return;
        };
        self.out.push(
            Diagnostic::new(&rule::DATA_LIFECYCLE_HARD_DELETE, message)
                .at(span, "a lifecycle keeps it")
                .reason(reason)
                .next(next),
        );
    }

    pub(super) fn set_generated(
        &mut self,
        entity: &str,
        field: &str,
        span: Span,
        written: &str,
        from: &str,
    ) {
        let total = self
            .writes
            .write_rules(entity)
            .is_some_and(|rules| rules.totals.iter().any(|t| t == field));
        if total {
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_SET_GENERATED_FIELD,
                    format!("`{written}` sets `{field}`, which the runtime keeps"),
                )
                .at(span, "a total")
                .reason(format!(
                    "`{entity}.{field}` is a total: the database keeps it from the records it counts, in the same statement as each write to them, and a new record starts at 0; code never assigns it."
                ))
                .next(format!("Remove `{field}` from {from}")),
            );
            return;
        }
        let supplied = self
            .writes
            .write_rules(entity)
            .is_some_and(|rules| rules.supplied);
        let why = if field == "id" && supplied {
            format!(
                "`{entity}.id` is the record's identity: only a create's `set:` gives it, and nothing changes it once the record exists."
            )
        } else if field == "id" {
            format!(
                "`{entity}.id` is generated when the record is created; only an entity whose `id` says `supplied: true` takes one from its create."
            )
        } else {
            format!(
                "`{entity}.{field}` is generated from the operation's clock; code never assigns it. Letting a caller set it is the app owner's decision: removing `generated:` is a widening a person accepts."
            )
        };
        self.out.push(
            Diagnostic::new(
                &rule::DATA_SET_GENERATED_FIELD,
                format!("`{written}` sets `{field}`, which the store generates"),
            )
            .at(span, "generated")
            .reason(why)
            .next(format!("Remove `{field}` from {from}")),
        );
    }

    /// `patch: input`: an `Input` whose fields are optional and are the
    /// entity's (area 6). The input's type and the fields it changes.
    fn write_patch(
        &mut self,
        entity: &str,
        by_id: bool,
        patch: &ast::Member,
        settable: &[FieldDef],
        written: &str,
        rules: &WriteRules,
    ) -> Option<(String, Vec<String>)> {
        let value = patch.value()?;
        let actual = self.infer(&value);
        if actual.has_error() {
            return None;
        }
        let input = match actual.strip_nullable() {
            Ty::Named(name)
                if matches!(
                    self.table.def(name),
                    Some(Def::Fields {
                        base: FieldsBase::Input,
                        ..
                    })
                ) && !matches!(actual, Ty::Nullable(_)) =>
            {
                name.clone()
            }
            _ => {
                let span = self.span(&value);
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_PATCH_NOT_INPUT,
                        format!("`patch:` takes an `Input`, and this is `{actual}`"),
                    )
                    .at(span, format!("this is `{actual}`"))
                    .reason(format!(
                        "A patch changes only the fields a request supplied, so it takes an `Input` whose fields are optional and named after `{entity}`'s: one left out keeps its value, and one sent as `none` is cleared."
                    ))
                    .next(format!(
                        "Pass an `Input` such as `type Patch{entity} = Input {{ pick: [...]  optional: all }}`"
                    )),
                );
                return None;
            }
        };
        if by_id {
            self.one_step(entity, &value, written);
        }
        let input_fields: Vec<FieldDef> = self
            .table
            .fields(&input)
            .map(<[_]>::to_vec)
            .unwrap_or_default();
        let mut changed = Vec::new();
        let span = self.span(&value);
        for field in &input_fields {
            let Some(target) = settable.iter().find(|f| f.name == field.name) else {
                let all: Vec<FieldDef> = self
                    .table
                    .fields(entity)
                    .map(<[_]>::to_vec)
                    .unwrap_or_default();
                let generated = all
                    .iter()
                    .any(|f| f.name == field.name && (f.generated || f.name == "id"));
                if generated {
                    self.set_generated(
                        entity,
                        &field.name,
                        span.clone(),
                        written,
                        &format!("`{input}`"),
                    );
                    continue;
                }
                if rules.owned.contains(&field.name) {
                    self.owned_field(entity, &field.name, span.clone(), written, rules);
                    continue;
                }
                let names: Vec<&str> = settable.iter().map(|f| f.name.as_str()).collect();
                let near = nearest(&field.name, names.iter().copied());
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_PATCH_FIELD_UNKNOWN,
                        format!("`{input}` has `{}`, which `{entity}` doesn't", field.name),
                    )
                    .at(span.clone(), format!("`{input}`"))
                    .reason(format!(
                        "A patch sets each field its input supplies on the field of `{entity}` with the same name, so every field of `{input}` is one of `{entity}`'s.{}",
                        did_you_mean(near)
                    ))
                    .next(match near {
                        Some(near) => format!("Rename `{input}.{}` to `{near}`", field.name),
                        None => format!("Remove `{}` from `{input}`", field.name),
                    }),
                );
                continue;
            };
            if self.fixed_field(entity, &field.name, span.clone(), written, rules) {
                continue;
            }
            if !field.optional {
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_PATCH_FIELD_REQUIRED,
                        format!("`{input}.{}` isn't optional, so a patch can't leave it out", field.name),
                    )
                    .at(span.clone(), format!("`{input}`"))
                    .reason(format!(
                        "A patch changes only the fields a request supplied, so each field of its input is optional: one left out keeps its value. A required `{}` would have to be sent every time.",
                        field.name
                    ))
                    .next(format!(
                        "Make `{}` optional in `{input}` (`optional: true`, or `optional: all`), or set it with `set:`",
                        field.name
                    )),
                );
                continue;
            }
            if !self.table.assignable(&field.declared, &target.declared) {
                self.out.push(
                    Diagnostic::new(
                        &rule::TYPE_MISMATCH,
                        format!(
                            "`{input}.{}` is `{}`, which `{entity}.{}` can't hold",
                            field.name, field.declared, field.name
                        ),
                    )
                    .at(span.clone(), format!("`{input}`"))
                    .reason(format!(
                        "A patch stores each supplied field as it is, so its type is the entity field's: `{}`.",
                        target.declared
                    ))
                    .next(format!(
                        "Declare `{}` in `{input}` as `{entity}.{}`, or `pick` it",
                        field.name, field.name
                    )),
                );
                continue;
            }
            changed.push(field.name.clone());
        }
        Some((input, changed))
    }

    /// `when_supplied: { field: { ... } }`: further fields set when the
    /// patch's request supplied `field` (area 6, "Empty patch"). Each field
    /// it sets, with its value.
    fn when_supplied(
        &mut self,
        entity: &str,
        by_id: bool,
        supplied: &ast::Member,
        input: Option<(&str, &[String])>,
        settable: &[FieldDef],
        rules: &WriteRules,
    ) -> Vec<(String, Expr)> {
        let written = format!("{entity}.update");
        let mut out: Vec<(String, Expr)> = Vec::new();
        let mut set_by: BTreeMap<String, Span> = BTreeMap::new();
        let input_fields: Vec<String> = input
            .map(|(name, _)| {
                self.table
                    .fields(name)
                    .unwrap_or(&[])
                    .iter()
                    .map(|f| f.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        for (key, member) in tree::members(supplied.block()) {
            let Some(name) = tree::name_text(&key) else {
                continue;
            };
            let key_span = self.span(&key);
            if let Some((input_name, _)) = input
                && !input_fields.contains(&name)
            {
                let near = nearest(&name, input_fields.iter().map(String::as_str));
                let problem = Diagnostic::new(
                    &rule::DATA_PATCH_FIELD_UNKNOWN,
                    format!("`when_supplied:` names `{name}`, which `{input_name}` doesn't have"),
                )
                .at(key_span.clone(), "not a field of the input")
                .reason(format!(
                    "`when_supplied:` acts when the request supplied one of the patch's fields; `{input_name}` has no `{name}`.{}",
                    did_you_mean(near)
                ));
                self.out.push(match near {
                    Some(near) => problem
                        .next(format!("Use `{near}` instead of `{name}`"))
                        .edit(key_span.clone(), near),
                    None => problem.next(format!("Name one of `{input_name}`'s fields")),
                });
            }
            let patched: &[String] = input.map_or(&[], |(_, fields)| fields);
            for (field_name, field_member) in tree::members(member.block()) {
                let Some(field) = tree::name_text(&field_name) else {
                    continue;
                };
                let span = self.span(&field_name);
                if self.fixed_field(entity, &field, span.clone(), &written, rules) {
                    continue;
                }
                if patched.contains(&field) {
                    let input_name = input.map_or("", |(name, _)| name);
                    self.out.push(
                        Diagnostic::new(
                            &rule::DATA_PATCH_OVERLAP,
                            format!("`{field}` is set by the patch and by `when_supplied:`"),
                        )
                        .at(span.clone(), "set twice")
                        .reason(format!(
                            "`{input_name}` supplies `{field}` already, so a value here would compete with the request's."
                        ))
                        .next(format!(
                            "Remove `{field}` from `when_supplied:`, or from `{input_name}`"
                        )),
                    );
                } else if let Some(first) = set_by.get(&field) {
                    self.out.push(
                        Diagnostic::new(
                            &rule::DATA_PATCH_OVERLAP,
                            format!("`{field}` is set twice by `when_supplied:`"),
                        )
                        .at(span.clone(), "set again")
                        .also(first.clone(), "first set here")
                        .reason(format!(
                            "When the request supplies both fields, two values would compete for `{field}`."
                        ))
                        .next(format!("Set `{field}` under one supplied field")),
                    );
                } else {
                    set_by.insert(field.clone(), span.clone());
                }
                if let Some(value) = field_member.value()
                    && settable.iter().any(|f| f.name == field)
                {
                    out.push((field.clone(), value));
                }
            }
            let generated: Vec<FieldDef> = self
                .table
                .fields(entity)
                .unwrap_or(&[])
                .iter()
                .filter(|f| f.generated || f.name == "id")
                .cloned()
                .collect();
            for (field_name, _) in tree::members(member.block()) {
                if let Some(field) = tree::name_text(&field_name)
                    && generated.iter().any(|f| f.name == field)
                {
                    let span = self.span(&field_name);
                    self.set_generated(entity, &field, span, &written, "`when_supplied:`");
                }
            }
            let mut skip: Vec<String> = generated.iter().map(|f| f.name.clone()).collect();
            for (field_name, _) in tree::members(member.block()) {
                if let Some(field) = tree::name_text(&field_name)
                    && rules.owned.contains(&field)
                {
                    let span = self.span(&field_name);
                    self.owned_field(entity, &field, span, &written, rules);
                    skip.push(field);
                }
            }
            let skip: Vec<&str> = skip.iter().map(String::as_str).collect();
            let head = self.span(&key);
            self.fields_given(
                member.block(),
                entity,
                &[],
                settable,
                super::expr::Required::None,
                head,
                &skip,
            );
            if by_id {
                for (name, field_member) in tree::members(member.block()) {
                    if let Some(value) = field_member.value() {
                        self.one_step(entity, &value, &written);
                        if let Some(field) = tree::name_text(&name) {
                            self.stored_scale(entity, &field, &value, &written);
                        }
                    }
                }
            }
        }
        out
    }

    /// Whether a reference's value names a record that is surely there:
    /// `none`, or the `id` (or a reference to the same entity) of a record
    /// loaded earlier, which the store holds while the action's
    /// transaction lasts. Any other value may name one that isn't.
    pub(super) fn holds(&self, value: &Expr, target: &str) -> bool {
        let value = match value {
            Expr::ParenExpr(paren) => match paren.expr() {
                Some(inner) => inner,
                None => return false,
            },
            other => other.clone(),
        };
        if matches!(value, Expr::Literal(_)) && tree::written(value.syntax()) == "none" {
            return true;
        }
        if !matches!(value, Expr::FieldExpr(_)) {
            return false;
        }
        // The field read, as its host and path: `Shelf` and `id`.
        let Some((holder, path)) = self.facts.fields.get(&node_key(value.syntax())) else {
            return false;
        };
        let [name] = path.as_slice() else {
            return false;
        };
        let name = name.clone();
        // A caller's `id` (area 8): authentication read its record for
        // this request, as a record passed in was read before it.
        if let Some(kind) = [
            jadpo_std::http::PrincipalKind::User,
            jadpo_std::http::PrincipalKind::Service,
        ]
        .into_iter()
        .find(|kind| kind.type_name() == holder)
        {
            return name == "id"
                && self
                    .identity()
                    .variant(kind)
                    .is_some_and(|variant| variant.entity == target);
        }
        if self.callable_kind(holder) != Some(ItemKind::Entity) {
            return false;
        }
        if name == "id" {
            return holder == target;
        }
        self.writes
            .write_rules(holder)
            .and_then(|rules| rules.reference(&name))
            .is_some_and(|points| points == target)
    }

    /// A value an update by `id` sets (area 6, "Counters and other
    /// one-step updates"): it uses only the action's parameters, constants,
    /// `clock.now` and the record's stored fields, never a value read
    /// earlier in the action; and the database works out a stored field
    /// only with `+` and `-`, under constructions that can't fail. A value
    /// kept whole as its JSON is only copied, since JSON has no `+`; an
    /// amount of money adds in one currency, which the types prove, or code
    /// would have needed an `attempt` (chunk Q2).
    fn one_step(&mut self, entity: &str, value: &Expr, written: &str) {
        let root = value.syntax().clone();
        // Kept in Redis, a record is worked out again from what is stored
        // as its action commits, only by adding whole numbers (chunk Q10).
        if self
            .writes
            .write_rules(entity)
            .is_some_and(|rules| rules.redis)
            && self.redis_one_step(entity, &root, written)
        {
            return;
        }
        // The arms after a construction that refuses: the executor works
        // out a failure's fields only when the update is refused, so they
        // may read what the action has, though never what is stored
        // (chunk Q2b).
        let arms: Vec<SyntaxNode> = std::iter::once(root.clone())
            .chain(root.descendants())
            .filter(|node| self.facts.refusing.contains_key(&node_key(node)))
            .filter_map(ast::RecordExpr::cast)
            .filter_map(|record| record.member_list())
            .map(|list| list.syntax().clone())
            .collect();
        for node in std::iter::once(root.clone()).chain(root.descendants().skip(1)) {
            if node.ancestors().any(|above| arms.contains(&above)) {
                if self.facts.stored.contains(&node_key(&node)) {
                    self.stored_operand(&node, &root, entity, written);
                }
                continue;
            }
            if let Some(name) = ast::NameRef::cast(node.clone())
                && let Some(local) = self.facts.reads.get(&node_key(name.syntax()))
                && let Some(fact) = self.facts.locals.get(*local)
                && fact.kind != LocalKind::Param
            {
                let span = self.span(&name);
                let what = match fact.kind {
                    LocalKind::Item => "a loop item",
                    LocalKind::Binding => "a binding",
                    LocalKind::Inline => "an inline parameter",
                    _ => "a variable",
                };
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_UPDATE_BY_ID_VALUE,
                        format!("`{written}` by `id` sets a value from `{}`, {what}", fact.name),
                    )
                    .at(span, what)
                    .reason(format!(
                        "An update by `id` is worked out by the database in one step, so its values use only the action's parameters, constants, `clock.now` and `{entity}`'s stored fields; a value read earlier could have changed by the time it writes."
                    ))
                    .next(format!(
                        "Load the record and update it, `{written}({}) {{ set: {{ ... }} }}`, or pass the value in as a parameter",
                        crate::case::to_snake(entity)
                    )),
                );
                return;
            }
            if let Some(call) = ast::CallExpr::cast(node.clone()) {
                let reach = self.facts.reaches.get(&node_key(call.syntax()));
                let effect = matches!(
                    reach,
                    Some(Reach::Entity { .. })
                        | Some(Reach::Callable {
                            kind: ItemKind::Action | ItemKind::Query | ItemKind::Fixture,
                            ..
                        })
                );
                if effect {
                    let span = self.span(&call);
                    self.out.push(
                        Diagnostic::new(
                            &rule::DATA_UPDATE_BY_ID_VALUE,
                            format!("`{written}` by `id` sets a value from a call that reads or writes"),
                        )
                        .at(span, "reads or writes")
                        .reason(format!(
                            "An update by `id` is worked out by the database in one step, so its values use only the action's parameters, constants, `clock.now` and `{entity}`'s stored fields."
                        ))
                        .next("Make the call before the update, and load the record to update it"),
                    );
                    return;
                }
            }
            if self.facts.stored.contains(&node_key(&node)) {
                // A value kept whole as its JSON is copied as it is, and an
                // amount of money worked out in its minor units, its
                // currency the one both sides' types fix (chunk Q2).
                self.stored_operand(&node, &root, entity, written);
            }
        }
    }

    /// What an update by `id` of an entity kept in Redis works out from
    /// what is stored (area 6, "Reading and writing entities in Redis";
    /// chunk Q10): a copy of a stored field, or whole numbers added and
    /// taken away, under constructions that can't fail. Whether it
    /// reported anything.
    fn redis_one_step(&mut self, entity: &str, root: &SyntaxNode, written: &str) -> bool {
        let stored: Vec<SyntaxNode> = std::iter::once(root.clone())
            .chain(root.descendants())
            .filter(|node| self.facts.stored.contains(&node_key(node)))
            .collect();
        for node in stored {
            let mut child = node.clone();
            while child != *root {
                let Some(parent) = child.parent() else {
                    break;
                };
                let refused = match parent.kind() {
                    SyntaxKind::BIN_EXPR => {
                        let whole = self
                            .facts
                            .types
                            .get(&node_key(&parent))
                            .is_some_and(|ty| self.table.representation(ty) == Some(Prim::Int));
                        (!whole).then_some((
                            "not a whole number",
                            "a value worked out from what is stored that isn't a whole number",
                            "Jadpo works out what an update by `id` stores again as its action commits, against the record as Redis holds it then, adding and taking away whole numbers, as a counter does; anything else needs the record loaded first.",
                        ))
                    }
                    SyntaxKind::RECORD_EXPR
                        if self.facts.refusing.contains_key(&node_key(&parent)) =>
                    {
                        Some((
                            "refuses",
                            "a construction that refuses what is stored",
                            "A refusal is checked by the statement that writes, in the database; a write to Redis is worked out in Jadpo's own code as its action commits, with no statement to check it.",
                        ))
                    }
                    _ => None,
                };
                if let Some((label, what, why)) = refused {
                    let span = crate::tree::node_span(self.path, &parent);
                    let store = self
                        .writes
                        .write_rules(entity)
                        .map(|_| entity.to_string())
                        .unwrap_or_default();
                    let _ = store;
                    self.out.push(
                        Diagnostic::new(
                            &rule::DATA_REDIS_UNSUPPORTED,
                            format!("`{entity}` is kept in Redis, which can't keep {what}"),
                        )
                        .at(span, label)
                        .reason(format!(
                            "{why} `{written}` by `id` adds to a stored whole number, or copies a stored field, and nothing more."
                        ))
                        .next(format!(
                            "Load the record and update it, `{written}({}) {{ set: {{ ... }} }}`, or keep `{entity}` in a PostgreSQL store",
                            crate::case::to_snake(entity)
                        )),
                    );
                    return true;
                }
                child = parent;
            }
        }
        false
    }

    /// A decimal the database adds to, or subtracts from, a stored field
    /// keeps no more places than the field's `scale` (area 6, "Counters"):
    /// PostgreSQL rounds the sum half away from zero, Jadpo half to even,
    /// so a value with more places could be stored differently from how
    /// Jadpo would keep it.
    fn stored_scale(&mut self, entity: &str, field: &str, value: &Expr, written: &str) {
        let target = Ty::Field(entity.to_string(), vec![field.to_string()]);
        if self.table.representation(&target) != Some(Prim::Decimal) {
            return;
        }
        let Some(scale) = self
            .table
            .rule_chain(&target)
            .into_iter()
            .find_map(|(_, rules)| rules.scale)
        else {
            return;
        };
        let root = value.syntax().clone();
        let holds_stored = |node: &SyntaxNode| {
            std::iter::once(node.clone())
                .chain(node.descendants())
                .any(|n| self.facts.stored.contains(&node_key(&n)))
        };
        let mut found: Option<(Expr, Option<u32>)> = None;
        for node in std::iter::once(root.clone()).chain(root.descendants()) {
            let Some(binary) = ast::BinExpr::cast(node.clone()) else {
                continue;
            };
            if !binary.op().is_some_and(|op| matches!(op.text(), "+" | "-")) {
                continue;
            }
            let (Some(lhs), Some(rhs)) = (binary.lhs(), binary.rhs()) else {
                continue;
            };
            if !holds_stored(lhs.syntax()) && !holds_stored(rhs.syntax()) {
                continue;
            }
            for operand in [lhs, rhs] {
                if holds_stored(operand.syntax()) {
                    continue;
                }
                let places = self.decimal_places(&operand);
                if places.is_none_or(|places| places > scale) {
                    found = Some((operand, places));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        let Some((operand, places)) = found else {
            return;
        };
        let shown = tree::written(operand.syntax());
        let span = self.span(&operand);
        let (label, how) = match places {
            Some(places) => (
                format!("{places} decimal places"),
                format!("`{shown}` has {places}"),
            ),
            None => (
                "any number of places".to_string(),
                format!("`{shown}` is a decimal whose type sets no `scale`"),
            ),
        };
        self.out.push(
            Diagnostic::new(
                &rule::DATA_STORED_DECIMAL_SCALE,
                format!("`{written}` adds a decimal with more places than `{entity}.{field}` keeps"),
            )
            .at(span, label)
            .reason(format!(
                "The database works `{entity}.{field}` out in one step, and keeps it at `scale: {scale}`; {how}, and PostgreSQL would round the result half away from zero where Jadpo rounds half to even, so the stored value could differ from Jadpo's."
            ))
            .next(format!(
                "Give the value at most {scale} decimal places, or a type with `scale: {scale}` or fewer"
            )),
        );
    }

    /// How many decimal places a value can have: a literal's own, a whole
    /// number's none, or its type's `scale`; `None` when nothing bounds it.
    fn decimal_places(&self, expr: &Expr) -> Option<u32> {
        let inner = match expr {
            Expr::ParenExpr(paren) => paren.expr()?,
            other => other.clone(),
        };
        if let crate::types::Const::Number { value, .. } = crate::types::Const::from_expr(&inner) {
            return Some(value.scale);
        }
        let ty = self.facts.types.get(&node_key(inner.syntax()))?;
        match self.table.representation(ty) {
            Some(Prim::Int) => Some(0),
            Some(Prim::Decimal) => self
                .table
                .rule_chain(ty)
                .into_iter()
                .find_map(|(_, rules)| rules.scale),
            _ => None,
        }
    }

    /// A stored field inside a value: it may stand alone, or under `+`,
    /// `-`, brackets and constructions that can't fail, which the database
    /// works out exactly as Jadpo would.
    fn stored_operand(
        &mut self,
        stored: &SyntaxNode,
        root: &SyntaxNode,
        entity: &str,
        written: &str,
    ) {
        let mut child = stored.clone();
        while child != *root {
            let Some(parent) = child.parent() else {
                return;
            };
            let allowed = match parent.kind() {
                SyntaxKind::PAREN_EXPR | SyntaxKind::ARG | SyntaxKind::ARG_LIST => true,
                SyntaxKind::BIN_EXPR => match ast::BinExpr::cast(parent.clone()) {
                    Some(binary)
                        if binary.op().is_some_and(|op| matches!(op.text(), "+" | "-")) =>
                    {
                        if let Some((shown, kinds)) = self.mixed_sum(&binary) {
                            let span = crate::tree::node_span(self.path, &parent);
                            self.out.push(
                                Diagnostic::new(
                                    &rule::DATA_UPDATE_BY_ID_VALUE,
                                    format!("`{written}` by `id` works out `{shown}`, which the database can't"),
                                )
                                .at(span, kinds)
                                .reason(format!(
                                    "The database works out a value from `{entity}`'s stored fields with `+` and `-` between values of one kind, numbers, text, durations or amounts of money in one currency, which give the same result in SQL as in Jadpo; anything else needs the record loaded first."
                                ))
                                .next(format!(
                                    "Load the record and update it, `{written}({}) {{ set: {{ ... }} }}`",
                                    crate::case::to_snake(entity)
                                )),
                            );
                            return;
                        }
                        true
                    }
                    _ => false,
                },
                SyntaxKind::PREFIX_EXPR => ast::PrefixExpr::cast(parent.clone())
                    .and_then(|prefix| prefix.op())
                    .is_some_and(|op| op.kind() == SyntaxKind::MINUS),
                SyntaxKind::CALL_EXPR => {
                    let key = node_key(&parent);
                    match self.facts.reaches.get(&key) {
                        Some(Reach::Construct(target)) => {
                            let target = target.clone();
                            let breakable = match self.facts.constructions.get(&key) {
                                Some(Fallible::Construction(rules)) => rules.clone(),
                                _ => Vec::new(),
                            };
                            // The block after it, mapping the rules it can
                            // break (chunk Q2b).
                            let refusing = parent
                                .parent()
                                .filter(|record| record.kind() == SyntaxKind::RECORD_EXPR)
                                .and_then(|record| {
                                    self.facts.refusing.get(&node_key(&record)).cloned()
                                });
                            if refusing.as_ref().is_some_and(|refusing| refusing.unsure) {
                                return;
                            }
                            if !breakable.is_empty()
                                && let Some(call) = ast::CallExpr::cast(parent.clone())
                            {
                                let span = crate::tree::node_span(self.path, &parent);
                                if self.stored_unproven(
                                    &call,
                                    &target,
                                    &breakable,
                                    refusing.as_ref(),
                                    span,
                                    entity,
                                    written,
                                ) {
                                    return;
                                }
                            }
                            true
                        }
                        _ => false,
                    }
                }
                // The construction a block of arms follows (chunk Q2b).
                SyntaxKind::RECORD_EXPR => {
                    self.facts.refusing.contains_key(&node_key(&parent))
                        && ast::RecordExpr::cast(parent.clone())
                            .and_then(|record| record.expr())
                            .is_some_and(|head| *head.syntax() == child)
                }
                _ => false,
            };
            if !allowed {
                let span = crate::tree::node_span(self.path, stored);
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_UPDATE_BY_ID_VALUE,
                        format!(
                            "`{written}` by `id` works out a stored field with more than `+` and `-`"
                        ),
                    )
                    .at(span, "stored value")
                    .reason(format!(
                        "The database works out a value from `{entity}`'s stored fields in one step, with `+` and `-`, which give the same result in SQL as in Jadpo; anything else needs the record loaded first."
                    ))
                    .next(format!(
                        "Load the record and update it, `{written}({}) {{ set: {{ ... }} }}`",
                        crate::case::to_snake(entity)
                    )),
                );
                return;
            }
            child = parent;
        }
    }

    /// A construction over stored fields that could break `breakable`,
    /// its type's rules the ranges don't prove: reported unless a block
    /// after it maps every one (`refusing`), each a rule the database
    /// checks as Jadpo does (area 6, "A one-step update that refuses";
    /// chunk Q2b). Whether it was reported.
    #[allow(clippy::too_many_arguments)]
    fn stored_unproven(
        &mut self,
        call: &ast::CallExpr,
        target: &Ty,
        breakable: &[String],
        refusing: Option<&super::facts::Refusing>,
        span: Span,
        entity: &str,
        written: &str,
    ) -> bool {
        let unchecked: Vec<String> = breakable
            .iter()
            .filter(|rule| !self.checkable(target, rule))
            .cloned()
            .collect();
        let shown = call
            .expr()
            .map(|callee| format!("{}(...)", tree::written(callee.syntax())))
            .unwrap_or_default();
        let problem = if !unchecked.is_empty() {
            let rules = self.written_rules(call, &unchecked);
            Diagnostic::new(
                &rule::DATA_STORED_VALUE_UNPROVEN,
                format!(
                    "`{written}` by `id` could store a value that breaks {rules}, which the database can't check"
                ),
            )
            .at(span, "worked out by the database")
            .reason(format!(
                "The database works out a value from `{entity}`'s stored fields when it writes, so it would check the value too, and it checks only a number's, an amount's or a duration's `min` and `max` and text's lengths as Jadpo does."
            ))
            .next(format!(
                "Load the record and build the value with `attempt` before `{written}`, or loosen the type's rules"
            ))
        } else if let Some(refusing) = refusing {
            if refusing.uncovered.is_empty() {
                return false;
            }
            let rules = self.written_rules(call, &refusing.uncovered);
            let first = &refusing.uncovered[0];
            let (them, it) = if refusing.uncovered.len() == 1 {
                ("it", "it")
            } else {
                ("them", "each")
            };
            Diagnostic::new(
                &rule::DATA_STORED_VALUE_UNPROVEN,
                format!(
                    "`{written}` by `id` could store a value that breaks {rules}, and nothing maps {them}"
                ),
            )
            .at(span, "worked out by the database")
            .reason(format!(
                "The database works out a value from `{entity}`'s stored fields when it writes, and checks each rule the block after `{shown}` maps; {it} needs an arm naming the `conflict` failure the caller gets, or `invalid:` covers every rule without its own."
            ))
            .next(format!(
                "Add `{first}: SomeFailure` to the block, naming a `conflict` failure, or `invalid: SomeFailure` to cover every rule without an arm"
            ))
        } else {
            let rules = self.written_rules(call, breakable);
            let first = &breakable[0];
            Diagnostic::new(
                &rule::DATA_STORED_VALUE_UNPROVEN,
                format!("`{written}` by `id` could store a value that breaks {rules}"),
            )
            .at(span, "worked out by the database")
            .reason(format!(
                "The database works out a value from `{entity}`'s stored fields when it writes, so nothing checks it before it is stored: the declared ranges must prove it follows its type's rules, or a block after the construction must map each rule it can break to a failure, which the statement then checks."
            ))
            .next(format!(
                "Map each rule in a block after the construction, `{shown} {{ {first}: SomeFailure }}`, naming a `conflict` failure, or loosen the type's rules"
            ))
        };
        self.out.push(problem);
        true
    }

    /// Whether the database checks `rule` of the type `target` as Jadpo
    /// does, in the statement that works the value out (chunk Q2b): `min`
    /// and `max` of a number, an amount of money (in minor units) or a
    /// duration, and `min_length` and `max_length` of text, which both
    /// count in characters. PostgreSQL's regular expressions and formats
    /// aren't Jadpo's.
    fn checkable(&self, target: &Ty, rule: &str) -> bool {
        let base = self.table.representation(target);
        match rule {
            "min" | "max" => matches!(
                base,
                Some(Prim::Int | Prim::Decimal | Prim::Money | Prim::Duration)
            ),
            "min_length" | "max_length" => base == Some(Prim::Text),
            _ => false,
        }
    }

    /// A `+` or `-` the database can't work out as Jadpo does: one whose
    /// operands are of two kinds, a whole number and a decimal aside, such
    /// as an `Instant` moved by a `Duration`, which SQL holds in columns of
    /// different types. Gives it as written, and its kinds.
    fn mixed_sum(&self, binary: &ast::BinExpr) -> Option<(String, String)> {
        let kind = |expr: &Expr| {
            let inner = match expr {
                Expr::ParenExpr(paren) => paren.expr()?,
                other => other.clone(),
            };
            self.facts
                .types
                .get(&node_key(inner.syntax()))
                .and_then(|ty| self.table.representation(ty))
        };
        let (left, right) = (kind(&binary.lhs()?)?, kind(&binary.rhs()?)?);
        let numbers = |kind: Prim| matches!(kind, Prim::Int | Prim::Decimal);
        if left == right || (numbers(left) && numbers(right)) {
            return None;
        }
        Some((
            tree::written(binary.syntax()),
            format!("{} and {}", left.name(), right.name()),
        ))
    }

    /// `Post.view_count` as a value: the stored field, which an update by
    /// `id` of that entity may read (area 6, "Counters"). Anywhere else it
    /// is a mistake. Its type, or `None` when `head` isn't an entity with
    /// that field.
    pub(super) fn stored_field(
        &mut self,
        head: &str,
        rest: &[ast::NameRef],
        expr: &Expr,
    ) -> Option<Ty> {
        if self.callable_kind(head) != Some(ItemKind::Entity) {
            return None;
        }
        let [field] = rest else { return None };
        let field = text(field);
        if self
            .table
            .field(head, std::slice::from_ref(&field))
            .is_none()
        {
            // A field this migration retires, which its entity's backfill
            // still reads (area 5, "Computed backfills").
            if self.stored.as_deref() == Some(head)
                && let Some(ty) = self.retired_field(&field)
            {
                self.facts.stored.insert(node_key(expr.syntax()));
                return Some(ty);
            }
            return None;
        }
        // No SQL reads a sealed field, so the database can't work a value
        // out from one (area 15; chunk P9).
        if crate::data::sealed::is_sealed(self.db, self.project, head, &field) {
            let span = self.span(expr);
            self.out.push(crate::data::sealed::used(
                head,
                &field,
                "A value the database works out",
                span,
                format!("Load the record, and read `{field}` from it in the action"),
            ));
            return Some(Ty::Error);
        }
        if self.stored.as_deref() == Some(head) {
            // A field this migration adds has no stored value yet (chunk
            // 5.8b).
            if self.context == super::Context::Backfill && self.added.contains(&field) {
                let span = self.span(expr);
                self.backfill_reads_added(span, &format!("{head}.{field}"));
                return Some(Ty::Error);
            }
            // A field this migration refits is read as its column holds
            // it, since a stored value may break its rules now (chunk Q3).
            if self.context == super::Context::Backfill
                && let Some(refitted) = self.refitted_field(&field)
            {
                let Some(ty) = refitted else {
                    let span = self.span(expr);
                    self.backfill_reads_refitted(span, &format!("{head}.{field}"));
                    return Some(Ty::Error);
                };
                self.facts.stored.insert(node_key(expr.syntax()));
                return Some(ty);
            }
            self.facts.stored.insert(node_key(expr.syntax()));
            return Some(self.table.field_type(head, &[field]));
        }
        let span = self.span(expr);
        if self.context == super::Context::Backfill {
            self.backfill_outside_row(span, &format!("{head}.{field}"), "another entity's field");
            return Some(Ty::Error);
        }
        let snake = crate::case::to_snake(head);
        let reason = match &self.stored {
            Some(other) => format!(
                "Only the record being updated is read as it is stored: this update by `id` writes `{other}`, not `{head}`."
            ),
            None => format!(
                "`{head}.{field}` is the value stored in the database when an update by `id` runs, which only that update's `set:` reads; elsewhere a record's field is read from the record loaded earlier."
            ),
        };
        self.out.push(
            Diagnostic::new(
                &rule::DATA_STORED_VALUE_OUTSIDE_UPDATE,
                format!("`{head}.{field}` is a stored value, read only by an update by `id`"),
            )
            .at(span, "stored value")
            .reason(reason)
            .next(format!(
                "Read it from a loaded record, `{snake}.{field}`, or use it in `{head}.update({snake}_id) {{ set: {{ ... }} }}`"
            )),
        );
        Some(Ty::Error)
    }

    // --- a record's version ---------------------------------------------------

    /// `expected_version: input.version` (area 6, "A change made from an
    /// old copy"; chunk Q16): a value of the entity's `RecordVersion`
    /// field. The field, when the entity keeps one.
    fn expected_version(
        &mut self,
        entity: &str,
        member: &ast::Member,
        rules: &WriteRules,
        written: &str,
    ) -> Option<String> {
        let Some(field) = rules.version.clone() else {
            let key = member.member_key();
            let span = key.map_or_else(|| self.span(member), |key| self.span(&key));
            self.walk(|walk| walk.member(member));
            // No edit: dropping the guard is the owner's choice, never a
            // mechanical fix.
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_EXPECTED_VERSION_UNVERSIONED,
                    format!("`{entity}` keeps no version for `{written}` to expect"),
                )
                .at(span, "no `RecordVersion`")
                .reason(format!(
                    "`expected_version:` lets the change go ahead only while the stored version is the one the client read, so its entity keeps one: a field typed `RecordVersion`, which Jadpo sets to 1 on create and moves on with every change. `{entity}` has none."
                ))
                .next(format!(
                    "Add `version: RecordVersion` to `{entity}` and send it out and back, or remove `expected_version: ...`"
                )),
            );
            return None;
        };
        let value = member.value()?;
        let expected = Ty::Field(entity.to_string(), vec![field.clone()]);
        self.check(&value, &expected);
        Some(field)
    }

    // --- rules across an entity's fields ------------------------------------

    /// The rules across `entity`'s fields a write can break (area 5, "Rules
    /// across an entity's fields"; chunk Q14): a create, every rule; an
    /// update, a patch or a transition, each rule over a field it writes.
    /// A rule the values `set:` gives prove, as a construction's are
    /// proved, takes no arm: those come back second. A change by `id` that
    /// leaves a field the rule reads as it is, or works one out from what
    /// is stored, and a transition, check the rule in their statement,
    /// which needs the rule's exact SQL form; one without it is
    /// `data.stored_value_unproven`, its next step loading the record.
    #[allow(clippy::too_many_arguments)]
    fn rule_breaches(
        &mut self,
        entity: &str,
        op: WriteOp,
        rules: &WriteRules,
        sets: &BTreeSet<String>,
        given: &BTreeMap<String, Expr>,
        by_id: bool,
        transition: Option<&str>,
        head_span: &Span,
        written: &str,
    ) -> (Vec<Breach>, Vec<String>) {
        let mut out = Vec::new();
        let mut proved = Vec::new();
        if op == WriteOp::Delete && transition.is_none() {
            return (out, proved);
        }
        for rule in &rules.rules {
            let writes = op == WriteOp::Create || rule.reads.iter().any(|f| sets.contains(f));
            if !writes {
                continue;
            }
            // A transition's values are its lifecycle's, which no proof
            // reads.
            let empty = BTreeMap::new();
            let values = if transition.is_some() { &empty } else { given };
            if let super::across::Truth::Holds(_) = self.truth(&rule.condition, values, entity) {
                proved.push(rule.name.clone());
                continue;
            }
            out.push(Breach::Rule {
                entity: entity.to_string(),
                name: rule.name.clone(),
            });
            let left: Vec<&String> = rule
                .reads
                .iter()
                .filter(|field| {
                    given
                        .get(*field)
                        .is_none_or(|value| self.reads_stored(value, entity))
                })
                .collect();
            let in_statement =
                op == WriteOp::Update && transition.is_none() && by_id && !left.is_empty();
            let transitioned = transition.is_some();
            if (in_statement || transitioned) && !rule.sql {
                let fields: Vec<String> = left.iter().map(|f| format!("`{f}`")).collect();
                let shown = format!("{entity}.{}", rule.name);
                let (message, next) = if transitioned {
                    (
                        format!(
                            "`{written}` could store a record that breaks `{shown}`, which the database can't check"
                        ),
                        format!(
                            "Write `{shown}` as comparisons of fields that can't be `none`, which the database checks as Jadpo does, or remove it"
                        ),
                    )
                } else {
                    (
                        format!(
                            "`{written}` by `id` leaves {} as stored, and the database can't check `{shown}`",
                            crate::and_list(&fields)
                        ),
                        format!(
                            "Load the record and update it, `{entity}.update(<record>)`, so the rule is checked before the statement, or give {} in `set:`",
                            crate::and_list(&fields)
                        ),
                    )
                };
                self.out.push(
                    Diagnostic::new(&rule::DATA_STORED_VALUE_UNPROVEN, message)
                        .at(head_span.clone(), "checked by the database")
                        .reason(format!(
                            "A change the database works out from the stored record checks `{shown}` in its statement, against the values stored, and its condition has no SQL form PostgreSQL works out as Jadpo does: it reads a field that may be `none`, one kept as JSON or sealed, or uses a `match`, a call, or an ordering of text."
                        ))
                        .next(next),
                );
            }
        }
        (out, proved)
    }

    /// Whether `value`, set on a field of `entity`, reads what is stored:
    /// `Entity.field`, worked out by the database (area 6, "Counters and
    /// other one-step updates").
    fn reads_stored(&self, value: &Expr, entity: &str) -> bool {
        value
            .syntax()
            .descendants()
            .filter_map(ast::FieldExpr::cast)
            .any(|field| {
                matches!(field.expr(), Some(Expr::NameRef(name)) if tree::name_ref_text(&name).as_deref() == Some(entity))
            })
    }

    // --- conflicts ----------------------------------------------------------

    /// `conflict: { Rule: Failure }`: each rule the write can break mapped
    /// once to a `conflict` failure, with no catch-all (area 6, "Write failures"). The arms that map a rule.
    #[allow(clippy::too_many_arguments)]
    fn conflicts(
        &mut self,
        entity: &str,
        op: WriteOp,
        conflict: Option<&ast::Member>,
        breakable: &[Breach],
        rules: &WriteRules,
        head_span: &Span,
        written: &str,
        proved: &[String],
    ) -> Vec<(ast::Member, Breach, String)> {
        let mut out: Vec<(ast::Member, Breach, String)> = Vec::new();
        let mut first: BTreeMap<Breach, Span> = BTreeMap::new();
        let mut unknown = false;
        let mut unbreakable: Vec<(Arm, Breach)> = Vec::new();
        if let Some(conflict) = conflict {
            if conflict.block().is_none()
                && let Some(value) = conflict.value()
            {
                self.walk(|walk| walk.expr(&value));
                let span = self.span(&value);
                self.out.push(
                    Diagnostic::new(
                        &rule::DATA_WRITE_SECTION_UNEXPECTED,
                        "`conflict:` maps each rule in a block",
                    )
                    .at(span, "one failure for every rule")
                    .reason("Each rule a write can break is mapped on its own line, keyed by the rule, so there is no catch-all.")
                    .next(format!(
                        "Write `conflict: {{ {}: ... }}`",
                        breakable.first().map_or_else(|| format!("{entity}.rule"), Breach::written)
                    )),
                );
            }
            for item in conflict.block().iter().flat_map(|list| list.member_items()) {
                let MemberItem::Member(member) = item else {
                    continue;
                };
                let value = member.value();
                if let Some(value) = &value {
                    self.resolved_by(|names, out| {
                        names.mapped(value, out);
                    });
                }
                let Some(key) = member.member_key() else {
                    continue;
                };
                let arm = Arm {
                    key: tree::written(key.syntax()),
                    key_span: self.span(&key),
                    member: member.clone(),
                    value: value.clone(),
                };
                let failure = value.as_ref().and_then(|v| self.failure_given(v));
                let names: Vec<String> = key.names().filter_map(|n| tree::name_text(&n)).collect();
                let rule = match names.as_slice() {
                    [holder, name] => self.breach(holder, name),
                    _ => None,
                };
                let Some(rule) = rule else {
                    self.conflict_unknown(&arm, entity, written, breakable, rules);
                    unknown = true;
                    continue;
                };
                if let Some(earlier) = first.get(&rule) {
                    self.duplicate_mapping(&arm, earlier.clone());
                    continue;
                }
                first.insert(rule.clone(), arm.key_span.clone());
                // What a `when:` can refuse isn't known until the mistake in
                // it, already reported, is put right.
                let unread = matches!(&rule, Breach::Transition { entity, name }
                    if self
                        .writes
                        .write_rules(entity)
                        .and_then(|rules| rules.transition(name))
                        .is_some_and(|transition| transition.unread));
                if !unread && !breakable.contains(&rule) {
                    unbreakable.push((arm, rule));
                    continue;
                }
                if let Some(failure) = failure {
                    self.mapping_kind(&arm, &failure, "conflict");
                    out.push((member, rule, failure));
                }
            }
        }
        let unmapped: Vec<String> = breakable
            .iter()
            .filter(|rule| !first.contains_key(rule))
            .map(Breach::written)
            .collect();
        // An arm for a rule this write can't break was most likely meant
        // for one it can: it says so, and the rule isn't reported again.
        let rejected = unknown || !unbreakable.is_empty();
        for (arm, rule) in &unbreakable {
            self.conflict_cannot_break(arm, rule, entity, op, written, unmapped.first(), proved);
        }
        // A test's write is refused whole (`semantic.not_callable`), so
        // what it would map is no step towards the fix.
        let unmapped: Vec<String> = if rejected || self.test {
            Vec::new()
        } else {
            unmapped
        };
        if let Some(first_rule) = unmapped.first() {
            let listed: Vec<String> = unmapped.iter().map(|r| format!("`{r}`")).collect();
            let (them, each) = if unmapped.len() == 1 {
                ("it", "it needs")
            } else {
                ("them", "each needs")
            };
            let transition = breakable.iter().find(|rule| {
                matches!(rule, Breach::Transition { .. }) && !first.contains_key(rule)
            });
            let version = breakable
                .iter()
                .find(|rule| matches!(rule, Breach::Version { .. }) && !first.contains_key(rule));
            let across = breakable
                .iter()
                .find(|rule| matches!(rule, Breach::Rule { .. }) && !first.contains_key(rule));
            let total = breakable
                .iter()
                .find(|rule| matches!(rule, Breach::Total { .. }) && !first.contains_key(rule));
            let why = match (transition, op) {
                _ if version.is_some() && unmapped.len() == 1 => format!(
                    "`{written}` is refused when the stored version isn't the one `expected_version:` gives, as when someone else changed the record since it was read"
                ),
                (Some(rule), _) => format!(
                    "`{}` is refused when its `when:` doesn't hold for the record, which is still there and visible",
                    rule.written()
                ),
                (None, _) if across.is_some() => "A write is refused when the record it would store breaks a rule across its fields, which nothing it gives proves".to_string(),
                (None, _) if total.is_some() && unmapped.len() == 1 => format!(
                    "`{written}` is refused when it would take `{}` past the bound its type sets, however many requests add records at once",
                    total.map(Breach::written).unwrap_or_default()
                ),
                (None, WriteOp::Delete) => "A delete is refused while a `restricted` reference points at the record, or at one its delete cascades to".to_string(),
                _ => "A write is refused when it would give two records the same values a unique rule covers".to_string(),
            };
            self.out.push(
                Diagnostic::new(
                    &rule::DATA_CONFLICT_UNMAPPED,
                    format!("`{written}` can break {}, and nothing maps {them}", crate::and_list(&listed)),
                )
                .at(head_span.clone(), "can be refused")
                .reason(format!(
                    "{why}; {each} an arm in `conflict:` naming the `conflict` failure the caller gets, since there is no catch-all."
                ))
                .next(if conflict.is_some() {
                    format!("Add `{first_rule}: SomeFailure` to `conflict:`")
                } else {
                    format!("Add `conflict: {{ {first_rule}: SomeFailure }}` to the block")
                }),
            );
        }
        out
    }

    /// The rule a `conflict:` arm's key names: a unique rule or field of
    /// `holder`, or one of its references.
    fn breach(&self, holder: &str, name: &str) -> Option<Breach> {
        let rules = self.writes.write_rules(holder)?;
        // The identity, when a create may give it (chunk F2).
        if name == "id" && rules.supplied {
            return Some(Breach::Unique {
                entity: holder.to_string(),
                name: name.to_string(),
                field: true,
            });
        }
        if let Some(rule) = rules.unique(name) {
            return Some(Breach::Unique {
                entity: holder.to_string(),
                name: name.to_string(),
                field: rule.field,
            });
        }
        if rules.transition(name).is_some() {
            return Some(Breach::Transition {
                entity: holder.to_string(),
                name: name.to_string(),
            });
        }
        if rules.version.as_deref() == Some(name) {
            return Some(Breach::Version {
                entity: holder.to_string(),
                field: name.to_string(),
            });
        }
        if rules.rule(name).is_some() {
            return Some(Breach::Rule {
                entity: holder.to_string(),
                name: name.to_string(),
            });
        }
        if rules.limited.iter().any(|field| field == name) {
            return Some(Breach::Total {
                entity: holder.to_string(),
                field: name.to_string(),
            });
        }
        rules.reference(name).map(|_| Breach::Reference {
            entity: holder.to_string(),
            field: name.to_string(),
        })
    }

    fn conflict_unknown(
        &mut self,
        arm: &Arm,
        entity: &str,
        written: &str,
        breakable: &[Breach],
        rules: &WriteRules,
    ) {
        let mut known: Vec<String> = breakable.iter().map(Breach::written).collect();
        for name in rules
            .unique
            .iter()
            .map(|rule| &rule.name)
            .chain(rules.rules.iter().map(|rule| &rule.name))
        {
            let written = format!("{entity}.{name}");
            if !known.contains(&written) {
                known.push(written);
            }
        }
        let near = nearest(&arm.key, known.iter().map(String::as_str)).map(str::to_string);
        let rules_line = if breakable.is_empty() {
            format!("`{written}` can break no rule.")
        } else {
            let listed: Vec<String> = breakable
                .iter()
                .map(|b| format!("`{}`", b.written()))
                .collect();
            format!("`{written}` can break {}.", crate::and_list(&listed))
        };
        let problem = Diagnostic::new(
            &rule::DATA_CONFLICT_UNKNOWN,
            format!("`{}` names no unique rule or reference", arm.key),
        )
        .at(arm.key_span.clone(), "not a rule")
        .reason(format!(
            "A `conflict:` arm is keyed by the rule the store refuses, written `Entity.name`: a field with `unique: true`, a rule named in `unique:`, a rule across the entity's fields, a `restricted` reference that refuses a delete, a lifecycle transition whose `when:` can refuse it, a total whose type has a bound, or an `id` a create gives. {rules_line}{}",
            did_you_mean(near.as_deref())
        ));
        self.out.push(match near {
            Some(near) => problem
                .next(format!("Use `{near}` instead of `{}`", arm.key))
                .edit(arm.key_span.clone(), near),
            None => problem.next(format!("Remove `{}: ...`", arm.key)),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn conflict_cannot_break(
        &mut self,
        arm: &Arm,
        rule: &Breach,
        entity: &str,
        op: WriteOp,
        written: &str,
        meant: Option<&String>,
        proved: &[String],
    ) {
        let reason = match (rule, op) {
            (Breach::Version { entity: holder, .. }, _) if holder != entity => format!(
                "`{written}` writes `{entity}`, so only `{entity}`'s own version can refuse it."
            ),
            (Breach::Version { .. }, WriteOp::Create) => {
                "A create makes a new record, at version 1, so no copy of it can be out of date."
                    .to_string()
            }
            (Breach::Version { .. }, _) => format!(
                "`{written}` gives no `expected_version:`, so it changes the record whatever version it holds, and a stale copy can't refuse it."
            ),
            (Breach::Rule { entity: holder, .. }, _) if holder != entity => {
                format!("`{written}` writes `{entity}`, so it can break only `{entity}`'s rules.")
            }
            (Breach::Rule { .. }, WriteOp::Delete) => {
                "A delete removes a record, so it never breaks a rule across its fields."
                    .to_string()
            }
            (Breach::Rule { name, .. }, _) if proved.contains(name) => format!(
                "The values `{written}` gives prove `{}`, so it never refuses the write.",
                rule.written()
            ),
            (Breach::Rule { .. }, _) => format!(
                "`{written}` writes none of the fields `{}` reads, so it can't break it.",
                rule.written()
            ),
            (
                Breach::Transition {
                    entity: holder,
                    name,
                },
                _,
            ) => {
                let guarded = self
                    .writes
                    .write_rules(holder)
                    .and_then(|rules| rules.transition(name))
                    .is_some_and(|t| t.guarded);
                if holder == entity && written == format!("{holder}.{name}") && !guarded {
                    format!(
                        "`{holder}.{name}`'s `when:` asks only what `visible:` says already: a record it doesn't hold for is hidden, which is `{holder}NotFound`, never a conflict."
                    )
                } else {
                    format!(
                        "Only `{holder}.{name}` itself is refused by that transition's `when:`; `{written}` doesn't run it."
                    )
                }
            }
            (
                Breach::Reference {
                    entity: holder,
                    field,
                },
                WriteOp::Create | WriteOp::Update,
            ) if holder == entity => {
                let target = self
                    .writes
                    .write_rules(holder)
                    .and_then(|rules| rules.reference(field))
                    .unwrap_or_default()
                    .to_string();
                format!(
                    "A reference naming a record that isn't there reports `{target}NotFound`, which `attempt` passes on; only a delete is refused by a reference, as a conflict."
                )
            }
            (
                Breach::Reference {
                    entity: holder,
                    field,
                },
                _,
            ) => format!(
                "Deleting a `{entity}` is refused only by a `restricted` reference to it, or to a record its delete cascades to; `{holder}.{field}` isn't one."
            ),
            (
                Breach::Total {
                    entity: holder,
                    field,
                },
                WriteOp::Delete,
            ) => format!(
                "A delete takes a record off `{holder}.{field}`, and every record it counts adds to it alike, so taking one off never passes its bound."
            ),
            (
                Breach::Total {
                    entity: holder,
                    field,
                },
                _,
            ) => {
                let counts = self.writes.write_rules(entity).is_some_and(|rules| {
                    rules
                        .counted_in
                        .iter()
                        .any(|total| total.entity == *holder && total.field == *field)
                });
                if counts {
                    format!(
                        "`{written}` never adds a `{entity}` to `{holder}.{field}`: it changes none of the fields that could, or the values it gives leave the record out of what the total counts, so it never passes its bound."
                    )
                } else {
                    format!(
                        "`{holder}.{field}` doesn't count `{entity}` records with a bound, so `{written}` never passes it."
                    )
                }
            }
            (Breach::Unique { .. }, WriteOp::Delete) => {
                "A delete removes a record, so it never breaks a unique rule.".to_string()
            }
            (Breach::Unique { entity: holder, .. }, _) if holder != entity => format!(
                "`{written}` writes `{entity}`, so it can break only `{entity}`'s unique rules."
            ),
            // The identity (chunk F2): only a create that gives it.
            (Breach::Unique { name, .. }, WriteOp::Create) if name == "id" => {
                format!("`{written}` gives no `id`, so Jadpo generates one, which no record holds.")
            }
            (Breach::Unique { name, .. }, _) if name == "id" => format!(
                "`{written}` changes a record that is there, and nothing changes a record's `id`."
            ),
            (Breach::Unique { .. }, _) => format!(
                "`{written}` sets none of the fields `{}` covers, so it can't break it.",
                rule.written()
            ),
        };
        let removal = crate::tree::removal(self.path, &arm.member);
        let problem = Diagnostic::new(
            &rule::DATA_CONFLICT_CANNOT_BREAK,
            format!(
                "`{written}` can't break `{}`, so it takes no arm",
                rule.written()
            ),
        )
        .at(arm.key_span.clone(), "never runs");
        self.out.push(match meant {
            Some(meant) => problem
                .reason(format!(
                    "{reason} It can break `{meant}`, which no arm maps."
                ))
                .next(format!("Use `{meant}` instead of `{}`", arm.key))
                .edit(arm.key_span.clone(), meant.clone()),
            None => problem
                .reason(reason)
                .next(format!("Remove `{}: ...`", arm.key))
                .edit(removal, ""),
        });
    }
}

/// A value a write gives a field, as far as a total's condition is
/// decided by it (chunk Q17).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Fixed {
    /// `none`.
    None,
    /// Some value that isn't `none`, such as `clock.now`.
    Some,
    Bool(bool),
    /// An enum's variant, by name.
    Variant(String),
}

impl Fixed {
    fn of_expr(expr: &Expr) -> Option<Fixed> {
        use crate::types::Const;
        match Const::from_expr(expr) {
            Const::None => Some(Fixed::None),
            Const::Bool(value) => Some(Fixed::Bool(value)),
            Const::Path(path) if path.len() == 2 && path[0] == "clock" && path[1] == "now" => {
                Some(Fixed::Some)
            }
            Const::Path(path) if path.len() == 2 => Some(Fixed::Variant(path[1].clone())),
            Const::Number { .. } | Const::Str(_) | Const::Duration(_) => Some(Fixed::Some),
            _ => None,
        }
    }

    fn of_value(value: &crate::data::queries::Value) -> Option<Fixed> {
        use crate::data::queries::Value;
        match value {
            Value::Literal(jadpo_std::Literal::None) => Some(Fixed::None),
            Value::Literal(jadpo_std::Literal::Bool(value)) => Some(Fixed::Bool(*value)),
            Value::Literal(_) | Value::Now => Some(Fixed::Some),
            Value::Variant { variant, .. } => Some(Fixed::Variant(variant.clone())),
            _ => None,
        }
    }
}

/// Whether `condition` is false of every record holding the values `fixed`
/// gives: one part of an `and`, or every part of an `or`, false; a test of
/// `none`, a `Bool` or a variant against the value given.
fn surely_false(
    condition: &crate::data::queries::Condition,
    fixed: &BTreeMap<String, Fixed>,
) -> bool {
    use crate::data::queries::{Compare, Condition, Value};
    match condition {
        Condition::And(parts) => parts.iter().any(|part| surely_false(part, fixed)),
        Condition::Or(parts) => parts.iter().all(|part| surely_false(part, fixed)),
        Condition::IsNone { field, negated } => match fixed.get(field) {
            Some(Fixed::None) => *negated,
            Some(_) => !*negated,
            None => false,
        },
        Condition::Compare {
            field,
            op: op @ (Compare::Equal | Compare::NotEqual),
            value,
        } => {
            let equal = match (fixed.get(field), value) {
                (Some(Fixed::Bool(given)), Value::Literal(jadpo_std::Literal::Bool(tested))) => {
                    given == tested
                }
                (Some(Fixed::Variant(given)), Value::Variant { variant, .. }) => given == variant,
                _ => return false,
            };
            if *op == Compare::Equal { !equal } else { equal }
        }
        _ => false,
    }
}

/// The rules a write can break (area 6, "When a write is refused"): a
/// create, every unique rule; an update, each unique rule over a field it
/// sets; a delete, each reference that refuses it.
pub(crate) fn breakable(
    entity: &str,
    op: WriteOp,
    rules: &WriteRules,
    sets: &BTreeSet<String>,
    transition: Option<&str>,
) -> Vec<Breach> {
    if let Some(name) = transition {
        // A transition is an update of the fields it sets, refused when
        // its `when:` doesn't hold; even `delete` keeps the row.
        let mut out = breakable(entity, WriteOp::Update, rules, sets, None);
        if rules.transition(name).is_some_and(|rule| rule.guarded) {
            out.push(Breach::Transition {
                entity: entity.to_string(),
                name: name.to_string(),
            });
        }
        return out;
    }
    // A create that gives its record's `id` can find it taken (area 5,
    // "Ids the client makes"; chunk F2): the identity, keyed `Note.id`.
    let identity =
        (op == WriteOp::Create && rules.supplied && sets.contains("id")).then(|| Breach::Unique {
            entity: entity.to_string(),
            name: "id".to_string(),
            field: true,
        });
    match op {
        WriteOp::Create | WriteOp::Update => identity
            .into_iter()
            .chain(
                rules
                    .unique
                    .iter()
                    .filter(|rule| {
                        op == WriteOp::Create || rule.fields.iter().any(|f| sets.contains(f))
                    })
                    .map(|rule| Breach::Unique {
                        entity: entity.to_string(),
                        name: rule.name.clone(),
                        field: rule.field,
                    }),
            )
            // A total with a bound counting the record: a create adds it,
            // and a change to what moves a record into it may (chunk Q17).
            .chain(
                rules
                    .counted_in
                    .iter()
                    .filter(|total| {
                        op == WriteOp::Create || total.moved_by.iter().any(|f| sets.contains(f))
                    })
                    .map(|total| Breach::Total {
                        entity: total.entity.clone(),
                        field: total.field.clone(),
                    }),
            )
            .collect(),
        WriteOp::Delete => rules
            .restricting
            .iter()
            .map(|(holder, field)| Breach::Reference {
                entity: holder.clone(),
                field: field.clone(),
            })
            .collect(),
    }
}
