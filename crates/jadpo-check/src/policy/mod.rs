//! Area 9's policy: who may do what to which records.
//!
//! - An entity's `policy:` lists, for each of `create`, `read`, `update`
//!   and `delete`, who may do it: a field of the record that points at the
//!   caller (`owner_id`), a membership role (`CompanyRole.editor`, or
//!   `TeamRole.lead(from_team_id)` naming the reference it applies
//!   through), or `Access.authenticated`, `Access.public` and
//!   `Access.system`. Anything not listed is refused.
//! - Any entry may hold only while the record's own fields say so,
//!   `Access.authenticated(when: sharing == Sharing.household)`, and an
//!   entry may name another record's grant, `ShoppingList.read(list_id)`
//!   through a reference the record holds or
//!   `ShoppingList.read(ListEntry.item_id)` through a link entity that
//!   refers to it, one hop and no more (chunk F6).
//! - A membership entity's `membership:` says where a role is held
//!   (`scope:`, a reference or `MembershipScope.application`), who holds it
//!   (`member:`) and which field holds it (`role:`).
//! - Root `policy { }` names the tenant (`tenant: Company`), which every
//!   entity's grants are limited to unless it says `tenant:
//!   Tenancy.shared`, and the actions that take their permission from a
//!   list of their own (`actions:`).
//!
//! Each entity's policy and membership are read by name, so an edit reads
//! again only the entity it is in; [`access`] gathers them, resolved, for
//! the plan, which compiles them into every statement (`jadpo-plan`), and
//! for the permissions report ([`report`]). The checks read them by name
//! instead, through [`Policies`], so each depends only on the entities it
//! proves against (chunk 4.11). [`reach`] checks the routes: every create,
//! read, update and delete a route reaches needs a grant, and one anyone
//! may call needs `Access.public`.
//!
//! - A field's own `policy:` narrows its entity's grants for `create`,
//!   `read` and `update`, or says `FieldAccess.server_only` for a field no
//!   client may read or write ([`FieldPolicy`]); it can only take away
//!   (`policy.field_widens_entity`).
//!
//! [`proof`] decides whether every caller who reached a record may read a
//! field of it, or the parent a query includes; [`outputs`] checks each
//! query's output and includes with it, and [`flow`] follows values
//! through actions' bodies into the outputs they build and the user
//! fields their creates set.
//!
//! Built in chunks 4.4 and 4.4b; OAuth scopes (`scopes:`) come after the
//! first build.

pub mod calls;
pub mod flow;
pub mod invitations;
pub mod lookups;
pub mod outputs;
pub mod proof;
pub mod reach;
pub mod report;
pub mod requires;
pub mod sight;

use std::collections::BTreeMap;
use std::sync::Arc;

use jadpo_db::{Db, File, ItemKind, Ownership, Project, item_tree};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_std::http::PrincipalKind;
use jadpo_std::{Access as AccessWord, FieldAccess, MembershipScope, Tenancy as TenancyWord};
use jadpo_syntax::ast::{self, AstNode, Decl, Expr, MemberItem};

use crate::data::{Entities, EntityModel};
use crate::lookups::{Lookup, Name, NameView};
use crate::tree::{self, node_span};
use crate::types::{Def, TypeView};

/// What a grant lets someone do to an entity's records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Effect {
    Create,
    Read,
    Update,
    Delete,
}

impl Effect {
    pub const ALL: [Effect; 4] = [Effect::Create, Effect::Read, Effect::Update, Effect::Delete];

    /// As a `policy:` names its list: `create`.
    pub fn word(self) -> &'static str {
        match self {
            Effect::Create => "create",
            Effect::Read => "read",
            Effect::Update => "update",
            Effect::Delete => "delete",
        }
    }

    pub fn from_word(word: &str) -> Option<Effect> {
        Effect::ALL.into_iter().find(|effect| effect.word() == word)
    }
}

/// Who one entry of a grant list lets in, resolved against the record it
/// is checked on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Grant {
    /// The caller a field of the record points at: a reference to the
    /// principal's user or service entity, or that entity's own `id`.
    Caller { field: String, kind: PrincipalKind },
    /// A caller holding `role` in membership entity `membership`, held in
    /// the record field `via` points at (`id`: the record is the scope
    /// itself), or anywhere for a membership across the whole application
    /// (`via: None`).
    Role {
        membership: String,
        role: String,
        via: Option<String>,
    },
    /// `Access.authenticated`: anyone signed in.
    Signed,
    /// `Access.public`: anyone at all.
    Public,
    /// `Access.system`: schedules and subscribers (area 12).
    System,
    /// `<entry>(when: <condition>)` (chunk F6): whoever `grant` lets in,
    /// only while the record's own fields meet `condition`.
    When {
        grant: Box<Grant>,
        condition: crate::data::queries::Condition,
        /// The whole entry as written, its spaces as one:
        /// `Access.authenticated(when: sharing == Sharing.household)`.
        written: String,
        /// The condition as written: `sharing == Sharing.household`.
        test: String,
    },
    /// `ShoppingList.read(list_id)` (chunk F6): whoever may do `effect`
    /// to the record of `entity` that `hop` reaches from this one. The
    /// far entity's own grants hold no such entry, so it is one hop.
    Through {
        entity: String,
        effect: Effect,
        hop: Hop,
    },
}

/// Who `grants` could ever let in, whatever a `when:` says, another
/// record's grant as the list of that record's it names, each entity's
/// policy read by `entity` (chunk F6).
pub fn reaching<'a>(
    grants: &[Grant],
    entity: impl Fn(&str) -> Option<&'a EntityPolicy>,
) -> Vec<Grant> {
    let mut out: Vec<Grant> = Vec::new();
    let mut push = |grant: &Grant| {
        if !out.contains(grant) {
            out.push(grant.clone());
        }
    };
    for grant in grants {
        match grant.unconditional() {
            Grant::Through {
                entity: far,
                effect,
                ..
            } => {
                for theirs in entity(far).map_or(&[][..], |p| p.grants(*effect)) {
                    let theirs = theirs.unconditional();
                    if theirs.through().is_none() {
                        push(theirs);
                    }
                }
            }
            grant => push(grant),
        }
    }
    out
}

/// How another record's grant reaches a record (chunk F6).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Hop {
    /// The record's own reference to the other: `list_id`.
    Reference(String),
    /// The records of a link entity that refer to this record through
    /// `this` and to the other through `far`, its one reference to it:
    /// `ListEntry.item_id`.
    Link {
        entity: String,
        this: String,
        far: String,
    },
}

impl Grant {
    /// The grant without its condition: who it lets in while its `when:`
    /// holds.
    pub fn unconditional(&self) -> &Grant {
        match self {
            Grant::When { grant, .. } => grant.unconditional(),
            other => other,
        }
    }

    /// The other record's grant it names, whether or not it holds only
    /// while a condition does: its entity, effect and hop.
    pub fn through(&self) -> Option<(&str, Effect, &Hop)> {
        match self.unconditional() {
            Grant::Through {
                entity,
                effect,
                hop,
            } => Some((entity, *effect, hop)),
            _ => None,
        }
    }

    /// Whether it depends on more than the caller and the record's own
    /// references to them: a condition, or another record's grant.
    pub fn record_dependent(&self) -> bool {
        matches!(self, Grant::When { .. } | Grant::Through { .. })
    }
}

/// One effect's list, as written and resolved.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct GrantList {
    /// Each entry as written: `owner_id`, `CompanyRole.editor`.
    pub written: Vec<String>,
    /// The entries that resolved, in written order.
    pub grants: Vec<Grant>,
}

/// Where the tenant (root `policy { tenant: }`) applies to an entity.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tenancy {
    /// The tenant entity: `Company`.
    pub entity: String,
    /// The record's field that refers to it; `id` on the tenant itself.
    pub via: String,
}

/// One entity's policy, resolved.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EntityPolicy {
    pub entity: String,
    /// Each effect's list; an effect left out grants nobody.
    pub lists: BTreeMap<Effect, GrantList>,
    /// Where the tenant applies; `None` when the entity is shared by every
    /// tenant, or there is no tenant.
    pub tenancy: Option<Tenancy>,
    /// Whether it says `tenant: Tenancy.shared`.
    pub shared: bool,
    /// The fields only an action listed in root `policy { actions: }`
    /// changes: each field a grant points at the caller through, each
    /// reference a role or the tenant applies through, and a membership's
    /// `scope:` and `member:` (area 9: handing a record to someone else is
    /// a named action).
    pub fixed: Vec<String>,
    /// Of `fixed`, those only a grant's `when:` tests or another record's
    /// grant goes through (chunk F6): they decide who may reach the record
    /// rather than naming the caller.
    pub decides: Vec<String>,
    /// The fields whose own `policy:` narrows these grants, in declared
    /// order.
    pub fields: Vec<FieldPolicy>,
    /// `scopes:`: for each effect it names, the scope a narrowed token
    /// must carry as well as a grant (area 9, "Scopes"; chunk N2). An
    /// effect it leaves out is refused to every narrowed token.
    pub scopes: BTreeMap<Effect, ScopeNeed>,
}

/// The scope an effect needs of a narrowed token (chunk N2).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ScopeNeed {
    /// As written: `OAuthScope.todos_read`.
    pub written: String,
    /// The scope-token the token carries for it: `todos:read`.
    pub token: String,
}

impl EntityPolicy {
    /// The scope-token a narrowed token needs for `effect` on these
    /// records; `None` when no scope lets one in.
    pub fn scope(&self, effect: Effect) -> Option<&str> {
        self.scopes.get(&effect).map(|need| need.token.as_str())
    }

    /// What `effect` grants, resolved; empty when nobody.
    pub fn grants(&self, effect: Effect) -> &[Grant] {
        self.lists
            .get(&effect)
            .map_or(&[], |list| list.grants.as_slice())
    }

    /// Every grant it holds, its records' lists' and its fields' own.
    pub fn every_grant(&self) -> impl Iterator<Item = &Grant> {
        self.lists
            .values()
            .chain(self.fields.iter().flat_map(|field| field.lists.values()))
            .flat_map(|list| list.grants.iter())
    }

    /// The field called `name`'s own policy, when it has one.
    pub fn field(&self, name: &str) -> Option<&FieldPolicy> {
        self.fields.iter().find(|field| field.field == name)
    }

    /// Who may do `effect` to the field called `name`, when its own
    /// `policy:` narrows the record's grants: `Some(&[])` for nobody, `None`
    /// when the field follows the record.
    pub fn field_grants(&self, name: &str, effect: Effect) -> Option<&[Grant]> {
        self.field(name)?.grants(effect)
    }
}

/// A field's own `policy:` (area 9, "Field restrictions"): the record's
/// grants, narrowed.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FieldPolicy {
    pub field: String,
    /// `FieldAccess.server_only`: no request may read or write it; the system
    /// may write it, where the record's own list lets the system in (area 12,
    /// "Runs as the system").
    pub server_only: bool,
    /// Each effect it narrows (`create`, `read`, `update`), as written and
    /// resolved; an effect left out follows the record's list.
    pub lists: BTreeMap<Effect, GrantList>,
}

impl FieldPolicy {
    /// The effects a field's `policy:` can narrow: a field is deleted with
    /// its record.
    pub const EFFECTS: [Effect; 3] = [Effect::Create, Effect::Read, Effect::Update];

    /// Who may do `effect` to the field: `Some(&[])` for nobody, `None`
    /// when it follows the record's list.
    pub fn grants(&self, effect: Effect) -> Option<&[Grant]> {
        if self.server_only {
            return match effect {
                Effect::Create | Effect::Update => Some(&[Grant::System]),
                Effect::Read => Some(&[]),
                Effect::Delete => None,
            };
        }
        self.lists.get(&effect).map(|list| list.grants.as_slice())
    }
}

/// A membership entity's `membership:`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Membership {
    /// The membership entity: `CompanyMembership`.
    pub entity: String,
    /// The reference naming what a role is held in; `None` for the whole
    /// application.
    pub scope: Option<String>,
    /// The entity `scope` refers to: `Company`.
    pub scope_entity: Option<String>,
    /// The field naming who holds it, a reference to the user entity.
    pub member: String,
    /// The field holding the role.
    pub role: String,
    /// That field's enum: `CompanyRole`.
    pub roles: String,
    /// `requires:`: for each role, how its holder must have signed in for
    /// it to count (chunk A10), by the role's value, in the order written;
    /// `None` when the membership says nothing, so every role counts
    /// however its holder signed in.
    pub requires: Option<Vec<(String, requires::Requirement)>>,
}

impl Membership {
    /// What `role` needs, when its holder's sign-in matters for it.
    pub fn requirement(&self, role: &str) -> Option<&requires::Requirement> {
        self.requires
            .as_ref()?
            .iter()
            .find(|(held, _)| held == role)
            .map(|(_, requirement)| requirement)
            .filter(|requirement| !requirement.none())
    }

    /// Whether any of its roles needs a way in or a strength.
    pub fn restricted(&self) -> bool {
        self.requires
            .iter()
            .flatten()
            .any(|(_, requirement)| !requirement.none())
    }
}

/// Who an `actions:` line in root `policy { }` lets call its action.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ActionWho {
    /// `Todo.owner_id`: the caller that field of the record points at.
    Field {
        entity: String,
        field: String,
        kind: PrincipalKind,
    },
    /// A membership role, applied through each record's reference to the
    /// membership's scope.
    Role {
        membership: String,
        role: String,
    },
    Signed,
    Public,
    System,
}

/// One `actions:` line.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ActionGrants {
    /// The action's name: `transfer_todo`.
    pub action: String,
    /// The name it was born with, which its key holds (area 18, "Stable
    /// identity"): what a route's or a caller's key names it by once it is
    /// renamed.
    pub born: String,
    /// As written: `todos.transfer_todo`.
    pub written: String,
    pub who: Vec<ActionWho>,
    /// Each entry as written.
    pub written_who: Vec<String>,
}

impl ActionGrants {
    /// What the line grants on `entity`'s records: a field of another
    /// entity grants nothing here, and a role only where the record refers
    /// to the membership's scope.
    pub fn on(&self, entity: &EntityModel, memberships: &[Membership]) -> Vec<Grant> {
        let mut out = Vec::new();
        for who in &self.who {
            let grant = match who {
                ActionWho::Field {
                    entity: holder,
                    field,
                    kind,
                } if *holder == entity.name => Some(Grant::Caller {
                    field: field.clone(),
                    kind: *kind,
                }),
                ActionWho::Field { .. } => None,
                ActionWho::Role { membership, role } => memberships
                    .iter()
                    .find(|m| m.entity == *membership)
                    .and_then(|m| match &m.scope_entity {
                        None => Some(None),
                        Some(scope) => only_via(entity, scope).map(Some),
                    })
                    .map(|via| Grant::Role {
                        membership: membership.clone(),
                        role: role.clone(),
                        via,
                    }),
                ActionWho::Signed => Some(Grant::Signed),
                ActionWho::Public => Some(Grant::Public),
                ActionWho::System => Some(Grant::System),
            };
            if let Some(grant) = grant
                && !out.contains(&grant)
            {
                out.push(grant);
            }
        }
        out
    }

    /// Who the line lets call its action as it starts (area 9, "Actions"),
    /// given the entities whose records the action's own body creates,
    /// changes or deletes (`writes`). A user field or a role held in a
    /// record lets someone in only on those records, so when one applies
    /// to a record the body writes, the statements decide; otherwise such
    /// an entry lets nobody in, and the action is checked against the
    /// line's other entries as it starts, wherever it is called from.
    pub fn gate(&self, writes: &[&EntityModel], memberships: &[Membership]) -> LineGate {
        if self.who.contains(&ActionWho::Public) {
            return LineGate::Anyone;
        }
        if self.who.contains(&ActionWho::Signed) {
            return LineGate::Signed;
        }
        let applies = writes.iter().any(|entity| {
            self.on(entity, memberships).iter().any(|grant| {
                matches!(
                    grant,
                    Grant::Caller { .. } | Grant::Role { via: Some(_), .. }
                )
            })
        });
        if applies {
            return LineGate::Statements;
        }
        let roles: Vec<(String, String)> = self
            .who
            .iter()
            .filter_map(|who| match who {
                ActionWho::Role { membership, role }
                    if memberships
                        .iter()
                        .any(|m| m.entity == *membership && m.scope.is_none()) =>
                {
                    Some((membership.clone(), role.clone()))
                }
                _ => None,
            })
            .collect();
        if roles.is_empty() {
            LineGate::Nobody
        } else {
            LineGate::Roles(roles)
        }
    }
}

