//! An invitation entity's `invitation:` (area 9, "Joining by an
//! invitation"; chunk F3): the record an owner makes so that someone who
//! doesn't belong to a tenant yet can join it with a role. Its section
//! names four of its fields: `scope`, its tenancy reference; `token`, a
//! `Hash` field `unique: true` holding the digest of the token its link or
//! code carries; `role`, typed with the role enum of a membership held in
//! the tenant; and `expires`, an `Instant`.
//!
//! The compiler generates `<Entity>.redeem(token)` for it, which deletes
//! the record whose digest matches and hasn't expired and gives it back,
//! and lets a membership created from it in the same action join its
//! tenant ([`crate::policy`]'s reader, and `jadpo-plan`'s `joins`).

use std::collections::BTreeMap;
use std::sync::Arc;

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{AstNode, Expr, MemberItem};

use crate::data::{ConnectionKind, Entities, EntityModel};
use crate::lookups::{Lookup, Name};
use crate::tree::{self, node_span};
use crate::types::{Def, Prim, Ty, TypeView};

/// The parts an `invitation:` holds.
const PARTS: [&str; 4] = ["scope", "token", "role", "expires"];

/// The operation the compiler generates for an invitation entity.
pub const REDEEM: &str = "redeem";

/// An invitation entity's `invitation:`, resolved.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Invitation {
    /// The invitation entity: `CompanyInvitation`.
    pub entity: String,
    /// Its tenancy reference: `company_id`.
    pub scope: String,
    /// The tenant entity it refers to: `Company`.
    pub scope_entity: String,
    /// The `Hash` field holding the token's digest.
    pub token: String,
    /// The field holding the role the invitee joins with.
    pub role: String,
    /// That field's enum: `CompanyRole`.
    pub roles: String,
    /// The `Instant` after which it can't be redeemed.
    pub expires: String,
}

/// One entity's `invitation:`, read with its problems.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvitationRead {
    pub model: Option<Invitation>,
    pub problems: Vec<Diagnostic>,
}

fn invalid(span: Span, headline: String, label: &str, reason: &str, next: &str) -> Diagnostic {
    Diagnostic::new(&rule::POLICY_INVITATION_INVALID, headline)
        .at(span, label)
        .reason(reason)
        .next(next)
}