/// Who a listed action's line lets call it as it starts: what the plan
/// checks then, the proofs count on, and a route that could never succeed
/// is refused for (area 9, "Actions").
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LineGate {
    /// `Access.public`: anyone at all, so nothing is checked.
    Anyone,
    /// An entry that depends on a record applies to a record the action's
    /// own body writes: those statements decide, with the line's grants.
    Statements,
    /// `Access.authenticated`: anyone signed in.
    Signed,
    /// A caller holding one of these roles held across the whole
    /// application: each by its membership entity and role.
    Roles(Vec<(String, String)>),
    /// Nobody: the line names only `Access.system`, which no request is,
    /// or callers that only a record the action never writes could name.
    Nobody,
}

/// The reference through which a role held in `scope` applies to
/// `entity`'s records when the grant names none: `id` on the scope itself,
/// or its one reference to the scope.
fn only_via(entity: &EntityModel, scope: &str) -> Option<String> {
    if entity.name == scope {
        return Some("id".to_string());
    }
    let refs = references_to(entity, scope);
    match refs.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    }
}

/// `entity`'s fields that refer to `target`, in declared order.
fn references_to(entity: &EntityModel, target: &str) -> Vec<String> {
    entity
        .fields
        .iter()
        .filter(|field| {
            field
                .reference
                .as_ref()
                .is_some_and(|reference| reference.target == target)
        })
        .map(|field| field.name.clone())
        .collect()
}

/// Root `policy { }`, read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RootPolicy {
    /// `tenant: Company`.
    pub tenant: Option<String>,
    pub actions: Vec<ActionGrants>,
    /// The queries listed under `actions:` (area 9, "Listing a query"),
    /// each line naming only callers that depend on no record: its
    /// `action` is the query's name.
    pub queries: Vec<ActionGrants>,
    /// The memberships held in the tenant.
    pub tenant_memberships: Vec<String>,
    /// Each line under `channels:` (area 9, "Who may subscribe to a
    /// channel"): its `action` is the channel's domain and name,
    /// `devices.LampCommands`.
    pub channels: Vec<ActionGrants>,
}

impl RootPolicy {
    /// The line under `channels:` for the channel born `born`,
    /// `devices.LampCommands`.
    pub fn channel(&self, born: &str) -> Option<&ActionGrants> {
        self.channels.iter().find(|line| line.action == born)
    }

    /// `name` is its name now or the name it was born with, as a key
    /// holds it.
    pub fn action(&self, name: &str) -> Option<&ActionGrants> {
        self.actions
            .iter()
            .find(|line| line.action == name)
            .or_else(|| self.actions.iter().find(|line| line.born == name))
    }

    /// The line under `actions:` listing the query called `name`, now or
    /// when it was born.
    pub fn query(&self, name: &str) -> Option<&ActionGrants> {
        self.queries
            .iter()
            .find(|line| line.action == name)
            .or_else(|| self.queries.iter().find(|line| line.born == name))
    }

    /// Who the line listing the query called `name` lets run it, checked
    /// as it starts (area 9, "Listing a query"): anyone signed in, or a
    /// role held across the whole application.
    pub fn query_gate(&self, name: &str, memberships: &[Membership]) -> Option<LineGate> {
        Some(self.query(name)?.gate(&[], memberships))
    }
}

/// Everything policy decides, for the plan and the report.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Access {
    pub root: RootPolicy,
    pub memberships: Vec<Membership>,
    /// Each invitation entity's `invitation:` (chunk F3).
    pub invitations: Vec<invitations::Invitation>,
    /// Each entity's policy, by entity name; an entity without `policy:`
    /// has one whose every list is empty.
    pub entities: BTreeMap<String, EntityPolicy>,
    /// Whether a way in narrows its tokens to their scopes (chunk N2): then
    /// every statement also asks a narrowed caller for its effect's scope.
    pub narrows: bool,
}

impl Access {
    pub fn entity(&self, name: &str) -> Option<&EntityPolicy> {
        self.entities.get(name)
    }

    /// See [`reaching`].
    pub fn reaching(&self, grants: &[Grant]) -> Vec<Grant> {
        reaching(grants, |name| self.entity(name))
    }

    /// The records a new record of the link entity `link` joins to
    /// another's grant (chunk F6): each entity whose grants go through
    /// `link`, with `link`'s reference to it, once each. Creating a link
    /// record needs the caller's `update` on the record it links.
    pub fn links(&self, link: &str) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for (name, policy) in &self.entities {
            for grant in policy.every_grant() {
                if let Some((_, _, Hop::Link { entity, this, .. })) = grant.through()
                    && entity == link
                    && !out.iter().any(|(e, f)| e == name && f == this)
                {
                    out.push((name.clone(), this.clone()));
                }
            }
        }
        out
    }

    pub fn membership(&self, entity: &str) -> Option<&Membership> {
        self.memberships.iter().find(|m| m.entity == entity)
    }

    /// The `invitation:` of `entity`, when it declares one that reads
    /// cleanly (chunk F3).
    pub fn invitation(&self, entity: &str) -> Option<&invitations::Invitation> {
        self.invitations.iter().find(|i| i.entity == entity)
    }

    /// When a reference from a record of `from` to one of `to` stays
    /// inside the tenant (area 9, "References stay inside the tenant"):
    /// both belong to the tenant and `to` isn't the tenant itself, so the
    /// record it points at belongs to the same tenant, which every create
    /// and update that sets it checks. Each one's tenancy, in that order.
    ///
    /// A reference to the tenant itself is the record's tenancy, or, beside
    /// the one an entity names with `tenant:`, another tenant on purpose.
    pub fn kept_in_tenant(&self, from: &str, to: &str) -> Option<(&Tenancy, &Tenancy)> {
        let from = self.entity(from)?.tenancy.as_ref()?;
        let to = self.entity(to)?.tenancy.as_ref()?;
        (to.via != "id").then_some((from, to))
    }
}

// --- reading -------------------------------------------------------------------

/// One entity's `membership:` and `policy:`, read with their problems.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MembershipRead {
    pub model: Option<Membership>,
    pub problems: Vec<Diagnostic>,
}

/// One entity's `policy:`, read and resolved with its problems.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyRead {
    pub model: Arc<EntityPolicy>,
    pub path: String,
    /// Where each part is written, for the graph: each effect's list by
    /// its word, `tenant`, and each field's own policy by the field's name
    /// after `field `.
    pub places: Vec<(String, Span)>,
    /// Each entry that depends on more than who the caller is, a `when:`
    /// or another record's grant (chunk F6), resolved, with its list's
    /// effect and where it is written: what is checked against other
    /// entities' policies, which reading this one never reads.
    pub dependent: Vec<(Effect, Grant, Span)>,
    pub problems: Vec<Diagnostic>,
}

/// Root `policy { }`, read with its problems.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RootRead {
    pub model: RootPolicy,
    /// The file it is written in.
    pub path: Option<String>,
    /// Where each line under `actions:` is written, by its action or
    /// query.
    pub places: Vec<(String, Span)>,
    pub problems: Vec<Diagnostic>,
}

/// The entity declaration called `name`, with its file's path.
fn entity_decl(
    lookup: &Lookup<'_>,
    db: &dyn Db,
    project: Project,
    name: &str,
) -> Option<(String, ast::EntityDecl)> {
    let symbol = lookup
        .declared(name)
        .iter()
        .find(|s| s.kind == ItemKind::Entity)?;
    let file = crate::lookups::file_at(db, project, Name::new(db, symbol.path.clone()))?;
    let source = tree::source(db, file)?;
    let Some(Decl::EntityDecl(decl)) = tree::decl_at(&source, symbol.index) else {
        return None;
    };
    Some((symbol.path.clone(), decl))
}

/// An entity's members whose key is `word`.
fn sections(decl: &ast::EntityDecl, word: &str) -> Vec<ast::Member> {
    tree::members(decl.member_list())
        .into_iter()
        .filter(|(name, _)| tree::name_text(name).as_deref() == Some(word))
        .map(|(_, member)| member)
        .collect()
}

/// The key span of a member.
fn key_span(path: &str, member: &ast::Member) -> Span {
    member.member_key().map_or_else(
        || node_span(path, member.syntax()),
        |key| node_span(path, key.syntax()),
    )
}

/// `a.b` as its two names.
fn pair(expr: &Expr) -> Option<(String, String)> {
    let (first, rest) = tree::dotted(expr)?;
    match rest.as_slice() {
        [second] => Some((tree::name_ref_text(&first)?, tree::name_ref_text(second)?)),
        _ => None,
    }
}

/// The entity the principal's `kind` names.
fn principal_entity(db: &dyn Db, project: Project, kind: PrincipalKind) -> Option<String> {
    crate::identity::identity(db, project)
        .variant(kind)
        .map(|variant| variant.entity.clone())
}

/// The kind of caller a field of `entity` points at: a reference to the
/// principal's user or service entity, or that entity's own `id`.
fn caller_kind(
    db: &dyn Db,
    project: Project,
    entity: &EntityModel,
    field: &str,
) -> Option<PrincipalKind> {
    for kind in [PrincipalKind::User, PrincipalKind::Service] {
        let Some(principal) = principal_entity(db, project, kind) else {
            continue;
        };
        if field == "id" && entity.name == principal {
            return Some(kind);
        }
        let points = entity.fields.iter().any(|f| {
            f.name == field
                && f.reference
                    .as_ref()
                    .is_some_and(|reference| reference.target == principal)
        });
        if points {
            return Some(kind);
        }
    }
    None
}

/// The membership the entity called `name` declares.
#[salsa::tracked(returns(ref))]
pub fn membership_read<'db>(
    db: &'db dyn Db,
    project: Project,
    name: Name<'db>,
) -> Option<MembershipRead> {
    let lookup = Lookup::new(db, project);
    let entity = Entities::new(db, project).get(name.text(db))?;
    let (path, decl) = entity_decl(&lookup, db, project, name.text(db))?;
    let found = sections(&decl, "membership");
    let first = found.first()?;
    let mut problems = Vec::new();
    for again in found.iter().skip(1) {
        problems.push(
            Diagnostic::new(
                &rule::POLICY_MEMBERSHIP_DUPLICATE,
                format!("`{}` declares `membership:` twice", entity.name),
            )
            .at(key_span(&path, again), "declared again")
            .also(key_span(&path, first), "first declared here")
            .reason("A membership entity stores one role, held in one place by one member, so it says so once.")
            .next("Remove one `membership:`, or keep the second role in an entity of its own"),
        );
    }
    let at = key_span(&path, first);
    let mut parts: BTreeMap<String, (Span, Option<Expr>)> = BTreeMap::new();
    let mut requires_member: Option<ast::Member> = None;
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
        if !["scope", "member", "role", "requires"].contains(&word.as_str()) {
            problems.push(unknown_part(&path, key.syntax(), &word));
            continue;
        }
        if word == "requires" && requires_member.is_none() {
            requires_member = Some(member.clone());
        }
        if let Some((first_at, _)) = parts.get(&word) {
            let rule = if word == "scope" {
                &rule::POLICY_SCOPE_DUPLICATE
            } else {
                &rule::POLICY_MEMBERSHIP_DUPLICATE
            };
            problems.push(
                Diagnostic::new(rule, format!("`{word}:` is given twice"))
                    .at(span, "given again")
                    .also(first_at.clone(), "first given here")
                    .reason("A membership says once where its role is held, who holds it and which field holds it, so there is never a question of which counts.")
                    .next(format!("Remove one `{word}:`")),
            );
            continue;
        }
        parts.insert(word, (span, member.value()));
    }
    let required = [
        (
            "scope",
            &rule::POLICY_MEMBERSHIP_SCOPE_REQUIRED,
            "what the role is held in: a field typed `<Entity>.id`, or `MembershipScope.application` for a role held across the whole application",
        ),
        (
            "member",
            &rule::POLICY_MEMBERSHIP_MEMBER_REQUIRED,
            "who holds it: a reference to the user entity",
        ),
        (
            "role",
            &rule::POLICY_MEMBERSHIP_ROLE_REQUIRED,
            "which field holds the role, a field typed with the role's enum",
        ),
    ];
    for (word, rule, says) in required {
        if !parts.contains_key(word) {
            problems.push(
                Diagnostic::new(rule, format!("`{}`'s membership has no `{word}:`", entity.name))
                    .at(at.clone(), format!("no `{word}:`"))
                    .reason(format!("A membership says where a role is held (`scope:`), who holds it (`member:`) and which field holds it (`role:`); `{word}:` is {says}."))
                    .next(format!("Add `{word}:` to the membership")),
            );
        }
    }
    let user = principal_entity(db, project, PrincipalKind::User);
    let field_named = |word: &str| -> Option<(String, Span)> {
        let (span, value) = parts.get(word)?;
        match value {
            Some(Expr::NameRef(name)) => Some((tree::name_ref_text(name)?, span.clone())),
            _ => None,
        }
    };
    // `scope:`: a reference, or the whole application.
    let mut scope = None;
    let mut scope_entity = None;
    let mut scope_ok = parts.contains_key("scope");
    if let Some((span, value)) = parts.get("scope") {
        let written = value
            .as_ref()
            .map(|v| tree::written(v.syntax()))
            .unwrap_or_default();
        let application = value.as_ref().and_then(pair)
            == Some((
                MembershipScope::NAME.to_string(),
                MembershipScope::Application.name().to_string(),
            ));
        if !application {
            match field_named("scope").and_then(|(f, _)| entity.fields.iter().find(|x| x.name == f))
            {
                Some(field) if field.reference.is_some() => {
                    scope = Some(field.name.clone());
                    scope_entity = field.reference.as_ref().map(|r| r.target.clone());
                }
                _ => {
                    scope_ok = false;
                    problems.push(binding(
                        span.clone(),
                        format!("`scope: {written}` isn't a reference of `{}`", entity.name),
                        "not a reference",
                        "A membership's `scope:` names the reference to the record its role is held in, or says `MembershipScope.application` for a role held across the whole application.",
                        "Name a field typed `<Entity>.id`, or write `MembershipScope.application`",
                    ));
                }
            }
        }
    }
    // `member:`: a reference to the user entity.
    let mut member = None;
    if let Some((span, value)) = parts.get("member") {
        let written = value
            .as_ref()
            .map(|v| tree::written(v.syntax()))
            .unwrap_or_default();
        let found =
            field_named("member").and_then(|(f, _)| entity.fields.iter().find(|x| x.name == f));
        match (found, &user) {
            // Who holds a role is read in the statement that reads the
            // record, so a membership and its user share a store (area 15;
            // chunk P4c).
            (Some(field), Some(user))
                if field.reference.as_ref().is_some_and(|r| r.target == *user)
                    && crate::data::data_model(db, project)
                        .entity(user)
                        .is_some_and(|target| target.store != entity.store) =>
            {
                problems.push(binding(
                    span.clone(),
                    format!("`member: {written}` refers to a `{user}` in another store"),
                    "in another store",
                    &format!(
                        "A role is read in the one statement that reads a record, and `{}` and `{user}` are kept in two databases, so `{}.{}` is a reference only erasure follows.",
                        entity.name, entity.name, field.name
                    ),
                    &format!("Keep `{}` in the store `{user}` is in", entity.name),
                ));
            }
            (Some(field), Some(user))
                if field.reference.as_ref().is_some_and(|r| r.target == *user) =>
            {
                member = Some(field.name.clone());
            }
            _ => problems.push(binding(
                span.clone(),
                format!("`member: {written}` doesn't point at a user"),
                "not a reference to the user entity",
                &match &user {
                    Some(user) => format!("A role is held by a user, so a membership's `member:` names its reference to `{user}`, the entity the principal's `user:` names."),
                    None => "A role is held by a user, so a membership's `member:` names a reference to the entity the principal's `user:` names, and `app.jadpo` declares no `principal { user: }`.".to_string(),
                },
                "Name the field that refers to the user who holds the role",
            )),
        }
    }
    // `role:`: a field typed with a plain enum.
    let mut role = None;
    if let Some((span, value)) = parts.get("role") {
        let written = value
            .as_ref()
            .map(|v| tree::written(v.syntax()))
            .unwrap_or_default();
        let found =
            field_named("role").and_then(|(f, _)| entity.fields.iter().find(|x| x.name == f));
        let roles = found.and_then(|field| match lookup.structure(&field.ty) {
            crate::types::Ty::Named(name) => match lookup.def(&name) {
                Some(Def::Enum { variants }) if variants.iter().all(|v| v.fields.is_none()) => {
                    Some(name)
                }
                _ => None,
            },
            _ => None,
        });
        match (found, roles) {
            // A role is read by the database, in the statement policy adds
            // to (area 9), which can't open a sealed field (chunk P9).
            (Some(field), Some(_)) if field.sealed.is_some() => problems.push(
                crate::data::sealed::used(
                    &entity.name,
                    &field.name,
                    "A membership's `role:`",
                    span.clone(),
                    format!("Remove `encrypted:` from `{}`", field.name),
                ),
            ),
            (Some(field), Some(roles)) => role = Some((field.name.clone(), roles)),
            _ => problems.push(binding(
                span.clone(),
                format!("`role: {written}` isn't a field holding a role"),
                "not an enum field",
                "A membership's `role:` names the field that stores the role, typed with an enum whose values a grant names (`<Role>.<value>`).",
                "Name a field typed with the role's enum",
            )),
        }
    }
    // `requires:`: how each role's holder must have signed in (chunk
    // A10), read once the role's enum is known.
    let requires = match (&role, &requires_member) {
        (Some((_, roles)), Some(written)) => Some(requires::read(
            db,
            project,
            &lookup,
            &path,
            roles,
            written,
            &mut problems,
        )),
        _ => None,
    };
    let model = match (scope_ok, member, role) {
        (true, Some(member), Some((role, roles))) => Some(Membership {
            entity: entity.name.clone(),
            scope,
            scope_entity,
            member,
            role,
            roles,
            requires,
        }),
        _ => None,
    };
    Some(MembershipRead { model, problems })
}

fn unknown_part(path: &str, node: &jadpo_syntax::SyntaxNode, word: &str) -> Diagnostic {
    let span = node_span(path, node);
    let near = nearest(word, ["scope", "member", "role", "requires"]);
    let problem = Diagnostic::new(
        &rule::POLICY_EFFECT_UNKNOWN,
        format!("`{word}` isn't part of a membership"),
    )
    .at(span.clone(), "not a part of a membership")
    .reason(match near {
        Some(near) => {
            format!("A membership holds `scope:`, `member:`, `role:` and, optionally, `requires:`. Did you mean `{near}`?")
        }
        None => "A membership holds `scope:`, `member:`, `role:` and, optionally, `requires:`.".to_string(),
    });
    match near {
        Some(near) => problem.next(format!("Use `{near}`")).edit(span, near),
        None => problem.next(format!("Remove `{word}`")),
    }
}

fn binding(span: Span, headline: String, label: &str, reason: &str, next: &str) -> Diagnostic {
    Diagnostic::new(&rule::POLICY_BINDING_INVALID, headline)
        .at(span, label)
        .reason(reason)
        .next(next)
}

/// Every membership, in entity name order.
#[salsa::tracked(returns(ref))]
pub fn memberships(db: &dyn Db, project: Project) -> Arc<Vec<Membership>> {
    Arc::new(
        crate::data::entity_names(db, project)
            .iter()
            .filter_map(|name| {
                membership_read(db, project, Name::new(db, name.clone()))
                    .as_ref()
                    .and_then(|read| read.model.clone())
            })
            .collect(),
    )
}

/// What one entry of a grant list is, as written.
enum Written {
    /// `owner_id`.
    Field(String),
    /// `Access.public`.
    Access(String),
    /// `CompanyRole.editor`, or `TeamRole.lead(from_team_id)`; also
    /// `ShoppingList.read(list_id)`, another record's grant through a
    /// reference, when `roles` names an entity.
    Role {
        roles: String,
        role: String,
        via: Option<String>,
    },
    /// `ShoppingList.read(ListEntry.item_id)`: another record's grant
    /// through a link entity's reference to this record (chunk F6).
    Linked {
        entity: String,
        effect: String,
        link: String,
        field: String,
    },
    /// `<entry>(when: <condition>)` (chunk F6).
    When {
        entry: Box<Written>,
        condition: Expr,
    },
    /// Anything else.
    Other,
}

fn written_who(expr: &Expr) -> Written {
    match expr {
        Expr::NameRef(name) => tree::name_ref_text(name).map_or(Written::Other, Written::Field),
        Expr::FieldExpr(_) => match pair(expr) {
            Some((host, name)) if host == AccessWord::NAME => Written::Access(name),
            Some((roles, role)) => Written::Role {
                roles,
                role,
                via: None,
            },
            None => Written::Other,
        },
        Expr::CallExpr(call) => {
            let Some(callee) = call.expr() else {
                return Written::Other;
            };
            let args: Vec<ast::Arg> = call
                .arg_list()
                .into_iter()
                .flat_map(|list| list.args())
                .collect();
            let (named, positional): (Vec<ast::Arg>, Vec<ast::Arg>) =
                args.into_iter().partition(|arg| arg.name().is_some());
            // `<entry>(when: <condition>)`: the entry is the call without
            // its `when:`.
            if let [when] = named.as_slice() {
                let is_when =
                    when.name().as_ref().and_then(tree::name_text).as_deref() == Some("when");
                let Some(condition) = when.expr().filter(|_| is_when) else {
                    return Written::Other;
                };
                let entry = match positional.as_slice() {
                    [] => written_who(&callee),
                    [arg] => called(&callee, arg.expr()),
                    _ => Written::Other,
                };
                return match entry {
                    Written::Other | Written::When { .. } => Written::Other,
                    entry => Written::When {
                        entry: Box::new(entry),
                        condition,
                    },
                };
            }
            match (named.as_slice(), positional.as_slice()) {
                ([], [arg]) => called(&callee, arg.expr()),
                _ => Written::Other,
            }
        }
        _ => Written::Other,
    }
}

/// `<callee>(<arg>)`, one argument and no `when:`: a role through a
/// reference, `TeamRole.lead(from_team_id)`, or another record's grant,
/// `ShoppingList.read(list_id)` or `ShoppingList.read(ListEntry.item_id)`.
fn called(callee: &Expr, arg: Option<Expr>) -> Written {
    let Some((roles, role)) = pair(callee) else {
        return Written::Other;
    };
    match arg {
        Some(Expr::NameRef(name)) => match tree::name_ref_text(&name) {
            Some(via) => Written::Role {
                roles,
                role,
                via: Some(via),
            },
            None => Written::Other,
        },
        Some(arg @ Expr::FieldExpr(_)) => match pair(&arg) {
            Some((link, field)) => Written::Linked {
                entity: roles,
                effect: role,
                link,
                field,
            },
            None => Written::Other,
        },
        _ => Written::Other,
    }
}

/// An entry as it is written, its spaces as one: how an entry with a
/// `when:` is keyed and shown, `Access.authenticated(when: sharing ==
/// Sharing.household)`. Any other entry is keyed with no spaces at all, as
/// it always was.
fn entry_text(expr: &Expr) -> String {
    if matches!(written_who(expr), Written::When { .. }) {
        expr.syntax()
            .text()
            .to_string()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .replace("( ", "(")
            .replace(",)", ")")
            .replace(", )", ")")
            .replace(" )", ")")
    } else {
        tree::written(expr.syntax())
    }
}

/// The entries of a grant list: `[a, b]`.
fn entries(value: Option<&Expr>) -> Option<Vec<Expr>> {
    match value? {
        Expr::ListExpr(list) => Some(list.exprs().collect()),
        _ => None,
    }
}

/// What role enum `roles` and its `role` resolve to: the membership that
/// holds the enum, or the problem.
#[allow(clippy::result_large_err)]
fn role_of<'m>(
    lookup: &Lookup<'_>,
    memberships: &'m [Membership],
    roles: &str,
    role: &str,
    span: &Span,
    written: &str,
) -> Result<&'m Membership, Diagnostic> {
    let variants = match lookup.def(roles) {
        Some(Def::Enum { variants }) => variants.iter().map(|v| v.name.clone()).collect::<Vec<_>>(),
        _ => {
            return Err(binding(
                span.clone(),
                format!("`{written}` isn't someone a grant can name"),
                "not a user field, a role or `Access`",
                "A grant names a field of the record that points at the caller, a membership role (`<Role>.<value>`), or `Access.authenticated`, `Access.public` or `Access.system`.",
                "Name one of these",
            ));
        }
    };
    let Some(membership) = memberships.iter().find(|m| m.roles == roles) else {
        return Err(Diagnostic::new(
            &rule::POLICY_ROLE_UNBOUND,
            format!("No membership holds a `{roles}`"),
        )
        .at(span.clone(), "a role nobody can hold")
        .reason(format!(
            "A role exists only where it is stored: in a membership entity whose `membership:` names a field typed `{roles}` as its `role:`. Declaring the enum alone gives the role to nobody."
        ))
        .next(format!(
            "Add a membership entity holding `{roles}`, or name someone else in the grant"
        )));
    };
    if !variants.iter().any(|v| v == role) {
        let near = nearest(role, variants.iter().map(String::as_str));
        let problem = binding(
            span.clone(),
            format!("`{roles}` has no role `{role}`"),
            "not one of its values",
            &format!(
                "`{roles}`'s roles are {}.",
                crate::and_list(
                    &variants
                        .iter()
                        .map(|v| format!("`{v}`"))
                        .collect::<Vec<_>>()
                )
            ),
            &match near {
                Some(near) => format!("Use `{roles}.{near}`"),
                None => format!("Name one of `{roles}`'s roles"),
            },
        );
        return Err(problem);
    }
    Ok(membership)
}