/// The invitation the entity called `name` declares.
#[salsa::tracked(returns(ref))]
pub fn invitation_read<'db>(
    db: &'db dyn Db,
    project: Project,
    name: Name<'db>,
) -> Option<InvitationRead> {
    let lookup = Lookup::new(db, project);
    let entity = Entities::new(db, project).get(name.text(db))?;
    let (path, decl) = super::entity_decl(&lookup, db, project, name.text(db))?;
    let found = super::sections(&decl, "invitation");
    let first = found.first()?;
    let mut problems = Vec::new();
    for again in found.iter().skip(1) {
        problems.push(
            invalid(
                super::key_span(&path, again),
                format!("`{}` declares `invitation:` twice", entity.name),
                "declared again",
                "An invitation entity joins one tenant with one role, so it says so once.",
                "Remove one `invitation:`",
            )
            .also(super::key_span(&path, first), "first declared here"),
        );
    }
    let at = super::key_span(&path, first);
    let mut parts: BTreeMap<String, (Span, Option<Expr>)> = BTreeMap::new();
    for item in first.block().iter().flat_map(|list| list.member_items()) {
        let MemberItem::Member(member) = item else {
            if let MemberItem::Elision(_) = item {
                continue;
            }
            problems.push(unknown_part(
                &path,
                item.syntax(),
                &tree::written(item.syntax()),
            ));
            continue;
        };
        let Some(key) = member.member_key() else {
            continue;
        };
        let word = tree::written(key.syntax());
        let span = node_span(&path, key.syntax());
        if !PARTS.contains(&word.as_str()) {
            problems.push(unknown_part(&path, key.syntax(), &word));
            continue;
        }
        if let Some((first_at, _)) = parts.get(&word) {
            problems.push(
                invalid(
                    span,
                    format!("`{word}:` is given twice"),
                    "given again",
                    "An invitation names each of its fields once, so there is never a question of which counts.",
                    &format!("Remove one `{word}:`"),
                )
                .also(first_at.clone(), "first given here"),
            );
            continue;
        }
        parts.insert(word, (span, member.value()));
    }
    for word in PARTS {
        if !parts.contains_key(word) {
            problems.push(invalid(
                at.clone(),
                format!("`{}`'s invitation has no `{word}:`", entity.name),
                &format!("no `{word}:`"),
                "An invitation names the tenant it joins (`scope:`, its tenancy reference), the `Hash` field holding its token's digest (`token:`), the role it joins with (`role:`) and when it stops working (`expires:`).",
                &format!("Add `{word}:` to the invitation"),
            ));
        }
    }
    // Where it is kept: redeeming it and the membership it lets in run in
    // one transaction, the second reading what the first gave back.
    let store_kind = crate::data::connections(db, project)
        .kind(entity.store.as_deref().unwrap_or(crate::data::MAIN));
    if entity.redis || store_kind == Some(ConnectionKind::D1) {
        let kept = if entity.redis { "Redis" } else { "D1" };
        problems.push(
            Diagnostic::new(
                &rule::POLICY_INVITATION_STORE_UNSUPPORTED,
                format!("`{}` is an invitation kept in {kept}", entity.name),
            )
            .at(at.clone(), format!("kept in {kept}"))
            .reason(format!(
                "Redeeming an invitation deletes it and gives it back, and the membership it lets in is created from what it gave back, in the same transaction. {}",
                if entity.redis {
                    "An entity kept in Redis has no transaction with the database the membership is in."
                } else {
                    "D1 runs an action's writes as one batch sent at its end, so no write can use what an earlier one gave back."
                }
            ))
            .next(format!("Keep `{}` in a PostgreSQL store", entity.name)),
        );
    }
    // What it can't keep beside: a redeemed invitation is gone for good.
    let beside = if entity.lifecycle.is_some() {
        Some("a `lifecycle:`, whose `delete` keeps the record")
    } else if entity.records_cache.is_some() {
        Some("a record cache, which would keep serving it once redeemed")
    } else if entity.audit.is_some() {
        Some("a history, which redeeming it wouldn't record")
    } else {
        None
    };
    if let Some(beside) = beside {
        problems.push(invalid(
            at.clone(),
            format!("`{}` is an invitation with {beside}", entity.name),
            "an invitation",
            "Redeeming an invitation deletes it for good in one statement, so it is used once: an invitation's entity keeps no lifecycle, record cache or history.",
            &format!("Remove it from `{}`", entity.name),
        ));
    }
    // Its not-found failure, raised for a wrong, used or expired token,
    // names no record, so a declared one carries nothing.
    let missing = format!("{}NotFound", entity.name);
    if lookup
        .fields(&missing)
        .is_some_and(|fields| !fields.is_empty())
    {
        problems.push(invalid(
            at.clone(),
            format!("`{missing}` has fields, and `{}` is an invitation", entity.name),
            "an invitation",
            &format!(
                "`{}.redeem` fails with `{missing}` for a wrong, used or expired token alike, which names no record, so the failure carries nothing that would tell them apart.",
                entity.name
            ),
            &format!("Remove the fields of `{missing}`, or leave it to the compiler"),
        ));
    }
    let field_named = |word: &str| -> Option<(String, Span, String)> {
        let (span, value) = parts.get(word)?;
        let written = value
            .as_ref()
            .map(|v| tree::written(v.syntax()))
            .unwrap_or_default();
        match value {
            Some(Expr::NameRef(name)) => Some((tree::name_ref_text(name)?, span.clone(), written)),
            _ => Some((String::new(), span.clone(), written)),
        }
    };
    let field_of = |name: &str| entity.fields.iter().find(|field| field.name == name);
    // `scope:`: its tenancy reference.
    let tenancy = super::entity_policy(db, project, Name::new(db, entity.name.clone()))
        .as_ref()
        .and_then(|policy| policy.tenancy.clone())
        .filter(|tenancy| tenancy.via != "id");
    let mut scope = None;
    if let Some((name, span, written)) = field_named("scope") {
        match &tenancy {
            Some(tenancy) if tenancy.via == name => {
                scope = Some((name.clone(), tenancy.entity.clone()));
            }
            Some(tenancy) => problems.push(invalid(
                span,
                format!("`scope: {written}` isn't `{}`'s tenancy reference", entity.name),
                "not the tenancy reference",
                &format!(
                    "An invitation joins the tenant it belongs to, so its `scope:` names its tenancy reference, `{}`, the field that ties it to its `{}`.",
                    tenancy.via, tenancy.entity
                ),
                &format!("Write `scope: {}`", tenancy.via),
            )),
            None => problems.push(invalid(
                span,
                format!("`{}` is an invitation that belongs to no tenant", entity.name),
                "no tenant",
                "An invitation lets someone join a tenant, so it belongs to one: root `policy { tenant: }` names the tenant entity, and the invitation's `scope:` names its reference to it.",
                "Name the tenant in root `policy { tenant: }`, and give the invitation its reference",
            )),
        }
    }
    // `token:`: a unique `Hash` field, so only its digest is kept.
    let mut token = None;
    if let Some((name, span, written)) = field_named("token") {
        let field = field_of(&name);
        let hashed = field.is_some_and(|field| is_hash(&lookup, &field.ty));
        match field {
            Some(field) if hashed && field.unique && !field.nullable && field.sealed.is_none() => {
                token = Some(field.name.clone());
            }
            Some(field) if hashed && !field.unique => problems.push(invalid(
                span,
                format!("`token: {written}` isn't `unique: true`"),
                "not unique",
                "Redeeming finds one invitation by its token's digest before anyone knows its tenant, so the digest is unique across the whole application.",
                &format!("Add `unique: true` to `{}.{}`", entity.name, field.name),
            )),
            _ => problems.push(invalid(
                span,
                format!("`token: {written}` isn't a `Hash` field"),
                "not a `Hash`",
                "An invitation keeps only its token's SHA-256 digest, `Hash(hash.sha256(token))`, in a `Hash` field that is `unique: true`, never the token, so a copy of the database lets no one join.",
                "Name a field typed `Hash`, `unique: true`, holding the token's digest",
            )),
        }
    }
    // `role:`: typed with the role enum of a membership held in the tenant.
    let mut role = None;
    if let Some((name, span, written)) = field_named("role") {
        let field = field_of(&name);
        let roles = field.and_then(|field| match lookup.structure(&field.ty) {
            Ty::Named(name) => match lookup.def(&name) {
                Some(Def::Enum { .. }) => Some(name),
                _ => None,
            },
            _ => None,
        });
        let memberships = super::memberships(db, project);
        let held = roles.as_ref().and_then(|roles| {
            memberships.iter().find(|membership| {
                membership.roles == *roles
                    && scope
                        .as_ref()
                        .is_none_or(|(_, tenant)| membership.scope_entity.as_ref() == Some(tenant))
                    && membership.scope.is_some()
            })
        });
        match (field, roles, held) {
            (Some(field), Some(roles), Some(_)) if !field.nullable => {
                role = Some((field.name.clone(), roles));
            }
            _ => problems.push(invalid(
                span,
                format!("`role: {written}` isn't the role of a membership in the tenant"),
                "not a membership's role",
                "The person who redeems an invitation joins its tenant with its role, so its `role:` names a field, never `none`, typed with the role enum of the membership held in that tenant.",
                "Name a field typed with the membership's role enum",
            )),
        }
    }
    // `expires:`: an `Instant`, never `none`, so every invitation ends.
    let mut expires = None;
    if let Some((name, span, written)) = field_named("expires") {
        match field_of(&name) {
            Some(field)
                if !field.nullable && lookup.base_prim(&field.ty) == Some(Prim::Instant) =>
            {
                expires = Some(field.name.clone());
            }
            _ => problems.push(invalid(
                span,
                format!("`expires: {written}` isn't an `Instant` field"),
                "not an `Instant`",
                "Every invitation stops working at a time it holds, so its `expires:` names a field typed `Instant`, never `none`.",
                "Name a field typed `Instant` holding when the invitation stops working",
            )),
        }
    }
    let model = match (scope, token, role, expires) {
        (Some((scope, scope_entity)), Some(token), Some((role, roles)), Some(expires))
            if problems.is_empty() =>
        {
            Some(Invitation {
                entity: entity.name.clone(),
                scope,
                scope_entity,
                token,
                role,
                roles,
                expires,
            })
        }
        _ => None,
    };
    Some(InvitationRead { model, problems })
}