/// The project's root `policy { }`, read and resolved.
#[salsa::tracked(returns(ref))]
pub fn root_read(db: &dyn Db, project: Project) -> Arc<RootRead> {
    let mut out = RootRead::default();
    let lookup = Lookup::new(db, project);
    let mut found: Vec<(String, Span, Option<ast::MemberList>)> = Vec::new();
    for &file in project.files(db) {
        let items = item_tree(db, file);
        let indexes: Vec<u32> = items
            .items
            .iter()
            .filter(|item| item.kind == ItemKind::Singleton && item.name == "policy")
            .map(|item| item.index)
            .collect();
        if indexes.is_empty() {
            continue;
        }
        let Some(source) = tree::source(db, file) else {
            continue;
        };
        let path = file.path(db).clone();
        for index in indexes {
            let Some(Decl::SingletonDecl(decl)) = tree::decl_at(&source, index) else {
                continue;
            };
            let span = decl.keyword().map_or_else(
                || node_span(&path, decl.syntax()),
                |token| {
                    Span::new(
                        &path,
                        u32::from(token.text_range().start()),
                        u32::from(token.text_range().end()),
                    )
                },
            );
            found.push((path.clone(), span, decl.member_list()));
        }
    }
    let Some((path, first_span, list)) = found.first().cloned() else {
        return Arc::new(out);
    };
    for (_, span, _) in found.iter().skip(1) {
        out.problems.push(
            Diagnostic::new(&rule::POLICY_DECLARATION_DUPLICATE, "`policy { }` is declared twice")
                .at(span.clone(), "declared again")
                .also(first_span.clone(), "first declared here")
                .reason("Application-wide policy is declared once, in `policy.jadpo`, so one place says what the tenant is and which actions are exceptions.")
                .next("Move what this `policy` holds into the first, and remove it"),
        );
    }
    out.path = Some(path.clone());
    let memberships = memberships(db, project);
    let entities = Entities::new(db, project);
    let mut seen: BTreeMap<String, Span> = BTreeMap::new();
    let mut tenant_member = None;
    let mut actions_member = None;
    let mut channels_member = None;
    for item in list.iter().flat_map(|list| list.member_items()) {
        let MemberItem::Member(member) = item else {
            if let MemberItem::Elision(_) = item {
                continue;
            }
            out.problems.push(root_unknown(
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
        if word != "tenant" && word != "actions" && word != "channels" {
            out.problems.push(root_unknown(&path, key.syntax(), &word));
            continue;
        }
        if let Some(first) = seen.get(&word) {
            let rule = if word == "tenant" {
                &rule::POLICY_SCOPE_DUPLICATE
            } else {
                &rule::POLICY_EFFECT_DUPLICATE
            };
            out.problems.push(
                Diagnostic::new(rule, format!("`{word}:` is given twice"))
                    .at(span, "given again")
                    .also(first.clone(), "first given here")
                    .reason("Root `policy { }` says once what the tenant is and which actions are exceptions, so there is never a question of which counts.")
                    .next(format!("Remove one `{word}:`")),
            );
            continue;
        }
        seen.insert(word.clone(), span);
        if word == "tenant" {
            tenant_member = Some(member);
        } else if word == "channels" {
            channels_member = Some(member);
        } else {
            actions_member = Some(member);
        }
    }
    if let Some(member) = tenant_member {
        let value = member.value();
        let written = value
            .as_ref()
            .map(|v| tree::written(v.syntax()))
            .unwrap_or_default();
        let span = value.as_ref().map_or_else(
            || key_span(&path, &member),
            |v| node_span(&path, v.syntax()),
        );
        match &value {
            Some(Expr::NameRef(name))
                if tree::name_ref_text(name).is_some_and(|n| entities.get(&n).is_some()) =>
            {
                let tenant = tree::name_ref_text(name).unwrap_or_default();
                let held: Vec<String> = memberships
                    .iter()
                    .filter(|m| m.scope_entity.as_deref() == Some(tenant.as_str()))
                    .map(|m| m.entity.clone())
                    .collect();
                if held.is_empty() {
                    out.problems.push(
                        Diagnostic::new(&rule::POLICY_ROLE_UNBOUND, format!("No membership is held in `{tenant}`"))
                            .at(span, "a tenant nobody belongs to")
                            .reason(format!("Every grant on a tenant's records applies only within the `{tenant}`s where the caller has a membership, so the tenant needs a membership entity whose `scope:` refers to `{tenant}`; without one nobody could reach anything.")
                            )
                            .next(format!("Add a membership entity with `scope:` a reference to `{tenant}`")),
                    );
                }
                out.model.tenant_memberships = held;
                out.model.tenant = Some(tenant);
            }
            _ => out.problems.push(binding(
                span,
                format!("`tenant: {written}` isn't an entity"),
                "not an entity",
                "Root `policy { }`'s `tenant:` names the entity each tenant's data belongs to.",
                "Name an entity",
            )),
        }
    }
    if let Some(member) = actions_member {
        let mut listed: BTreeMap<String, Span> = BTreeMap::new();
        for item in member.block().iter().flat_map(|list| list.member_items()) {
            let MemberItem::Member(line) = item else {
                continue;
            };
            let Some(key) = line.member_key() else {
                continue;
            };
            let written = tree::written(key.syntax());
            let span = node_span(&path, key.syntax());
            let names: Vec<String> = key.names().filter_map(|n| tree::name_text(&n)).collect();
            // `privacy.create_request`, the generated action staff make a
            // person's data request through (area 15, "Made by staff"),
            // only while `privacy:` takes requests.
            let privacy_line = names.len() == 2
                && names[0] == jadpo_std::http::PRIVACY
                && names[1] == "create_request";
            if privacy_line && !crate::privacy::privacy(db, project).takes_requests() {
                out.problems.push(binding(
                    span,
                    format!("`{written}` needs `privacy:`"),
                    "no data requests to make",
                    "`privacy.create_request` is the generated action a data request is made for someone through, which exists only while `application { privacy: }` is written.",
                    "Add `privacy:` to `application { }`, or remove this line",
                ));
                continue;
            }
            // An action, or a query that needs fewer people than its
            // entity's `read:` (area 9, "Listing a query").
            let named = if privacy_line {
                Some((jadpo_std::http::PRIVACY_CREATE_REQUEST.to_string(), false))
            } else {
                match action_named(&lookup, &names) {
                    Some(action) => Some((action, false)),
                    None => query_named(&lookup, &names).map(|query| (query, true)),
                }
            };
            if named.is_none()
                && let [bare] = names.as_slice()
                && let Some(problem) = bare_action(&lookup, bare, &span)
            {
                out.problems.push(problem);
                continue;
            }
            let Some((action, query)) = named else {
                out.problems.push(binding(
                    span,
                    format!("`{written}` isn't an action or a query"),
                    "no such action or query",
                    "Each line under `actions:` names an action or a query, `domain.action` (or just its name in a single-file project), and lists who may call it.",
                    "Name an action or a query, or remove the line",
                ));
                continue;
            };
            let listed_as = if query {
                format!("query {action}")
            } else {
                action.clone()
            };
            if let Some(first) = listed.get(&listed_as) {
                out.problems.push(
                    Diagnostic::new(&rule::POLICY_EFFECT_DUPLICATE, format!("`{written}` is listed twice"))
                        .at(span, "listed again")
                        .also(first.clone(), "first listed here")
                        .reason("An action takes its permission from one line, so there is never a question of which counts.")
                        .next("Merge the two lines into one"),
                );
                continue;
            }
            listed.insert(listed_as, span.clone());
            out.places
                .push((action.clone(), node_span(&path, line.syntax())));
            let Some(items) = entries(line.value().as_ref()) else {
                out.problems.push(binding(
                    span,
                    format!("`{written}` isn't given a list"),
                    "not a list",
                    "Each line under `actions:` lists who may call the action: `[Access.authenticated]`.",
                    "Write the list in `[ ]`",
                ));
                continue;
            };
            let (who, written_who) = line_entries(
                &LineReader {
                    db,
                    project,
                    lookup: &lookup,
                    entities: &entities,
                    memberships,
                    path: &path,
                },
                Section::Actions {
                    query,
                    privacy: privacy_line,
                    written: &written,
                },
                items,
                &mut out.problems,
            );
            let born = crate::graph::declaration_key(&lookup, &action)
                .map_or_else(|| action.clone(), |key| key.name().to_string());
            let line = ActionGrants {
                action,
                born,
                written,
                who,
                written_who,
            };
            if query {
                out.model.queries.push(line);
            } else {
                out.model.actions.push(line);
            }
        }
    }
    if let Some(member) = channels_member {
        let mut listed: BTreeMap<String, Span> = BTreeMap::new();
        for item in member.block().iter().flat_map(|list| list.member_items()) {
            let MemberItem::Member(line) = item else {
                continue;
            };
            let Some(key) = line.member_key() else {
                continue;
            };
            let written = tree::written(key.syntax());
            let span = node_span(&path, key.syntax());
            let names: Vec<String> = key.names().filter_map(|n| tree::name_text(&n)).collect();
            let Some(channel) = channel_named(&lookup, &names) else {
                out.problems.push(binding(
                    span,
                    format!("`{written}` isn't a channel"),
                    "no such channel",
                    "Each line under `channels:` names a channel, `domain.Channel` (or just its name in a single-file project), and lists who may subscribe to it.",
                    "Name a channel declared in a domain's `channels/` folder, or remove the line",
                ));
                continue;
            };
            if let Some(first) = listed.get(&channel) {
                out.problems.push(
                    Diagnostic::new(&rule::POLICY_EFFECT_DUPLICATE, format!("`{written}` is listed twice"))
                        .at(span, "listed again")
                        .also(first.clone(), "first listed here")
                        .reason("A channel takes who may subscribe from one line, so there is never a question of which counts.")
                        .next("Merge the two lines into one"),
                );
                continue;
            }
            listed.insert(channel.clone(), span.clone());
            out.places
                .push((channel.clone(), node_span(&path, line.syntax())));
            let Some(items) = entries(line.value().as_ref()) else {
                out.problems.push(binding(
                    span,
                    format!("`{written}` isn't given a list"),
                    "not a list",
                    "Each line under `channels:` lists who may subscribe to the channel: `[Access.authenticated]`.",
                    "Write the list in `[ ]`",
                ));
                continue;
            };
            let (who, written_who) = line_entries(
                &LineReader {
                    db,
                    project,
                    lookup: &lookup,
                    entities: &entities,
                    memberships,
                    path: &path,
                },
                Section::Channels,
                items,
                &mut out.problems,
            );
            out.model.channels.push(ActionGrants {
                born: channel.clone(),
                action: channel,
                written,
                who,
                written_who,
            });
        }
    }
    Arc::new(out)
}

/// The channel `names` writes, `devices.LampCommands`, or `LampCommands`
/// in loose files: its domain and name.
fn channel_named(lookup: &Lookup<'_>, names: &[String]) -> Option<String> {
    let (domain, channel) = match names {
        [channel] => (None, channel),
        [domain, channel] => (Some(domain), channel),
        _ => return None,
    };
    let symbol = lookup
        .declared(channel)
        .iter()
        .find(|s| s.kind == ItemKind::Type(jadpo_db::Base::Channel))?;
    match (&symbol.ownership, domain) {
        (Ownership::Domain(holder), Some(domain)) if holder == domain => {
            Some(format!("{domain}.{channel}"))
        }
        (Ownership::Loose, None) => Some(channel.clone()),
        _ => None,
    }
}

/// Where a line under root `policy { }` is read (area 9).
struct LineReader<'a, 'db> {
    db: &'db dyn Db,
    project: Project,
    lookup: &'a Lookup<'db>,
    entities: &'a Entities<'db>,
    memberships: &'a [Membership],
    path: &'a str,
}

/// Which section a line is under: `actions:`, a listed query or
/// `privacy.create_request` among them, or `channels:` (area 9, "Who may
/// subscribe to a channel"; chunk WS2).
#[derive(Clone, Copy)]
enum Section<'a> {
    Actions {
        query: bool,
        privacy: bool,
        written: &'a str,
    },
    Channels,
}

impl Section<'_> {
    /// What a line under it lets its callers do, for its messages.
    fn lets(self) -> &'static str {
        match self {
            Section::Actions { .. } => {
                "An `actions:` line lets its callers run the action whichever records it reaches"
            }
            Section::Channels => {
                "A `channels:` line lets its callers hear the channel at whichever key they ask for"
            }
        }
    }

    /// What a line under it names, for its messages.
    fn names(self) -> &'static str {
        match self {
            Section::Actions { .. } => {
                "An `actions:` line names a field of a record the action reaches that points at the caller (`<Entity>.<field>`), a membership role (`<Role>.<value>`), or `Access.authenticated`, `Access.public` or `Access.system`."
            }
            Section::Channels => {
                "A `channels:` line names a field of the channel's key's record that points at the caller (`<Entity>.<field>`), a membership role (`<Role>.<value>`), or `Access.authenticated` or `Access.public`."
            }
        }
    }
}

/// The entries of one line under root `policy { }`, `items`, with each as
/// written; what can't stand there is reported in `problems`.
#[allow(clippy::too_many_lines)]
fn line_entries(
    reader: &LineReader<'_, '_>,
    section: Section<'_>,
    items: Vec<Expr>,
    problems: &mut Vec<Diagnostic>,
) -> (Vec<ActionWho>, Vec<String>) {
    let LineReader {
        db,
        project,
        lookup,
        entities,
        memberships,
        path,
    } = *reader;
    let (query, privacy_line, written) = match section {
        Section::Actions {
            query,
            privacy,
            written,
        } => (query, privacy, written),
        Section::Channels => (false, false, ""),
    };
    let mut who = Vec::new();
    let mut written_who: Vec<String> = Vec::new();
    for expr in items {
        let text = entry_text(&expr);
        let at = node_span(path, expr.syntax());
        if written_who.contains(&text) {
            problems.push(subject_duplicate(at, &text));
            continue;
        }
        written_who.push(text.clone());
        let resolved = match written_who_kind(&expr) {
            Written::Access(word) => access_word(&word)
                .ok_or_else(|| access_unknown(at.clone(), &word))
                .map(|a| match a {
                    AccessWord::Authenticated => ActionWho::Signed,
                    AccessWord::Public => ActionWho::Public,
                    AccessWord::System => ActionWho::System,
                }),
            Written::Role {
                roles,
                role,
                via: None,
            } if entities.get(&roles).is_some() => {
                // `Todo.owner_id`: a field of an entity.
                let entity = entities.get(&roles);
                match entity.and_then(|e| caller_kind(db, project, e, &role).map(|k| (e, k))) {
                    Some((e, kind)) => Ok(ActionWho::Field {
                        entity: e.name.clone(),
                        field: role.clone(),
                        kind,
                    }),
                    None => Err(binding(
                        at.clone(),
                        format!("`{text}` doesn't point at a caller"),
                        "not a user field",
                        &format!(
                            "An `actions:` line names a field of a record that points at the caller, a reference to the user or service entity; `{roles}.{role}` is not one."
                        ),
                        "Name a field that refers to the user, or a role, or `Access`",
                    )),
                }
            }
            Written::Role {
                roles,
                role,
                via: None,
            } => role_of(lookup, memberships, &roles, &role, &at, &text).map(|m| ActionWho::Role {
                membership: m.entity.clone(),
                role: role.clone(),
            }),
            // A condition on a record, or another record's grant,
            // decides per record, which a line doesn't (chunk F6).
            Written::When { .. } => Err(binding(
                at.clone(),
                format!(
                    "`{text}` can't stand under `{}:`",
                    if matches!(section, Section::Channels) {
                        "channels"
                    } else {
                        "actions"
                    }
                ),
                "a condition on a record",
                &format!(
                    "{}, so it holds no `when:`; a condition on a record belongs in that entity's `policy:`.",
                    section.lets()
                ),
                "Remove `(when: ...)`, or move the entry to the entity's `policy:`",
            )),
            Written::Linked { .. } => Err(binding(
                at.clone(),
                format!(
                    "`{text}` can't stand under `{}:`",
                    if matches!(section, Section::Channels) {
                        "channels"
                    } else {
                        "actions"
                    }
                ),
                "another record's grant",
                &format!(
                    "{}, so it names no other record's grant; that belongs in the entity's `policy:`.",
                    section.lets()
                ),
                "Move the entry to the `policy:` of the entity whose records it lets people reach",
            )),
            Written::Role {
                roles,
                via: Some(_),
                ..
            } if entities.get(&roles).is_some() => Err(binding(
                at.clone(),
                format!(
                    "`{text}` can't stand under `{}:`",
                    if matches!(section, Section::Channels) {
                        "channels"
                    } else {
                        "actions"
                    }
                ),
                "another record's grant",
                &format!(
                    "{}, so it names no other record's grant; that belongs in the entity's `policy:`.",
                    section.lets()
                ),
                "Move the entry to the `policy:` of the entity whose records it lets people reach",
            )),
            Written::Field(field) => Err(binding(
                at.clone(),
                format!("`{field}` doesn't say whose field it is"),
                "a bare field",
                "A line under root `policy { }` holds for every record, so a field names its entity: `<Entity>.<field>`.",
                &format!("Write `<Entity>.{field}`"),
            )),
            _ => Err(binding(
                at.clone(),
                format!(
                    "`{text}` isn't someone {} can be granted to",
                    if matches!(section, Section::Channels) {
                        "a channel"
                    } else {
                        "an action"
                    }
                ),
                "not a field, a role or `Access`",
                section.names(),
                "Name one of these",
            )),
        };
        let resolved = match resolved {
            Ok(w) if query => query_entry(w, memberships, at, &text, written),
            Ok(w) if privacy_line => privacy_entry(w, memberships, at, &text),
            other => other,
        };
        match resolved {
            Ok(w) => who.push(w),
            Err(problem) => problems.push(problem),
        }
    }
    (who, written_who)
}

/// An entry of `privacy.create_request`'s line (area 15, "Made by staff"):
/// a role held across the whole application, since anyone it lets in may
/// start an erasure of any person's data.
#[allow(clippy::result_large_err)]
fn privacy_entry(
    who: ActionWho,
    memberships: &[Membership],
    at: Span,
    text: &str,
) -> Result<ActionWho, Diagnostic> {
    match &who {
        ActionWho::Role { membership, .. }
            if memberships
                .iter()
                .any(|m| m.entity == *membership && m.scope.is_none()) =>
        {
            Ok(who)
        }
        _ => Err(binding(
            at,
            format!("`{text}` can't be granted `privacy.create_request`"),
            "not a role across the application",
            "`privacy.create_request` starts an export or an erasure of anyone's data, after someone has checked who they are, so only a role held across the whole application may have it.",
            "Name a role held across the whole application",
        )),
    }
}

/// An entry of the line listing a query (area 9, "Listing a query"): it is
/// checked as the query starts, before any record is read, so it names
/// only callers that depend on no record, anyone signed in or a role held
/// across the whole application; anything else is
/// `policy.binding_invalid`.
#[allow(clippy::result_large_err)]
fn query_entry(
    who: ActionWho,
    memberships: &[Membership],
    at: Span,
    text: &str,
    written: &str,
) -> Result<ActionWho, Diagnostic> {
    let checked = "A listed query's line is checked as the query starts, before it reads a record, and its records stay filtered by its entity's `read:`, so it names only callers that depend on no record: `Access.authenticated`, or a role held across the whole application.";
    let next = format!(
        "Name `Access.authenticated` or a role held across the whole application for `{written}`, or leave the query unlisted"
    );
    match &who {
        ActionWho::Signed => Ok(who),
        ActionWho::Role { membership, .. }
            if memberships
                .iter()
                .any(|m| m.entity == *membership && m.scope.is_none()) =>
        {
            Ok(who)
        }
        ActionWho::Role { membership, .. } => {
            let scope = memberships
                .iter()
                .find(|m| m.entity == *membership)
                .and_then(|m| m.scope_entity.clone())
                .unwrap_or_default();
            Err(binding(
                at,
                format!("`{text}` is a role held in a `{scope}`, which a listed query can't name"),
                "held in a record",
                &format!(
                    "`{text}` is held in one `{scope}`, which no record tells the query as it starts. {checked}"
                ),
                &next,
            ))
        }
        ActionWho::Field { entity, .. } => Err(binding(
            at,
            format!("`{text}` depends on a `{entity}`, which a listed query can't name"),
            "depends on a record",
            &format!(
                "`{text}` is the caller one `{entity}` points at, which no record tells the query as it starts. {checked}"
            ),
            &next,
        )),
        ActionWho::Public => Err(binding(
            at,
            format!("A listed query can't name `{text}`"),
            "anyone at all",
            &format!(
                "A query is listed when it needs fewer people than its entity's `read:`, and its records stay filtered by that `read:`, so `{text}` would let in nobody the entity doesn't. {checked}"
            ),
            &format!(
                "Remove the line, or name `Access.authenticated` or a role held across the whole application for `{written}`"
            ),
        )),
        ActionWho::System => Err(binding(
            at,
            format!("A listed query can't name `{text}`"),
            "schedules and subscribers",
            &format!(
                "No request is the system, and schedules and subscribers read through the entity's `read:` with an unlisted query. {checked}"
            ),
            &next,
        )),
    }
}

/// The query `names` names: `domain.query`, or the bare query of a
/// single-file project.
fn query_named(lookup: &Lookup<'_>, names: &[String]) -> Option<String> {
    let (domain, query) = match names {
        [query] => (None, query),
        [domain, query] => (Some(domain), query),
        _ => return None,
    };
    let symbol = lookup
        .declared(query)
        .iter()
        .find(|s| s.kind == ItemKind::Query)?;
    let matches = match (&symbol.ownership, domain) {
        (Ownership::Domain(holder), Some(domain)) => holder == domain,
        (Ownership::Loose, None) => true,
        _ => false,
    };
    matches.then(|| query.clone())
}

fn written_who_kind(expr: &Expr) -> Written {
    written_who(expr)
}

fn access_word(word: &str) -> Option<AccessWord> {
    AccessWord::from_name(word)
}

fn access_unknown(span: Span, word: &str) -> Diagnostic {
    let near = nearest(word, AccessWord::NAMES.iter().copied());
    binding(
        span,
        format!("`Access.{word}` isn't someone a grant can name"),
        "not one of `Access`'s values",
        "`Access.authenticated` is anyone signed in, `Access.public` anyone at all, and `Access.system` schedules and subscribers.",
        &match near {
            Some(near) => format!("Use `Access.{near}`"),
            None => "Use `Access.authenticated`, `Access.public` or `Access.system`".to_string(),
        },
    )
}

fn subject_duplicate(span: Span, written: &str) -> Diagnostic {
    Diagnostic::new(
        &rule::POLICY_SUBJECT_DUPLICATE,
        format!("`{written}` is listed twice"),
    )
    .at(span, "listed again")
    .reason("A grant list means \"any of these\", so naming someone twice adds nothing and hides which line was meant.")
    .next(format!("Remove the second `{written}`"))
}

fn root_unknown(path: &str, node: &jadpo_syntax::SyntaxNode, word: &str) -> Diagnostic {
    let span = node_span(path, node);
    let near = nearest(word, ["tenant", "actions", "channels"]);
    let problem = Diagnostic::new(
        &rule::POLICY_EFFECT_UNKNOWN,
        format!("`{word}` isn't part of root `policy {{ }}`"),
    )
    .at(span.clone(), "not part of root policy")
    .reason(match near {
        Some(near) => format!("Root `policy {{ }}` holds `tenant:`, `actions:` and `channels:`; everything else is written beside each entity. Did you mean `{near}`?"),
        None => "Root `policy { }` holds `tenant:`, `actions:` and `channels:`; everything else is written beside each entity.".to_string(),
    });
    match near {
        Some(near) => problem.next(format!("Use `{near}`")).edit(span, near),
        None => problem.next(format!(
            "Remove `{word}`, or write it in the entity's `policy:`"
        )),
    }
}

/// `borrow:` under `actions:` in a project with domains, where an action
/// is `domain.action`: says so, with the edit when one domain has it.
fn bare_action(lookup: &Lookup<'_>, action: &str, span: &Span) -> Option<Diagnostic> {
    let declared = lookup.declared(action);
    let kind = if declared.iter().any(|s| s.kind == ItemKind::Action) {
        ItemKind::Action
    } else {
        ItemKind::Query
    };
    let domains: Vec<String> = declared
        .iter()
        .filter(|s| s.kind == kind)
        .filter_map(|s| s.ownership.domain().map(str::to_string))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let reason = if kind == ItemKind::Action {
        "Root `policy { }` names each action through its domain, `domain.action`, as a call from outside the domain does; a bare name is for a single-file project."
    } else {
        "Root `policy { }` names each query through its domain, `domain.query`, as a call from outside the domain does; a bare name is for a single-file project."
    };
    match domains.as_slice() {
        [] => None,
        [domain] => Some(
            Diagnostic::new(
                &rule::POLICY_BINDING_INVALID,
                format!("`{action}` belongs to domain `{domain}`"),
            )
            .at(span.clone(), "needs its domain")
            .reason(reason)
            .next(format!(
                "Write `{domain}.{action}`; `jadpo fmt` then imports `{domain}` in place of `{action}`"
            ))
            .edit(
                Span::new(span.path.clone(), span.start, span.start),
                format!("{domain}."),
            ),
        ),
        several => {
            let written: Vec<String> = several
                .iter()
                .map(|domain| format!("`{domain}.{action}`"))
                .collect();
            Some(
                Diagnostic::new(
                    &rule::POLICY_BINDING_INVALID,
                    format!(
                        "`{action}` is {} in {} domains",
                        if kind == ItemKind::Action {
                            "an action"
                        } else {
                            "a query"
                        },
                        several.len()
                    ),
                )
                .at(span.clone(), "needs its domain")
                .reason(reason)
                .next(format!("Write {}", crate::or_list(&written))),
            )
        }
    }
}

/// The action `names` names: `domain.action`, or the bare action of a
/// single-file project.
fn action_named(lookup: &Lookup<'_>, names: &[String]) -> Option<String> {
    let (domain, action) = match names {
        [action] => (None, action),
        [domain, action] => (Some(domain), action),
        _ => return None,
    };
    let symbol = lookup
        .declared(action)
        .iter()
        .find(|s| s.kind == ItemKind::Action)?;
    let matches = match (&symbol.ownership, domain) {
        (Ownership::Domain(holder), Some(domain)) => holder == domain,
        (Ownership::Loose, None) => true,
        _ => false,
    };
    matches.then(|| action.clone())
}