/// Whether `ty` is built on the standard `Hash`.
fn is_hash(lookup: &Lookup<'_>, ty: &Ty) -> bool {
    let mut current = ty.strip_nullable().clone();
    for _ in 0..16 {
        let next = match &current {
            Ty::Named(name) if name == jadpo_std::standard::security::HASH => return true,
            Ty::Opaque(name, args) => {
                return name == jadpo_std::standard::security::HASH && args.is_empty();
            }
            Ty::Named(name) => match lookup.def(name) {
                Some(Def::Scalar { parent, .. }) => parent.strip_nullable().clone(),
                _ => return false,
            },
            Ty::Field(host, path) => match lookup.field(host, path) {
                Some(field) => field.declared.strip_nullable().clone(),
                None => return false,
            },
            _ => return false,
        };
        current = next;
    }
    false
}

fn unknown_part(path: &str, node: &jadpo_syntax::SyntaxNode, word: &str) -> Diagnostic {
    let span = node_span(path, node);
    let near = nearest(word, PARTS);
    let problem = invalid(
        span.clone(),
        format!("`{word}` isn't part of an invitation"),
        "not a part of an invitation",
        &match near {
            Some(near) => format!(
                "An invitation holds `scope:`, `token:`, `role:` and `expires:`. Did you mean `{near}`?"
            ),
            None => "An invitation holds `scope:`, `token:`, `role:` and `expires:`.".to_string(),
        },
        &match near {
            Some(near) => format!("Use `{near}`"),
            None => format!("Remove `{word}`"),
        },
    );
    match near {
        Some(near) => problem.edit(span, near),
        None => problem,
    }
}