/// The entity called `name`'s policy, read and resolved.
#[salsa::tracked(returns(ref))]
pub fn policy_read<'db>(db: &'db dyn Db, project: Project, name: Name<'db>) -> Option<PolicyRead> {
    let lookup = Lookup::new(db, project);
    let entity = Entities::new(db, project).get(name.text(db))?;
    let (path, decl) = entity_decl(&lookup, db, project, name.text(db))?;
    let memberships = memberships(db, project);
    let root = root_read(db, project);
    let mut problems = Vec::new();
    let found = sections(&decl, "policy");
    for again in found.iter().skip(1) {
        problems.push(
            Diagnostic::new(
                &rule::POLICY_DECLARATION_DUPLICATE,
                format!("`{}` declares `policy:` twice", entity.name),
            )
            .at(key_span(&path, again), "declared again")
            .also(key_span(&path, &found[0]), "first declared here")
            .reason("An entity's grants are one list per effect in one `policy:`, so \"who can delete this?\" is always one line.")
            .next("Move what the second `policy:` holds into the first, and remove it"),
        );
    }
    let mut policy = EntityPolicy {
        entity: entity.name.clone(),
        lists: BTreeMap::new(),
        tenancy: None,
        shared: false,
        fixed: Vec::new(),
        decides: Vec::new(),
        fields: Vec::new(),
        scopes: BTreeMap::new(),
    };
    let mut tenant_written: Option<(Expr, Span)> = None;
    let mut places: Vec<(String, Span)> = Vec::new();
    let mut dependent: Vec<(Effect, Grant, Span)> = Vec::new();
    if let Some(section) = found.first() {
        let mut seen: BTreeMap<String, Span> = BTreeMap::new();
        for item in section.block().iter().flat_map(|list| list.member_items()) {
            let MemberItem::Member(member) = item else {
                if let MemberItem::Elision(_) = item {
                    continue;
                }
                problems.push(effect_unknown(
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
            let known = Effect::from_word(&word).is_some() || word == "tenant" || word == "scopes";
            if !known {
                problems.push(effect_unknown(&path, key.syntax(), &word));
                continue;
            }
            if let Some(first) = seen.get(&word) {
                let rule = if word == "tenant" {
                    &rule::POLICY_SCOPE_DUPLICATE
                } else {
                    &rule::POLICY_EFFECT_DUPLICATE
                };
                problems.push(
                    Diagnostic::new(rule, format!("`{word}:` is given twice"))
                        .at(span, "given again")
                        .also(first.clone(), "first given here")
                        .reason(format!("`{}`'s policy gives each list once, so \"who may {word}?\" is always one line.", entity.name))
                        .next(format!("Merge the two `{word}:` lists into one")),
                );
                continue;
            }
            seen.insert(word.clone(), span.clone());
            if word == "scopes" {
                places.push((word.clone(), node_span(&path, member.syntax())));
                policy.scopes = scopes(db, project, &path, &member, &mut problems);
                continue;
            }
            places.push((word.clone(), node_span(&path, member.syntax())));
            if word == "tenant" {
                if let Some(value) = member.value() {
                    let at = node_span(&path, value.syntax());
                    tenant_written = Some((value, at));
                }
                continue;
            }
            let Some(effect) = Effect::from_word(&word) else {
                continue;
            };
            let Some(items) = entries(member.value().as_ref()) else {
                problems.push(binding(
                    member
                        .value()
                        .map_or(span.clone(), |v| node_span(&path, v.syntax())),
                    format!("`{word}:` isn't given a list"),
                    "not a list",
                    "Each grant lists who may do it, in `[ ]`: `read: [Access.authenticated]`.",
                    "Write the list in `[ ]`",
                ));
                continue;
            };
            let mut list = GrantList::default();
            for expr in items {
                let text = entry_text(&expr);
                let at = node_span(&path, expr.syntax());
                if list.written.contains(&text) {
                    problems.push(subject_duplicate(at, &text));
                    continue;
                }
                list.written.push(text.clone());
                match resolve_who(
                    db,
                    project,
                    &lookup,
                    entity,
                    memberships,
                    &expr,
                    &text,
                    &at,
                    effect,
                ) {
                    Ok(grant) => {
                        if grant.record_dependent() {
                            dependent.push((effect, grant.clone(), at.clone()));
                        }
                        if !list.grants.contains(&grant) {
                            list.grants.push(grant);
                        }
                    }
                    Err(problem) => problems.push(problem),
                }
            }
            policy.lists.insert(effect, list);
        }
    }
    // Tenancy (area 9, "Tenancy").
    let tenant = root.model.tenant.clone();
    match (&tenant, &tenant_written) {
        (_, Some((value, at)))
            if pair(value)
                == Some((TenancyWord::NAME.to_string(), TenancyWord::Shared.name().to_string())) =>
        {
            let _ = at;
            policy.shared = true;
        }
        (Some(tenant), Some((value, at))) => {
            let field = match value {
                Expr::NameRef(name) => tree::name_ref_text(name),
                _ => None,
            };
            let refers = field.as_deref().is_some_and(|f| {
                entity.fields.iter().any(|x| {
                    x.name == f && x.reference.as_ref().is_some_and(|r| r.target == *tenant)
                })
            });
            match field {
                Some(field) if refers => {
                    policy.tenancy = Some(Tenancy {
                        entity: tenant.clone(),
                        via: field,
                    })
                }
                _ => problems.push(binding(
                    at.clone(),
                    format!("`tenant: {}` isn't a reference to `{tenant}`", tree::written(value.syntax())),
                    "not a reference to the tenant",
                    &format!("An entity's `tenant:` names which of its references to `{tenant}` its records belong to, or says `Tenancy.shared` for records every tenant shares."),
                    &format!("Name a field typed `{tenant}.id`, or write `Tenancy.shared`"),
                )),
            }
        }
        (None, Some((value, at))) => problems.push(binding(
            at.clone(),
            format!("`tenant: {}` names a tenant nobody declared", tree::written(value.syntax())),
            "no tenant",
            "An entity's `tenant:` says which tenant its records belong to, and root `policy { }` declares no `tenant:`.",
            "Remove `tenant:`, or declare the tenant in `policy.jadpo`",
        )),
        (Some(tenant), None) => {
            let refs = references_to(entity, tenant);
            if entity.name == *tenant {
                policy.tenancy = Some(Tenancy {
                    entity: tenant.clone(),
                    via: "id".to_string(),
                });
            } else {
                match refs.as_slice() {
                    [one] => {
                        policy.tenancy = Some(Tenancy {
                            entity: tenant.clone(),
                            via: one.clone(),
                        })
                    }
                    [] => problems.push(
                        Diagnostic::new(
                            &rule::POLICY_SCOPE_MISSING,
                            format!("`{}` doesn't belong to a `{tenant}`", entity.name),
                        )
                        .at(lookup_name_span(&path, &decl), format!("no reference to `{tenant}`"))
                        .reason(format!(
                            "Root `policy {{ }}` names `{tenant}` as the tenant, so every entity carries its own reference to it and its grants apply only within the `{tenant}`s where the caller has a membership; an entity every tenant shares says `tenant: Tenancy.shared`."
                        ))
                        .next(format!(
                            "Add a field typed `{tenant}.id` to `{}`, or `tenant: Tenancy.shared` to its `policy:`",
                            entity.name
                        )),
                    ),
                    _ => problems.push(
                        Diagnostic::new(
                            &rule::POLICY_SCOPE_AMBIGUOUS,
                            format!("`{}` refers to `{tenant}` twice", entity.name),
                        )
                        .at(lookup_name_span(&path, &decl), "which one is its tenant?")
                        .reason(format!(
                            "`{}` has {} references to `{tenant}`, the tenant, so its `policy:` says which one its records belong to.",
                            entity.name,
                            refs.len()
                        ))
                        .next(format!("Add `tenant: {}` to its `policy:`", refs[0])),
                    ),
                }
            }
        }
        (None, None) => {}
    }
    // A caller is found by their subject across the whole application, and
    // a tenant's unique rules hold within each tenant (area 9).
    if let Some(tenancy) = policy.tenancy.as_ref().filter(|t| t.via != "id") {
        let identity = crate::identity::identity(db, project);
        for variant in identity.variants.iter().filter(|v| v.entity == entity.name) {
            if variant.subject == tenancy.via {
                continue;
            }
            problems.push(
                Diagnostic::new(
                    &rule::TYPE_PRINCIPAL_SUBJECT_NOT_UNIQUE,
                    format!(
                        "`{}.{}` doesn't identify one {}",
                        entity.name,
                        variant.subject,
                        variant.kind.name()
                    ),
                )
                .at(lookup_name_span(&path, &decl), "belongs to a tenant")
                .reason(format!(
                    "A caller is looked up by its subject, so the subject names exactly one record: `{}` belongs to the tenant, so its unique rules hold within each `{}`, and `{}.{}` is unique only there.",
                    entity.name, tenancy.entity, entity.name, variant.subject
                ))
                .next(format!(
                    "Add `tenant: Tenancy.shared` to `{}`'s `policy:`",
                    entity.name
                )),
            );
        }
    }
    // Each field's own `policy:` (area 9, "Field restrictions").
    for (field, member) in field_policies(&decl, entity) {
        places.push((format!("field {field}"), node_span(&path, member.syntax())));
        if let Some(read) = field_policy(
            db,
            project,
            &lookup,
            entity,
            memberships,
            &policy,
            &path,
            &field,
            &member,
            &mut problems,
            &mut dependent,
        ) {
            policy.fields.push(read);
        }
    }
    // The fields only a listed action changes.
    let mut fixed: Vec<String> = Vec::new();
    // Of them, those a `when:` tests or another record's grant goes
    // through, which decide who may reach the record (chunk F6).
    let mut decides: Vec<String> = Vec::new();
    let field_lists = policy.fields.iter().flat_map(|field| field.lists.values());
    for list in policy.lists.values().chain(field_lists) {
        for grant in &list.grants {
            let mut tested = std::collections::BTreeSet::new();
            if let Grant::When { condition, .. } = grant {
                condition.fields(&mut tested);
            }
            if let Some((_, _, Hop::Reference(via))) = grant.through() {
                tested.insert(via.clone());
            }
            for field in tested {
                if !decides.contains(&field) {
                    decides.push(field);
                }
            }
            let field = match grant.unconditional() {
                Grant::Caller { field, .. } => Some(field),
                Grant::Role { via: Some(via), .. } => Some(via),
                _ => None,
            };
            if let Some(field) = field
                && field != "id"
                && !fixed.contains(field)
            {
                fixed.push(field.clone());
            }
        }
    }
    decides.retain(|field| field != "id" && !fixed.contains(field));
    fixed.extend(decides.iter().cloned());
    if let Some(tenancy) = &policy.tenancy
        && tenancy.via != "id"
        && !fixed.contains(&tenancy.via)
    {
        fixed.push(tenancy.via.clone());
    }
    if let Some(membership) = memberships.iter().find(|m| m.entity == entity.name) {
        for field in membership.scope.iter().chain([&membership.member]) {
            if !fixed.contains(field) {
                fixed.push(field.clone());
            }
        }
    }
    fixed.sort_by_key(|name| entity.fields.iter().position(|f| f.name == *name));
    decides.sort_by_key(|name| entity.fields.iter().position(|f| f.name == *name));
    policy.fixed = fixed;
    policy.decides = decides;
    Some(PolicyRead {
        model: Arc::new(policy),
        path,
        places,
        dependent,
        problems,
    })
}

fn lookup_name_span(path: &str, decl: &ast::EntityDecl) -> Span {
    decl.name().map_or_else(
        || node_span(path, decl.syntax()),
        |name| node_span(path, name.syntax()),
    )
}

/// An entity's `scopes: { read: OAuthScope.todos_read }` (area 9,
/// "Scopes"; chunk N2): for each effect it names, the scope a narrowed
/// token must carry beside a grant, one of those `authentication.jadpo`
/// declares. A mistake is reported and leaves its effect out, which only
/// narrows: an effect with no scope is refused to every narrowed token.
fn scopes(
    db: &dyn Db,
    project: Project,
    path: &str,
    member: &ast::Member,
    problems: &mut Vec<Diagnostic>,
) -> BTreeMap<Effect, ScopeNeed> {
    let mut out: BTreeMap<Effect, ScopeNeed> = BTreeMap::new();
    let Some(list) = member.block() else {
        let at = member.value().map_or_else(
            || node_span(path, member.syntax()),
            |value| node_span(path, value.syntax()),
        );
        problems.push(binding(
            at,
            "`scopes:` isn't a block".to_string(),
            "not a block",
            "`scopes:` names, for each effect, the scope a token issued to another application needs as well as a grant: `scopes: { read: OAuthScope.<name> }`.",
            "Write `scopes: { <effect>: OAuthScope.<name> }`",
        ));
        return out;
    };
    let identity = crate::identity::identity(db, project);
    let mut seen: BTreeMap<Effect, Span> = BTreeMap::new();
    for item in list.member_items() {
        let MemberItem::Member(entry) = item else {
            if !matches!(item, MemberItem::Elision(_)) {
                problems.push(effect_unknown(
                    path,
                    item.syntax(),
                    &tree::written(item.syntax()),
                ));
            }
            continue;
        };
        let Some(key) = entry.member_key() else {
            continue;
        };
        let word = tree::written(key.syntax());
        let span = node_span(path, key.syntax());
        let Some(effect) = Effect::from_word(&word) else {
            let near = nearest(&word, Effect::ALL.map(Effect::word));
            let problem = Diagnostic::new(
                &rule::POLICY_EFFECT_UNKNOWN,
                format!("`{word}` isn't an effect a scope narrows"),
            )
            .at(span.clone(), "not an effect")
            .reason("`scopes:` names the scope each of `create`, `read`, `update` and `delete` needs of a token issued to another application.");
            problems.push(match near {
                Some(near) => problem.next(format!("Use `{near}`")).edit(span, near),
                None => problem.next(format!("Remove `{word}:`")),
            });
            continue;
        };
        if let Some(first) = seen.get(&effect) {
            problems.push(
                Diagnostic::new(
                    &rule::POLICY_EFFECT_DUPLICATE,
                    format!("`scopes:` gives `{word}:` twice"),
                )
                .at(span, "given again")
                .also(first.clone(), "first given here")
                .reason("Each effect needs one scope, so \"which scope lets a token do this?\" is always one line.")
                .next(format!("Remove the second `{word}:`")),
            );
            continue;
        }
        seen.insert(effect, span.clone());
        let Some(value) = entry.value() else {
            continue;
        };
        let written = tree::written(value.syntax());
        let at = node_span(path, value.syntax());
        let named = pair(&value)
            .filter(|(ty, _)| ty == jadpo_std::standard::security::OAUTH_SCOPE)
            .map(|(_, name)| name);
        let Some(name) = named else {
            problems.push(binding(
                at,
                format!("`{word}: {written}` isn't a scope"),
                "not `OAuthScope.<name>`",
                "Each effect names one scope, `OAuthScope.<name>`, which a token must carry as well as a grant; a list would read as \"any of\".",
                "Write `OAuthScope.<name>`, naming a scope `authentication.jadpo` declares",
            ));
            continue;
        };
        let Some(scope) = identity.scope(&name) else {
            let declared: Vec<&str> = identity
                .scopes
                .iter()
                .flatten()
                .map(|scope| scope.name.as_str())
                .collect();
            let (reason, next) = if identity.scopes.is_none() {
                (
                    "A scope narrows a token issued to another application, and no way in declares the scopes its tokens carry: `external_token:` declares them in `scopes: { <name>: \"<scope-token>\" }`.".to_string(),
                    format!("Declare `{name}` in `external_token: {{ scopes: }}`, or remove `scopes:`"),
                )
            } else {
                let near = nearest(&name, declared.iter().copied());
                let listed: Vec<String> = declared
                    .iter()
                    .map(|scope| format!("`OAuthScope.{scope}`"))
                    .collect();
                (
                    format!(
                        "`OAuthScope` here is one of the scopes `authentication.jadpo` declares: {}.{}",
                        crate::and_list(&listed),
                        near.map_or_else(String::new, |near| format!(
                            " Did you mean `OAuthScope.{near}`?"
                        ))
                    ),
                    match near {
                        Some(near) => format!("Use `OAuthScope.{near}`"),
                        None => format!("Declare `{name}` in `external_token: {{ scopes: }}`"),
                    },
                )
            };
            problems.push(binding(
                at,
                format!("`OAuthScope.{name}` isn't a declared scope"),
                "no such scope",
                &reason,
                &next,
            ));
            continue;
        };
        out.insert(
            effect,
            ScopeNeed {
                written,
                token: scope.token.clone(),
            },
        );
    }
    out
}

fn effect_unknown(path: &str, node: &jadpo_syntax::SyntaxNode, word: &str) -> Diagnostic {
    let span = node_span(path, node);
    let known = ["create", "read", "update", "delete", "tenant"];
    let near = nearest(word, known);
    let problem = Diagnostic::new(
        &rule::POLICY_EFFECT_UNKNOWN,
        format!("`{word}` isn't something a policy grants"),
    )
    .at(span.clone(), "not a grant or a setting")
    .reason(match near {
        Some(near) => format!("An entity's `policy:` lists who may `create`, `read`, `update` and `delete` its records, and may say which `tenant:` they belong to. Every action takes its permission from these. Did you mean `{near}`?"),
        None => "An entity's `policy:` lists who may `create`, `read`, `update` and `delete` its records, and may say which `tenant:` they belong to. Every action takes its permission from these; one that needs others is listed under `actions:` in `policy.jadpo`.".to_string(),
    });
    match near {
        Some(near) => problem.next(format!("Use `{near}`")).edit(span, near),
        None => problem.next(format!("Remove `{word}`")),
    }
}

/// One entry of an entity's grant list for `effect`, resolved against the
/// entity.
#[allow(clippy::too_many_arguments, clippy::result_large_err)]
fn resolve_who(
    db: &dyn Db,
    project: Project,
    lookup: &Lookup<'_>,
    entity: &EntityModel,
    memberships: &[Membership],
    expr: &Expr,
    text: &str,
    at: &Span,
    effect: Effect,
) -> Result<Grant, Diagnostic> {
    resolve_written(
        db,
        project,
        lookup,
        entity,
        memberships,
        written_who(expr),
        text,
        at,
        effect,
    )
}

#[allow(clippy::too_many_arguments, clippy::result_large_err)]
fn resolve_written(
    db: &dyn Db,
    project: Project,
    lookup: &Lookup<'_>,
    entity: &EntityModel,
    memberships: &[Membership],
    written: Written,
    text: &str,
    at: &Span,
    effect: Effect,
) -> Result<Grant, Diagnostic> {
    match written {
        Written::When { entry, condition } => {
            let grant = resolve_written(
                db,
                project,
                lookup,
                entity,
                memberships,
                *entry,
                text,
                at,
                effect,
            )?;
            let mut problems = Vec::new();
            let found = crate::data::lifecycle::grant_condition(
                lookup,
                &at.path,
                entity,
                &condition,
                &mut problems,
            );
            if !problems.is_empty() {
                return Err(problems.remove(0));
            }
            let Some(condition_model) = found else {
                return Err(binding(
                    at.clone(),
                    format!("`{text}` isn't someone a grant can name"),
                    "not a condition on the record",
                    "A grant's `when:` is a condition on the record's own fields, as a lifecycle's `visible:` is.",
                    "Write `when: <field> == <value>`",
                ));
            };
            let test = condition
                .syntax()
                .text()
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            Ok(Grant::When {
                grant: Box::new(grant),
                condition: condition_model,
                written: text.to_string(),
                test,
            })
        }
        Written::Linked {
            entity: far,
            effect: word,
            link,
            field,
        } => resolve_link(
            db, project, lookup, entity, &far, &word, &link, &field, text, at, effect,
        ),
        Written::Role { roles, role, via }
            if crate::data::Entities::new(db, project)
                .get(&roles)
                .is_some() =>
        {
            let Some(via) = via else {
                return Err(binding(
                    at.clone(),
                    format!("`{text}` doesn't say which `{roles}`"),
                    "names no record",
                    &format!(
                        "An entry naming `{roles}`'s grant lets in whoever may {role} the `{roles}` this record reaches, so it names how: a reference this record holds, `{roles}.{role}(<reference>)`, or a link entity's reference to it, `{roles}.{role}(<Link>.<reference>)`."
                    ),
                    &format!("Write `{roles}.{role}(<reference to {roles}>)`"),
                ));
            };
            resolve_hop(db, project, lookup, entity, &roles, &role, &via, text, at)
        }
        Written::Field(field) => {
            if let Some(kind) = caller_kind(db, project, entity, &field) {
                return Ok(Grant::Caller { field, kind });
            }
            let user = principal_entity(db, project, PrincipalKind::User);
            let exists = entity.fields.iter().any(|f| f.name == field);
            let reason = match (&user, exists) {
                (Some(user), true) => format!(
                    "A field names who may do this when it points at the caller: a reference to `{user}`, the principal's user entity, typed `{user}.id`. `{}.{field}` isn't.",
                    entity.name
                ),
                (Some(user), false) => format!(
                    "`{}` has no field `{field}`. A field names who may do this when it is a reference to `{user}`, the principal's user entity.",
                    entity.name
                ),
                (None, _) => "A field names who may do this when it points at the caller, a reference to the principal's user entity, and `app.jadpo` declares no `principal { }`.".to_string(),
            };
            Err(binding(
                at.clone(),
                format!("`{field}` doesn't point at a caller"),
                "not a user field",
                &reason,
                "Name a reference to the user, a membership role, or `Access`",
            ))
        }
        Written::Access(word) => match access_word(&word) {
            Some(AccessWord::Authenticated) => Ok(Grant::Signed),
            Some(AccessWord::Public) => Ok(Grant::Public),
            Some(AccessWord::System) => Ok(Grant::System),
            None => Err(access_unknown(at.clone(), &word)),
        },
        Written::Role { roles, role, via } => {
            let membership = role_of(lookup, memberships, &roles, &role, at, text)?;
            let Some(scope) = &membership.scope_entity else {
                if let Some(via) = via {
                    return Err(binding(
                        at.clone(),
                        format!("`{roles}` is held across the whole application"),
                        format!("`({via})` names nothing to apply through").as_str(),
                        &format!(
                            "`{}`'s roles are held across the whole application (`MembershipScope.application`), so a grant of one applies to every record and names no reference.",
                            membership.entity
                        ),
                        &format!("Write `{roles}.{role}`"),
                    ));
                }
                return Ok(Grant::Role {
                    membership: membership.entity.clone(),
                    role,
                    via: None,
                });
            };
            if let Some(via) = via {
                let refers = (via == "id" && entity.name == *scope)
                    || entity.fields.iter().any(|f| {
                        f.name == via && f.reference.as_ref().is_some_and(|r| r.target == *scope)
                    });
                if !refers {
                    return Err(binding(
                        at.clone(),
                        format!("`{via}` isn't a reference to `{scope}`"),
                        "not a reference to the role's scope",
                        &format!(
                            "`{roles}` is held in a `{scope}`, so `{roles}.{role}(...)` names one of `{}`'s references to `{scope}`.",
                            entity.name
                        ),
                        &format!("Name a field of `{}` typed `{scope}.id`", entity.name),
                    ));
                }
                return Ok(Grant::Role {
                    membership: membership.entity.clone(),
                    role,
                    via: Some(via),
                });
            }
            if entity.name == *scope {
                return Ok(Grant::Role {
                    membership: membership.entity.clone(),
                    role,
                    via: Some("id".to_string()),
                });
            }
            let refs = references_to(entity, scope);
            match refs.as_slice() {
                [one] => Ok(Grant::Role {
                    membership: membership.entity.clone(),
                    role,
                    via: Some(one.clone()),
                }),
                [] => Err(Diagnostic::new(
                    &rule::POLICY_SCOPE_MISSING,
                    format!("`{}` has no reference to `{scope}`", entity.name),
                )
                .at(at.clone(), format!("a role held in a `{scope}`"))
                .reason(format!(
                    "`{roles}` is held in a `{scope}` (`{}`'s `scope:`), and a role applies to a record through the record's reference to its scope, so `{}` needs a field typed `{scope}.id`.",
                    membership.entity, entity.name
                ))
                .next(format!(
                    "Add a reference to `{scope}` to `{}`, or name someone else",
                    entity.name
                ))),
                _ => Err(Diagnostic::new(
                    &rule::POLICY_SCOPE_AMBIGUOUS,
                    format!("`{}` refers to `{scope}` more than once", entity.name),
                )
                .at(at.clone(), "through which reference?")
                .reason(format!(
                    "`{roles}` is held in a `{scope}`, and `{}` has {} references to `{scope}` ({}), so the grant names the one it means.",
                    entity.name,
                    refs.len(),
                    crate::and_list(&refs.iter().map(|r| format!("`{r}`")).collect::<Vec<_>>())
                ))
                .next(format!("Write `{roles}.{role}({})`", refs[0]))),
            }
        }
        Written::Other => Err(binding(
            at.clone(),
            format!("`{text}` isn't someone a grant can name"),
            "not a user field, a role or `Access`",
            "A grant names a field of the record that points at the caller, a membership role (`<Role>.<value>`), or `Access.authenticated`, `Access.public` or `Access.system`.",
            "Name one of these",
        )),
    }
}

/// The domain the entity called `name` belongs to, when it belongs to one.
fn domain_of(lookup: &Lookup<'_>, name: &str) -> Option<String> {
    lookup
        .declared(name)
        .iter()
        .find(|s| s.kind == ItemKind::Entity)
        .and_then(|s| match &s.ownership {
            Ownership::Domain(domain) => Some(domain.clone()),
            _ => None,
        })
}

/// The effect another record's grant names (chunk F6): `read`, `update`
/// or `delete`, never `create`, since the far record already exists.
#[allow(clippy::result_large_err)]
fn far_effect(far: &str, word: &str, text: &str, at: &Span) -> Result<Effect, Diagnostic> {
    match Effect::from_word(word) {
        Some(Effect::Create) => Err(binding(
            at.clone(),
            format!("`{text}` names `{far}`'s `create:`"),
            "a record that already exists",
            &format!(
                "An entry naming another record's grant lets in whoever may read, update or delete that `{far}`, which already exists, so it names `{far}.read`, `{far}.update` or `{far}.delete`."
            ),
            &format!("Name `{far}.read`, `{far}.update` or `{far}.delete`"),
        )),
        Some(effect) => Ok(effect),
        None => {
            let near = nearest(word, ["read", "update", "delete"]);
            Err(binding(
                at.clone(),
                format!("`{word}` isn't one of `{far}`'s grants"),
                "not `read`, `update` or `delete`",
                &format!(
                    "An entry naming another record's grant lets in whoever may do one thing to that `{far}`: `{far}.read`, `{far}.update` or `{far}.delete`."
                ),
                &match near {
                    Some(near) => format!("Write `{far}.{near}`"),
                    None => format!("Name `{far}.read`, `{far}.update` or `{far}.delete`"),
                },
            ))
        }
    }
}

/// Whether the record of `far` (and of `link`, when the hop goes through
/// one) may be reached from `entity`'s grants: kept in the same store,
/// not in Redis, and in the same domain (chunk F6).
#[allow(clippy::result_large_err)]
fn reachable(
    lookup: &Lookup<'_>,
    entity: &EntityModel,
    other: &EntityModel,
    text: &str,
    at: &Span,
) -> Result<(), Diagnostic> {
    let (theirs, ours) = (
        domain_of(lookup, &other.name),
        domain_of(lookup, &entity.name),
    );
    if theirs != ours {
        return Err(binding(
            at.clone(),
            format!("`{text}` goes into another domain"),
            &format!("`{}` belongs to another domain", other.name),
            &format!(
                "An entry naming another record's grant is checked in the same statement as `{}`'s own, so it reaches only records of `{}`'s domain; another domain's records are reached through its actions.",
                entity.name, entity.name
            ),
            &format!("Name a record of `{}`'s own domain", entity.name),
        ));
    }
    if other.redis || other.store != entity.store {
        let (label, why) = if other.redis {
            (
                "kept in Redis",
                format!(
                    "`{}` is kept in Redis, which a statement can't read",
                    other.name
                ),
            )
        } else {
            (
                "kept in another store",
                format!(
                    "`{}` is kept in another store, which a statement on `{}`'s can't read",
                    other.name, entity.name
                ),
            )
        };
        return Err(binding(
            at.clone(),
            format!("`{text}` goes into another store"),
            label,
            &format!(
                "An entry naming another record's grant is checked in the same statement as `{}`'s own, and {why}.",
                entity.name
            ),
            &format!(
                "Keep `{}` beside `{}`, or name someone else",
                other.name, entity.name
            ),
        ));
    }
    Ok(())
}

/// `ShoppingList.read(list_id)`: another record's grant through a reference
/// `entity` holds (chunk F6).
#[allow(clippy::too_many_arguments, clippy::result_large_err)]
fn resolve_hop(
    db: &dyn Db,
    project: Project,
    lookup: &Lookup<'_>,
    entity: &EntityModel,
    far: &str,
    word: &str,
    via: &str,
    text: &str,
    at: &Span,
) -> Result<Grant, Diagnostic> {
    let effect = far_effect(far, word, text, at)?;
    let refers = entity
        .fields
        .iter()
        .any(|f| f.name == via && f.reference.as_ref().is_some_and(|r| r.target == far));
    if !refers {
        let refs = references_to(entity, far);
        return Err(binding(
            at.clone(),
            format!("`{via}` isn't a reference to `{far}`"),
            &format!("not one of `{}`'s references to `{far}`", entity.name),
            &format!(
                "`{text}` lets in whoever may {word} the `{far}` this record reaches, so it names `{}`'s reference to `{far}`, or a link entity's reference to `{}`: `{far}.{word}(<Link>.<reference>)`.",
                entity.name, entity.name
            ),
            &match refs.first() {
                Some(one) => format!("Write `{far}.{word}({one})`"),
                None => format!("Name a field of `{}` typed `{far}.id`", entity.name),
            },
        ));
    }
    let entities = crate::data::Entities::new(db, project);
    if let Some(other) = entities.get(far) {
        reachable(lookup, entity, other, text, at)?;
    }
    Ok(Grant::Through {
        entity: far.to_string(),
        effect,
        hop: Hop::Reference(via.to_string()),
    })
}

/// `ShoppingList.read(ListEntry.item_id)`: another record's grant through
/// the records of a link entity that refer to `entity` (chunk F6).
#[allow(clippy::too_many_arguments, clippy::result_large_err)]
fn resolve_link(
    db: &dyn Db,
    project: Project,
    lookup: &Lookup<'_>,
    entity: &EntityModel,
    far: &str,
    word: &str,
    link: &str,
    field: &str,
    text: &str,
    at: &Span,
    list: Effect,
) -> Result<Grant, Diagnostic> {
    let entities = crate::data::Entities::new(db, project);
    let Some(far_model) = entities.get(far) else {
        return Err(binding(
            at.clone(),
            format!("`{text}` isn't someone a grant can name"),
            "not a user field, a role or `Access`",
            "A grant names a field of the record that points at the caller, a membership role (`<Role>.<value>`), `Access.authenticated`, `Access.public` or `Access.system`, or another record's grant, `<Entity>.read(<reference>)`.",
            "Name one of these",
        ));
    };
    let effect = far_effect(far, word, text, at)?;
    let Some(link_model) = entities
        .get(link)
        .filter(|_| link != entity.name && link != far)
    else {
        return Err(binding(
            at.clone(),
            format!("`{link}.{field}` isn't a link to `{}`", entity.name),
            "not a link entity's reference",
            &format!(
                "`{far}.{word}(<Link>.<reference>)` names an entity that joins a `{}` to a `{far}`, and its reference to `{}`.",
                entity.name, entity.name
            ),
            &format!(
                "Name a link entity's reference to `{}`, or `{}`'s own reference to `{far}`",
                entity.name, entity.name
            ),
        ));
    };
    let refers = link_model.fields.iter().any(|f| {
        f.name == field
            && f.reference
                .as_ref()
                .is_some_and(|r| r.target == entity.name)
    });
    if !refers {
        return Err(binding(
            at.clone(),
            format!("`{link}.{field}` isn't a reference to `{}`", entity.name),
            &format!("not `{link}`'s reference to `{}`", entity.name),
            &format!(
                "`{text}` lets in whoever may {word} a `{far}` that a `{link}` joins to this `{}`, so it names `{link}`'s reference to `{}`.",
                entity.name, entity.name
            ),
            &match references_to(link_model, &entity.name).first() {
                Some(one) => format!("Write `{far}.{word}({link}.{one})`"),
                None => format!("Name a field of `{link}` typed `{}.id`", entity.name),
            },
        ));
    }
    if list == Effect::Create {
        return Err(binding(
            at.clone(),
            format!("`{text}` can't decide who creates a `{}`", entity.name),
            "no link refers to a new record",
            &format!(
                "A new `{}` has no `{link}` referring to it yet, so no `{far}` is joined to it and the entry could let nobody in.",
                entity.name
            ),
            &format!(
                "Name who may create a `{}` some other way, such as a user field",
                entity.name
            ),
        ));
    }
    let ours = references_to(link_model, &entity.name);
    let theirs = references_to(link_model, far);
    if ours.len() > 1 || theirs.len() > 1 {
        let (target, refs) = if theirs.len() > 1 {
            (far, &theirs)
        } else {
            (entity.name.as_str(), &ours)
        };
        return Err(Diagnostic::new(
            &rule::POLICY_SCOPE_AMBIGUOUS,
            format!("`{link}` refers to `{target}` more than once"),
        )
        .at(at.clone(), "through which reference?")
        .reason(format!(
            "A link entity joins one `{}` to one `{far}`, and `{link}` has {} references to `{target}` ({}), so which records it joins is unclear.",
            entity.name,
            refs.len(),
            crate::and_list(&refs.iter().map(|r| format!("`{r}`")).collect::<Vec<_>>())
        ))
        .next(format!("Give `{link}` one reference to `{target}`, or name `{far}`'s grant another way")));
    }
    let Some(far_ref) = theirs.first().cloned() else {
        return Err(Diagnostic::new(
            &rule::POLICY_SCOPE_MISSING,
            format!("`{link}` has no reference to `{far}`"),
        )
        .at(at.clone(), format!("joins no `{far}`"))
        .reason(format!(
            "`{text}` lets in whoever may {word} a `{far}` that a `{link}` joins to this `{}`, so `{link}` needs a field typed `{far}.id`.",
            entity.name
        ))
        .next(format!("Add a reference to `{far}` to `{link}`, or name someone else")));
    };
    reachable(lookup, entity, link_model, text, at)?;
    reachable(lookup, entity, far_model, text, at)?;
    Ok(Grant::Through {
        entity: far.to_string(),
        effect,
        hop: Hop::Link {
            entity: link.to_string(),
            this: field.to_string(),
            far: far_ref,
        },
    })
}

/// Each field of `decl` with a `policy:` in its block, with that member.
fn field_policies(decl: &ast::EntityDecl, entity: &EntityModel) -> Vec<(String, ast::Member)> {
    let mut out = Vec::new();
    for (name, member) in tree::members(decl.member_list()) {
        let Some(field) = tree::name_text(&name) else {
            continue;
        };
        if !entity.fields.iter().any(|f| f.name == field) {
            continue;
        }
        let Some(Expr::RecordExpr(record)) = member.value() else {
            continue;
        };
        if let Some((_, setting)) = tree::members(record.member_list())
            .into_iter()
            .find(|(key, _)| tree::name_text(key).as_deref() == Some("policy"))
        {
            out.push((field, setting));
        }
    }
    out
}

/// Whether the record's list `entity` lets in everyone `grant` names: the
/// grant itself, anyone signed in for a field, a role or anyone signed in,
/// or anyone at all.
pub fn admits(entity: &[Grant], grant: &Grant) -> bool {
    entity.contains(grant)
        || entity.contains(&Grant::Public)
        || (entity.contains(&Grant::Signed)
            && matches!(
                grant,
                Grant::Caller { .. } | Grant::Role { .. } | Grant::Signed
            ))
        // A grant that holds only while a condition does lets in no more
        // than the grant itself (chunk F6).
        || match grant {
            Grant::When { grant, .. } => admits(entity, grant),
            _ => false,
        }
}

/// A grant as a list writes it: `owner_id`, `CompanyRole.editor`,
/// `Access.authenticated`.
pub fn written_grant(memberships: &[Membership], grant: &Grant) -> String {
    match grant {
        Grant::Caller { field, .. } => field.clone(),
        Grant::Role {
            membership, role, ..
        } => match memberships.iter().find(|m| m.entity == *membership) {
            Some(held) => format!("{}.{role}", held.roles),
            None => role.clone(),
        },
        Grant::Signed => format!("{}.{}", AccessWord::NAME, AccessWord::Authenticated.name()),
        Grant::Public => format!("{}.{}", AccessWord::NAME, AccessWord::Public.name()),
        Grant::System => format!("{}.{}", AccessWord::NAME, AccessWord::System.name()),
        Grant::When { written, .. } => written.clone(),
        Grant::Through {
            entity,
            effect,
            hop,
        } => match hop {
            Hop::Reference(via) => format!("{entity}.{}({via})", effect.word()),
            Hop::Link {
                entity: link, this, ..
            } => {
                format!("{entity}.{}({link}.{this})", effect.word())
            }
        },
    }
}

/// The field `field`'s own `policy:` (area 9, "Field restrictions"), read
/// and resolved against its entity, which it can only narrow.
#[allow(clippy::too_many_arguments)]
fn field_policy(
    db: &dyn Db,
    project: Project,
    lookup: &Lookup<'_>,
    entity: &EntityModel,
    memberships: &[Membership],
    policy: &EntityPolicy,
    path: &str,
    field: &str,
    member: &ast::Member,
    problems: &mut Vec<Diagnostic>,
    dependent: &mut Vec<(Effect, Grant, Span)>,
) -> Option<FieldPolicy> {
    let mut out = FieldPolicy {
        field: field.to_string(),
        server_only: false,
        lists: BTreeMap::new(),
    };
    let shape = "A field's `policy:` narrows its record's grants in the same shape, `{ read: [...] update: [...] }`, or says `FieldAccess.server_only` for a field no client may read or write.";
    if let Some(value) = member.value() {
        let at = node_span(path, value.syntax());
        let written = tree::written(value.syntax());
        match pair(&value) {
            Some((host, word)) if host == FieldAccess::NAME => {
                if FieldAccess::from_name(&word) == Some(FieldAccess::ServerOnly) {
                    out.server_only = true;
                    return Some(out);
                }
                problems.push(binding(
                    at,
                    format!("`{written}` isn't one of `FieldAccess`'s values"),
                    "not a `FieldAccess` value",
                    shape,
                    "Use `FieldAccess.server_only`",
                ));
            }
            _ => problems.push(binding(
                at,
                format!(
                    "`{entity}.{field}`'s `policy:` isn't a list of grants",
                    entity = entity.name
                ),
                "not grants",
                shape,
                "Write `policy: { read: [...] }`, or `policy: FieldAccess.server_only`",
            )),
        }
        return None;
    }
    let mut seen: BTreeMap<String, Span> = BTreeMap::new();
    for item in member.block().iter().flat_map(|list| list.member_items()) {
        let MemberItem::Member(line) = item else {
            if let MemberItem::Elision(_) = item {
                continue;
            }
            problems.push(field_effect_unknown(
                path,
                item.syntax(),
                &tree::written(item.syntax()),
            ));
            continue;
        };
        let Some(key) = line.member_key() else {
            continue;
        };
        let word = tree::written(key.syntax());
        let span = node_span(path, key.syntax());
        let Some(effect) =
            Effect::from_word(&word).filter(|effect| FieldPolicy::EFFECTS.contains(effect))
        else {
            problems.push(field_effect_unknown(path, key.syntax(), &word));
            continue;
        };
        if let Some(first) = seen.get(&word) {
            problems.push(
                Diagnostic::new(&rule::POLICY_EFFECT_DUPLICATE, format!("`{word}:` is given twice"))
                    .at(span, "given again")
                    .also(first.clone(), "first given here")
                    .reason(format!("`{}.{field}`'s policy gives each list once, so \"who may {word} it?\" is always one line.", entity.name))
                    .next(format!("Merge the two `{word}:` lists into one")),
            );
            continue;
        }
        seen.insert(word.clone(), span.clone());
        let Some(items) = entries(line.value().as_ref()) else {
            problems.push(binding(
                line.value()
                    .map_or(span.clone(), |v| node_span(path, v.syntax())),
                format!("`{word}:` isn't given a list"),
                "not a list",
                "Each grant lists who may do it, in `[ ]`: `read: [Access.authenticated]`.",
                "Write the list in `[ ]`",
            ));
            continue;
        };
        let record = policy.grants(effect);
        let mut list = GrantList::default();
        for expr in items {
            let text = entry_text(&expr);
            let at = node_span(path, expr.syntax());
            if list.written.contains(&text) {
                problems.push(subject_duplicate(at, &text));
                continue;
            }
            list.written.push(text.clone());
            match resolve_who(
                db,
                project,
                lookup,
                entity,
                memberships,
                &expr,
                &text,
                &at,
                effect,
            ) {
                Ok(grant) if !admits(record, &grant) => {
                    problems.push(widens(entity, field, effect, &text, at, policy));
                }
                Ok(grant) => {
                    if grant.record_dependent() {
                        dependent.push((effect, grant.clone(), at.clone()));
                    }
                    if !list.grants.contains(&grant) {
                        list.grants.push(grant);
                    }
                }
                Err(problem) => problems.push(problem),
            }
        }
        out.lists.insert(effect, list);
    }
    Some(out)
}

/// `policy.field_widens_entity`: a field's list naming `who`, whom its
/// record's list for `effect` doesn't let in.
fn widens(
    entity: &EntityModel,
    field: &str,
    effect: Effect,
    who: &str,
    at: Span,
    policy: &EntityPolicy,
) -> Diagnostic {
    let word = effect.word();
    let names = match policy.lists.get(&effect) {
        Some(list) if !list.written.is_empty() => format!(
            "which names {}",
            crate::and_list(
                &list
                    .written
                    .iter()
                    .map(|w| format!("`{w}`"))
                    .collect::<Vec<_>>()
            )
        ),
        _ => "which grants nobody".to_string(),
    };
    Diagnostic::new(
        &rule::POLICY_FIELD_WIDENS_ENTITY,
        format!(
            "`{}.{field}` lets `{who}` {word} it, which `{}` doesn't",
            entity.name, entity.name
        ),
    )
    .at(at, format!("not in `{}`'s `{word}:`", entity.name))
    .reason(format!(
        "A field's `policy:` only takes away from its record's grants: it narrows who may {word} the field, and never lets in anyone `{}`'s `{word}:` doesn't, {names}.",
        entity.name
    ))
    .next(format!("Remove `{who}` from `{field}`'s `{word}:`"))
}

fn field_effect_unknown(path: &str, node: &jadpo_syntax::SyntaxNode, word: &str) -> Diagnostic {
    let span = node_span(path, node);
    let known = ["create", "read", "update"];
    let near = (word != "delete").then(|| nearest(word, known)).flatten();
    let reason = if word == "delete" {
        "A field is deleted with its record, so its `policy:` narrows who may `create`, `read` and `update` it, and the record's `delete:` decides the rest.".to_string()
    } else {
        match near {
            Some(near) => format!("A field's `policy:` narrows who may `create`, `read` and `update` it, or says `FieldAccess.server_only`. Did you mean `{near}`?"),
            None => "A field's `policy:` narrows who may `create`, `read` and `update` it, or says `FieldAccess.server_only`; the tenant and the rest are the record's.".to_string(),
        }
    };
    let problem = Diagnostic::new(
        &rule::POLICY_EFFECT_UNKNOWN,
        format!("`{word}` isn't something a field's policy narrows"),
    )
    .at(span.clone(), "not a field's grant")
    .reason(reason);
    match near {
        Some(near) => problem.next(format!("Use `{near}`")).edit(span, near),
        None => problem.next(format!("Remove `{word}`")),
    }
}

/// Every entity's policy, resolved: what the plan compiles and the report
/// shows.
#[salsa::tracked(returns(ref))]
pub fn access(db: &dyn Db, project: Project) -> Arc<Access> {
    let mut entities = BTreeMap::new();
    for name in crate::data::entity_names(db, project) {
        if let Some(read) = policy_read(db, project, Name::new(db, name.clone())) {
            entities.insert(name.clone(), (*read.model).clone());
        }
    }
    Arc::new(Access {
        root: root_read(db, project).model.clone(),
        memberships: (**memberships(db, project)).clone(),
        invitations: (**invitations::invitations(db, project)).clone(),
        entities,
        narrows: crate::identity::identity(db, project).narrows(),
    })
}

/// The entity called `name`'s policy, resolved, without positions: what
/// every check that proves against one entity's grants reads, so a comment
/// or another entity's policy never reaches it (chunk 4.11).
#[salsa::tracked(returns(ref))]
pub fn entity_policy<'db>(
    db: &'db dyn Db,
    project: Project,
    name: Name<'db>,
) -> Option<Arc<EntityPolicy>> {
    policy_read(db, project, name)
        .as_ref()
        .map(|read| Arc::clone(&read.model))
}

/// The tenancy reference the unique rules of the entity called `name`
/// hold within (area 9, "A unique rule holds within its tenant"): the
/// compiler adds it to each rule's key. `None` for an entity every tenant
/// shares, for the tenant itself and when there is no tenant, whose rules
/// each keep one key.
pub fn unique_within(db: &dyn Db, project: Project, name: &str) -> Option<String> {
    entity_policy(db, project, Name::new(db, name.to_string()))
        .as_ref()?
        .tenancy
        .as_ref()
        .filter(|tenancy| tenancy.via != "id")
        .map(|tenancy| tenancy.via.clone())
}

/// Root `policy { }`, resolved, without positions.
#[salsa::tracked(returns(ref))]
pub fn root_policy(db: &dyn Db, project: Project) -> RootPolicy {
    root_read(db, project).model.clone()
}

/// Policy read by name, as [`Access`] holds it whole: each entity's
/// policy is a read of that one entity, so a check depends only on the
/// policies it asks for. Root `policy { }` and the memberships are read
/// whole, being few and read by nearly every proof.
#[derive(Clone, Copy)]
pub struct Policies<'db> {
    db: &'db dyn Db,
    project: Project,
}

impl std::fmt::Debug for Policies<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Policies").finish_non_exhaustive()
    }
}

impl<'db> Policies<'db> {
    pub fn new(db: &'db dyn Db, project: Project) -> Policies<'db> {
        Policies { db, project }
    }

    pub fn entity(&self, name: &str) -> Option<&'db EntityPolicy> {
        entity_policy(self.db, self.project, Name::new(self.db, name.to_string())).as_deref()
    }

    pub fn root(&self) -> &'db RootPolicy {
        root_policy(self.db, self.project)
    }

    pub fn memberships(&self) -> &'db [Membership] {
        memberships(self.db, self.project).as_slice()
    }

    pub fn membership(&self, entity: &str) -> Option<&'db Membership> {
        self.memberships().iter().find(|m| m.entity == entity)
    }

    /// Who `grants` could ever let in, for what a statement may reach:
    /// each grant whatever its `when:` says, and in place of another
    /// record's grant, the list of that record's it names, which holds no
    /// such grant itself (chunk F6). What decides whether background work
    /// or a route anyone may call can ever pass.
    pub fn reaching(&self, grants: &[Grant]) -> Vec<Grant> {
        reaching(grants, |name| self.entity(name))
    }

    /// The records a new record of `link` joins to another's grant: see
    /// [`Access::links`], read by name ([`linked_records`]).
    pub fn links(&self, link: &str) -> Vec<(String, String)> {
        linked_records(self.db, self.project, Name::new(self.db, link.to_string())).clone()
    }

    /// See [`Access::kept_in_tenant`].
    pub fn kept_in_tenant(&self, from: &str, to: &str) -> Option<(&'db Tenancy, &'db Tenancy)> {
        let from = self.entity(from)?.tenancy.as_ref()?;
        let to = self.entity(to)?.tenancy.as_ref()?;
        (to.via != "id").then_some((from, to))
    }
}