/// Every invitation, in entity name order.
#[salsa::tracked(returns(ref))]
pub fn invitations(db: &dyn Db, project: Project) -> Arc<Vec<Invitation>> {
    Arc::new(
        crate::data::entity_names(db, project)
            .iter()
            .filter_map(|name| {
                invitation_read(db, project, Name::new(db, name.clone()))
                    .as_ref()
                    .and_then(|read| read.model.clone())
            })
            .collect(),
    )
}

/// Whether every `invitation:` reads cleanly: until then the schema,
/// whose token key it places, is partial.
pub fn clean(db: &dyn Db, project: Project) -> bool {
    crate::data::entity_names(db, project).iter().all(|name| {
        invitation_read(db, project, Name::new(db, name.clone()))
            .as_ref()
            .is_none_or(|read| read.problems.is_empty())
    })
}

/// The invitation the entity called `name` declares, when it reads
/// cleanly.
pub fn invitation(db: &dyn Db, project: Project, name: &str) -> Option<Invitation> {
    invitation_read(db, project, Name::new(db, name.to_string()))
        .as_ref()?
        .model
        .clone()
}

/// Whether the entity called `name` declares an `invitation:`, read
/// cleanly or not, so `redeem` is one of its operations.
pub fn declares(db: &dyn Db, project: Project, name: &str) -> bool {
    invitation_read(db, project, Name::new(db, name.to_string())).is_some()
}

impl Invitation {
    /// Whether it is the invitation of `entity`.
    pub fn of(&self, entity: &EntityModel) -> bool {
        self.entity == entity.name
    }
}