/// Whether the action called `name` is listed under root `policy {
/// actions: }`.
pub fn listed(db: &dyn Db, project: Project, name: &str) -> bool {
    root_policy(db, project).action(name).is_some()
}

/// The fields of `entity` only a listed action changes: its own policy's,
/// and its references another entity's grants go through when it is their
/// link entity (chunk F6).
pub fn fixed_fields(db: &dyn Db, project: Project, entity: &str) -> Vec<String> {
    let mut out = entity_policy(db, project, Name::new(db, entity.to_string()))
        .as_ref()
        .map(|model| model.fixed.clone())
        .unwrap_or_default();
    for field in linking_fields(db, project, Name::new(db, entity.to_string())) {
        if !out.contains(field) {
            out.push(field.clone());
        }
    }
    out
}

/// Of [`fixed_fields`], those that decide who may reach a record rather
/// than naming the caller (chunk F6).
pub fn deciding_fields(db: &dyn Db, project: Project, entity: &str) -> Vec<String> {
    let mut out = entity_policy(db, project, Name::new(db, entity.to_string()))
        .as_ref()
        .map(|model| model.decides.clone())
        .unwrap_or_default();
    for field in linking_fields(db, project, Name::new(db, entity.to_string())) {
        if !out.contains(field) {
            out.push(field.clone());
        }
    }
    out
}

/// The references of the link entity `link` that another entity's grants
/// go through (chunk F6): its reference to the record it links and to the
/// record whose grant it passes on.
#[salsa::tracked(returns(ref))]
pub fn linking_fields<'db>(db: &'db dyn Db, project: Project, link: Name<'db>) -> Vec<String> {
    let link = link.text(db);
    let mut out: Vec<String> = Vec::new();
    for policy in access(db, project).entities.values() {
        for grant in policy.every_grant() {
            if let Some((_, _, Hop::Link { entity, this, far })) = grant.through()
                && entity == link
            {
                for field in [this, far] {
                    if !out.contains(field) {
                        out.push(field.clone());
                    }
                }
            }
        }
    }
    out
}

/// [`Access::links`] for the link entity `link`, read by name: it reads
/// every entity's policy, but a check asking it runs again only when its
/// answer changes, not whenever any policy does (chunk F6).
#[salsa::tracked(returns(ref))]
pub fn linked_records<'db>(
    db: &'db dyn Db,
    project: Project,
    link: Name<'db>,
) -> Vec<(String, String)> {
    access(db, project).links(link.text(db))
}

/// One `when:` entry of a policy (chunk F6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrantCondition {
    pub condition: crate::data::queries::Condition,
    /// The condition as written: `sharing == Sharing.household`.
    pub test: String,
    /// Where the entry is written.
    pub at: Span,
}

/// The `when:` entries of the entity called `name`'s policy, with the
/// file the policy is read from: read apart from the rest of the policy,
/// so what checks them runs again only when one of them changes (chunk
/// F6).
#[salsa::tracked(returns(ref))]
pub fn grant_conditions<'db>(
    db: &'db dyn Db,
    project: Project,
    name: Name<'db>,
) -> Option<(String, Vec<GrantCondition>)> {
    let read = policy_read(db, project, name).as_ref()?;
    let conditions = read
        .dependent
        .iter()
        .filter_map(|(_, grant, at)| match grant {
            Grant::When {
                condition, test, ..
            } => Some(GrantCondition {
                condition: condition.clone(),
                test: test.clone(),
                at: at.clone(),
            }),
            _ => None,
        })
        .collect();
    Some((read.path.clone(), conditions))
}

/// Area 9's problems in one file: its entities' memberships and policies,
/// and root `policy { }` when it is written there.
#[salsa::tracked(returns(ref))]
pub fn policy_problems(db: &dyn Db, project: Project, file: File) -> Vec<Diagnostic> {
    let path = file.path(db);
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for item in &item_tree(db, file).items {
        if item.kind != ItemKind::Entity || !seen.insert(item.name.as_str()) {
            continue;
        }
        let name = Name::new(db, item.name.clone());
        if let Some(read) = membership_read(db, project, name)
            && read
                .problems
                .iter()
                .all(|p| p.primary.as_ref().is_none_or(|l| l.span.path == *path))
        {
            out.extend(read.problems.iter().cloned());
        }
        if let Some(read) = invitations::invitation_read(db, project, name)
            && read
                .problems
                .iter()
                .all(|p| p.primary.as_ref().is_none_or(|l| l.span.path == *path))
        {
            out.extend(read.problems.iter().cloned());
        }
        if let Some(read) = policy_read(db, project, name)
            && read.path == *path
        {
            out.extend(read.problems.iter().cloned());
            out.extend(hop_problems(db, project, name).iter().cloned());
        }
    }
    let root = root_read(db, project);
    if root.path.as_deref() == Some(path.as_str()) {
        out.extend(root.problems.iter().cloned());
        out.extend(fabric_lines(db, project, root));
    }
    out
}

/// In an app with a `tenant:`, each line listing an action that pairs,
/// lists, gets or removes the fabric's devices names only callers that
/// depend on no record, since the fabric's devices belong to no tenant
/// (area 9, "Commands to a Matter device"; `policy.matter_devices_tenant`).
fn fabric_lines(db: &dyn Db, project: Project, root: &RootRead) -> Vec<Diagnostic> {
    let Some(tenant) = &root.model.tenant else {
        return Vec::new();
    };
    let memberships = memberships(db, project);
    let mut out = Vec::new();
    for line in &root.model.actions {
        if !reaches_fabric(db, project, &line.action) {
            continue;
        }
        let Some((_, at)) = root.places.iter().find(|(name, _)| *name == line.action) else {
            continue;
        };
        for (who, text) in line.who.iter().zip(&line.written_who) {
            let held = match who {
                ActionWho::Field { entity, .. } => {
                    Some(format!("the caller a `{entity}` points at"))
                }
                ActionWho::Role { membership, .. } => memberships
                    .iter()
                    .find(|m| m.entity == *membership && m.scope.is_some())
                    .map(|m| {
                        format!(
                            "a role held in one `{}`",
                            m.scope_entity.as_deref().unwrap_or(tenant)
                        )
                    }),
                ActionWho::Signed | ActionWho::Public | ActionWho::System => None,
            };
            let Some(held) = held else {
                continue;
            };
            out.push(
                Diagnostic::new(
                    &rule::POLICY_MATTER_DEVICES_TENANT,
                    format!(
                        "`{}` reaches the fabric's devices for `{text}`, which a `{tenant}`'s record decides",
                        line.written
                    ),
                )
                .at(at.clone(), "the fabric belongs to no tenant")
                .reason(format!(
                    "`{}` pairs, lists, gets or removes the devices of a Matter connection's fabric, which every `{tenant}` shares: no device is any one `{tenant}`'s. `{text}` is {held}, which would let a member of one `{tenant}` reach every `{tenant}`'s devices.",
                    line.written
                ))
                .next(format!(
                    "Name `Access.authenticated` or a role held across the whole application for `{}`, and keep which devices are whose in your own records, each with its `Matter.Endpoint`",
                    line.written
                )),
            );
        }
    }
    out
}

/// Whether the action called `action` reaches the fabric's devices itself:
/// `home.devices.pair`, `list`, `get` or `remove` on a Matter connection.
fn reaches_fabric(db: &dyn Db, project: Project, action: &str) -> bool {
    use jadpo_graph::body::{Callee, Expr, Node};
    crate::types::named(db, project, action)
        .into_iter()
        .any(|callable| {
            crate::types::typed_body(db, project, callable)
                .body
                .sites
                .iter()
                .any(|site| {
                    matches!(
                        &site.node,
                        Node::Expr(Expr::Call {
                            callee: Callee::Matter { .. },
                            ..
                        })
                    )
                })
        })
}

/// Whether every policy, membership and root `policy { }` read without a
/// problem: what the route checks and the report need.
#[salsa::tracked(returns(copy))]
pub fn policy_clean(db: &dyn Db, project: Project) -> bool {
    if !root_read(db, project).problems.is_empty() {
        return false;
    }
    crate::data::entity_names(db, project).iter().all(|name| {
        let name = Name::new(db, name.clone());
        membership_read(db, project, name)
            .as_ref()
            .is_none_or(|read| read.problems.is_empty())
            && invitations::invitation_read(db, project, name)
                .as_ref()
                .is_none_or(|read| read.problems.is_empty())
            && policy_read(db, project, name)
                .as_ref()
                .is_none_or(|read| read.problems.is_empty())
            && hop_problems(db, project, name).is_empty()
    })
}

/// What an entity's entries naming another record's grant break, read
/// against that record's policy (chunk F6): a grant goes one hop, so the
/// entity it names may hold no such entry itself (`policy.grant_chained`).
/// Read apart from [`policy_read`], which never reads another entity's
/// policy, so two entities naming each other's grants are each reported
/// rather than read in a circle.
#[salsa::tracked(returns(ref))]
pub fn hop_problems<'db>(db: &'db dyn Db, project: Project, name: Name<'db>) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let Some(read) = policy_read(db, project, name) else {
        return out;
    };
    let entity = name.text(db);
    let memberships = memberships(db, project);
    for (_, grant, at) in &read.dependent {
        let Some((far, effect, _)) = grant.through() else {
            continue;
        };
        let Some(theirs) = entity_policy(db, project, Name::new(db, far.to_string())) else {
            continue;
        };
        let Some(next) = theirs.every_grant().find(|g| g.through().is_some()) else {
            continue;
        };
        let written = written_grant(memberships, grant);
        if far == entity {
            out.push(
                Diagnostic::new(
                    &rule::POLICY_GRANT_CHAINED,
                    format!("`{written}` names `{entity}`'s own grants"),
                )
                .at(at.clone(), "a hop to the same entity")
                .reason(format!(
                    "An entry naming another record's grant goes one hop. Naming `{entity}`'s own grants follows the reference again from the record it reaches, and again from that one, so who may reach a `{entity}` would depend on records any number of steps away."
                ))
                .next(format!(
                    "Name who may {} a `{entity}` directly, such as a user field or a role",
                    effect.word()
                )),
            );
            continue;
        }
        let next_written = written_grant(memberships, next);
        out.push(
            Diagnostic::new(
                &rule::POLICY_GRANT_CHAINED,
                format!("`{written}` goes through `{far}`, whose own grants go through another record"),
            )
            .at(at.clone(), "a second hop")
            .reason(format!(
                "An entry naming another record's grant goes one hop: whoever may {} the `{far}` `{entity}` reaches. `{far}`'s policy names `{next_written}`, a hop of its own, and following both would make who may reach a `{entity}` depend on records two steps away, which a reader of `{entity}`'s policy can't see.",
                effect.word()
            ))
            .next(format!(
                "Name the people `{far}`'s grant names directly in `{entity}`'s policy, or give `{entity}` its own reference to the record `{far}` goes through"
            )),
        );
    }
    out
}
