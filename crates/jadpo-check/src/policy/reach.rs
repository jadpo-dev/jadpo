//! What each route reaches, checked against policy (area 9, "Grants" and
//! "Anyone signed in, or anyone"): policy is always on, so every create,
//! read, update and delete a route reaches needs a grant, an action that
//! reaches no entity needs a line under root `policy { actions: }`, and a
//! route anyone may call (`authentication: RouteAuthentication.none`)
//! reaches only what `Access.public` is granted.
//!
//! Each action and fixture is read by name from what its body does
//! (`types::body_facts`, without positions), as the store rules read it:
//! the entities it reads, creates, updates and deletes in its own body,
//! the actions and queries it calls, and whether it signs a caller in or
//! out. A route's action is checked against its own line under `actions:`
//! for the writes in its own body, and every action it calls against that
//! action's entities, with the same caller. Each route group's file is
//! checked by its own query ([`reach_problems`]), reading the policies of
//! the entities its routes reach by name, so an edit rechecks only the
//! routes that reach what changed (chunk 4.11).

use std::collections::BTreeSet;

use jadpo_db::{Db, File, ItemKind, Project, item_tree};
use jadpo_diag::{Diagnostic, rule};
use jadpo_graph::Kind;
use jadpo_std::http::{PrincipalKind, SessionOp};
use jadpo_std::matter::DevicesOp;
use jadpo_std::write::WriteOp;

use super::{ActionWho, Effect, Grant, LineGate, Policies};
use crate::lookups::{Lookup, Name};
use crate::types::{Fact, body_facts, named};

/// One thing an action, fixture or query does that policy decides.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Act {
    /// An entity's records, by entity name, as its own body acts them.
    Entity(String, Effect),
    /// `Entity.field_upload()`, by entity name: decided by its `create`
    /// or `update` grant (area 16, "Uploading").
    Uploads(String),
    /// An action it calls, by name.
    Calls(String),
    /// A query it calls, by name.
    Queries(String),
    /// `sessions.start`, `.end` or `.issue_token`: signing a caller in or
    /// out, which the application's own checks decide (area 8).
    SignsIn,
    /// `OAuthClient.register`, `.list` or `.revoke` (area 8, "Acting as an
    /// OAuth provider"): keeping the client applications that may ask
    /// people for access, which only an action root `policy { actions: }`
    /// lists may do, whatever else it reaches.
    KeepsClients,
    /// A Matter command or write to an endpoint read from no record, as
    /// written after the connection: `on_off.toggle` (area 9, "Commands to
    /// a Matter device"). No record's `update:` decides it, so only the
    /// action's own line under `actions:` lets anyone send it, wherever the
    /// action is called from and whatever else it reaches.
    Commands(String),
    /// `home.devices.pair`, `list`, `get` or `remove`: the devices of the
    /// fabric are no records of the app's, so only a line under `actions:`
    /// lets anyone reach them, the action's own or that of one calling it.
    Fabric(DevicesOp),
    /// A field its own body always changes, by entity and field name: an
    /// update's `set:`, or a create giving a field that can't be `none`.
    Field(String, String, Effect),
    /// A field its own body changes when the request supplies it (chunk
    /// 10.4b): a field of a patch's `Input`, or one a `when_supplied:`
    /// sets. A create's optional field stays as decided: `none` sets
    /// nothing, so a request that leaves it out is never refused.
    MaySet(String, String, Effect),
}

/// The fields the write sites of `callable`'s body change only when the
/// request supplies them, each as an [`Act::MaySet`] (chunk 10.4b).
fn may_set(db: &dyn Db, project: Project, callable: crate::types::Callable<'_>) -> Vec<Act> {
    use crate::types::TypeView;
    use jadpo_graph::TypeRef;
    use jadpo_graph::body::{Expr, Node};
    let checked = crate::types::typed_body(db, project, callable);
    let body = &checked.body;
    let lookup = Lookup::new(db, project);
    let short = |key: &jadpo_graph::Key| {
        key.name()
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .to_string()
    };
    let mut out = Vec::new();
    for site in &body.sites {
        let Node::Expr(Expr::Write {
            entity,
            op,
            transition: None,
            patch,
            when_supplied,
            ..
        }) = &site.node
        else {
            continue;
        };
        let effect = match op {
            WriteOp::Create => Effect::Create,
            WriteOp::Update => Effect::Update,
            WriteOp::Delete => continue,
        };
        let name = entity.name().to_string();
        if let Some(patch) = patch {
            let mut ty = &body.site(*patch).ty;
            while let TypeRef::Nullable(inner) = ty {
                ty = inner;
            }
            if let TypeRef::Node(key) = ty
                && let Some(fields) = lookup.fields(key.name())
            {
                for field in fields.iter() {
                    out.push(Act::MaySet(name.clone(), field.name.clone(), effect));
                }
            }
        }
        for (_, sets) in when_supplied {
            for (key, _) in sets {
                out.push(Act::MaySet(name.clone(), short(key), effect));
            }
        }
    }
    out
}

/// What the action or fixture called `name` acts, read from what its body
/// does: every declaration of that name's, together.
#[salsa::tracked(returns(ref))]
pub fn acts_of<'db>(db: &'db dyn Db, project: Project, name: Name<'db>) -> BTreeSet<Act> {
    let entities = crate::data::Entities::new(db, project);
    let mut found = BTreeSet::new();
    for callable in named(db, project, name.text(db)) {
        let facts = body_facts(db, project, callable);
        if facts.key_of(&[Kind::Action, Kind::Fixture]).is_none() {
            continue;
        }
        found.extend(may_set(db, project, callable));
        for fact in &facts.facts {
            let act = match fact {
                Fact::Writes(write) => {
                    let effect = match write.op {
                        WriteOp::Create => Effect::Create,
                        WriteOp::Update => Effect::Update,
                        WriteOp::Delete => Effect::Delete,
                    };
                    let name = &write.entity;
                    if write.transition.is_none() && effect != Effect::Delete {
                        for field in &write.set {
                            let always = effect == Effect::Update
                                || entities.get(name).is_some_and(|model| {
                                    model.fields.iter().any(|f| f.name == *field && !f.nullable)
                                });
                            if always {
                                found.insert(Act::Field(name.clone(), field.clone(), effect));
                            }
                        }
                    }
                    // Bringing back a record its `delete` may have hidden
                    // needs `delete` too (area 9, "Transitions and
                    // deletes").
                    if let Some(transition) = &write.transition
                        && let Some((_, short)) = transition.name().rsplit_once('.')
                        && entities
                            .get(name)
                            .and_then(|model| model.lifecycle.as_ref())
                            .is_some_and(|lifecycle| lifecycle.restores_deleted(short))
                    {
                        found.insert(Act::Entity(name.clone(), Effect::Delete));
                    }
                    Act::Entity(name.clone(), effect)
                }
                Fact::Action(callee) => Act::Calls(callee.name().to_string()),
                Fact::Gets(entity) => Act::Entity(entity.clone(), Effect::Read),
                Fact::Uploads(entity, _) => Act::Uploads(entity.clone()),
                Fact::Queries(query) => Act::Queries(query.clone()),
                // A command to a record's endpoint updates the record
                // (area 9, "Commands to a Matter device"; chunk MT5).
                Fact::Commands(Some(entity), _) => Act::Entity(entity.clone(), Effect::Update),
                Fact::Commands(None, call) => Act::Commands(call.clone()),
                Fact::Fabric(op) => Act::Fabric(*op),
                // An outgoing webhook's address is its record's: listing
                // them reads the record, registering or removing one
                // changes it (area 16; chunk C1b).
                Fact::Webhooks(entity, op) => {
                    let effect = if op.reads_only() {
                        Effect::Read
                    } else {
                        Effect::Update
                    };
                    Act::Entity(entity.clone(), effect)
                }
                Fact::Session(op) => {
                    let identity = crate::identity::identity(db, project);
                    let user = identity
                        .variant(PrincipalKind::User)
                        .map(|v| v.entity.clone());
                    let service = identity
                        .variant(PrincipalKind::Service)
                        .map(|v| v.entity.clone());
                    // A client tied to a service gets that service's
                    // tokens, so registering one also changes the service,
                    // as issuing it a key does (area 8, "Client
                    // credentials").
                    if *op == SessionOp::RegisterServiceClient
                        && let Some(service) = &service
                    {
                        found.insert(Act::Entity(service.clone(), Effect::Update));
                    }
                    match session_act(*op, user.as_deref(), service.as_deref()) {
                        Some(act) => act,
                        None => continue,
                    }
                }
                // A batch's run works as the system, after the action
                // commits (area 12), so nothing it does is the caller's.
                Fact::Fixture(_)
                | Fact::Function(_)
                | Fact::Emits(_)
                | Fact::Sends(_)
                | Fact::Batch(_)
                | Fact::Runs(_)
                // A later run is the system's, checked where it is asked
                // for (chunk SC1).
                | Fact::Later(_)
                // A lookup is behind the action's own line, never the
                // entity's `read:` (chunk 10.13b), which
                // `policy.lookup_unchecked` holds it to.
                | Fact::LooksUp(_)
                // Redeeming is behind the invitation's token, never the
                // entity's `delete:` (chunk F3).
                | Fact::Redeems(_) => continue,
            };
            found.insert(act);
        }
    }
    found
}

/// What the action called `name` acts.
pub(super) fn acts<'db>(db: &'db dyn Db, project: Project, name: &str) -> &'db BTreeSet<Act> {
    acts_of(db, project, Name::new(db, name.to_string()))
}

/// What a session or key operation acts (area 9, question 8): listing a
/// user's tokens or a service's keys reads its record, revoking one or
/// issuing a key changes it, and starting, ending and issuing a token
/// sign a caller in or out.
pub fn session_act(op: SessionOp, user: Option<&str>, service: Option<&str>) -> Option<Act> {
    Some(match op {
        // Magic links' operations ask for and use a sign-in, which the
        // runtime's own checks decide (area 8, "Writing the routes
        // yourself").
        SessionOp::Start
        | SessionOp::End
        | SessionOp::IssueToken
        | SessionOp::MagicLinkRequest
        | SessionOp::MagicLinkRedeem
        | SessionOp::MagicLinkRedeemCode
        // A data request is the runtime's own record.
        | SessionOp::PrivacyRequest
        | SessionOp::PrivacyConfirm
        | SessionOp::PrivacyCancel
        | SessionOp::PrivacyDownload
        | SessionOp::PrivacyCreateRequest
        // `test_passkeys` signs in and confirms through the generated
        // routes, from a test only.
        | SessionOp::TestPasskeyRegister
        | SessionOp::TestPasskeySignIn
        | SessionOp::TestPasskeyConfirm
        | SessionOp::TestProviderSignIn
        // A consent page's operations decide a client's request, which the
        // runtime's own checks of the request and the person decide (area
        // 8, "Acting as an OAuth provider").
        | SessionOp::OAuthRequest
        | SessionOp::OAuthApprove
        | SessionOp::OAuthDeny => Act::SignsIn,
        // A client is no record's: the action that keeps clients is let in
        // by its own line under `actions:` alone.
        SessionOp::RegisterClient
        | SessionOp::Clients
        | SessionOp::RevokeClient
        | SessionOp::RegisterServiceClient => Act::KeepsClients,
        SessionOp::Tokens | SessionOp::BrowserSessions => {
            Act::Entity(user?.to_string(), Effect::Read)
        }
        SessionOp::RevokeToken | SessionOp::RevokeBrowserSession => {
            Act::Entity(user?.to_string(), Effect::Update)
        }
        SessionOp::Keys => Act::Entity(service?.to_string(), Effect::Read),
        SessionOp::IssueKey | SessionOp::RevokeKey => {
            Act::Entity(service?.to_string(), Effect::Update)
        }
        // A webhooks entity's, which [`Fact::Webhooks`] names.
        SessionOp::RegisterWebhook | SessionOp::Webhooks | SessionOp::RemoveWebhook => {
            return None;
        }
    })
}

/// The entities whose records register addresses for outgoing webhooks
/// (area 16; chunks C1b and C1c): each with a `webhooks:` section, read
/// cleanly or not, in name order.
pub fn webhooks_entities(db: &dyn Db, project: Project) -> Vec<String> {
    let mut out: Vec<String> = crate::data::data_model(db, project)
        .entities
        .iter()
        .filter(|entity| entity.webhooks)
        .map(|entity| entity.name.clone())
        .collect();
    out.sort();
    out
}

/// The entities whose records the action called `action` creates, changes
/// or deletes in its own body, by name.
pub fn own_writes(db: &dyn Db, project: Project, action: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for act in acts(db, project, action) {
        if let Act::Entity(entity, Effect::Create | Effect::Update | Effect::Delete) = act
            && !out.contains(entity)
        {
            out.push(entity.clone());
        }
    }
    out
}

/// Whether the action called `action` creates, changes or deletes records,
/// in its own body or through an action it calls.
pub fn writes(db: &dyn Db, project: Project, action: &str) -> bool {
    calls_from(db, project, action)
        .iter()
        .any(|called| !own_writes(db, project, called).is_empty())
}

/// Who the line under `actions:` for the action called `action` lets call
/// it as it starts, when it is listed (area 9, "Actions").
///
/// An action that does something no record decides ([`Unrecorded`]) is
/// checked as it starts whatever its line names (area 9, "Lines that
/// depend on a record"): a write of its own would refuse a caller only
/// after the command went out.
pub fn line_gate(db: &dyn Db, project: Project, action: &str) -> Option<LineGate> {
    let policies = Policies::new(db, project);
    let line = policies.root().action(action)?;
    let entities = crate::data::Entities::new(db, project);
    let names = if unrecorded(db, project, policies.root(), action).is_some() {
        Vec::new()
    } else {
        own_writes(db, project, action)
    };
    let writes: Vec<&crate::data::EntityModel> =
        names.iter().filter_map(|name| entities.get(name)).collect();
    Some(line.gate(&writes, policies.memberships()))
}

/// Something an action does with a Matter device that no record of the
/// app's decides, so only a line under `actions:` lets anyone do it (area
/// 9, "Commands to a Matter device").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unrecorded {
    /// The action whose body does it.
    pub action: String,
    /// The call as written: `home.on_off.toggle`, `home.devices.list`.
    pub call: String,
    /// Whether it is a command or write to an endpoint, rather than a call
    /// on the fabric's devices.
    pub command: bool,
}

impl Unrecorded {
    /// What `action` does itself: a command before the fabric's devices.
    fn of(db: &dyn Db, project: Project, action: &str) -> Option<Unrecorded> {
        let (call, command) = acts(db, project, action).iter().find_map(|act| match act {
            Act::Commands(call) => Some((call.clone(), true)),
            Act::Fabric(op) => Some((format!("devices.{}", op.name()), false)),
            _ => None,
        })?;
        let connections = crate::data::connections(db, project);
        let connection = connections
            .declared
            .iter()
            .find(|(_, kind)| *kind == crate::data::ConnectionKind::Matter)
            .map_or("Matter", |(name, _)| name.as_str());
        Some(Unrecorded {
            action: action.to_string(),
            call: format!("{connection}.{call}"),
            command,
        })
    }

    /// What it does, for a sentence: "sends `home.on_off.toggle` to an
    /// endpoint read from no record".
    pub(crate) fn doing(&self) -> String {
        if self.command {
            format!("sends `{}` to an endpoint read from no record", self.call)
        } else {
            format!("runs `{}`", self.call)
        }
    }
}

/// The action called `action` and every action it calls with no line under
/// `actions:` between them: what its own line, when it has one, lets its
/// callers do where a line is needed.
fn under_line(
    db: &dyn Db,
    project: Project,
    root: &super::RootPolicy,
    action: &str,
) -> Vec<String> {
    let mut out = vec![action.to_string()];
    let mut at = 0;
    while let Some(current) = out.get(at).cloned() {
        for act in acts(db, project, &current) {
            if let Act::Calls(callee) = act
                && root.action(callee).is_none()
                && !out.contains(callee)
            {
                out.push(callee.clone());
            }
        }
        at += 1;
    }
    out
}

/// The first thing the action called `action` does, itself or through the
/// actions it calls that have no line of their own, that no record decides.
pub(super) fn unrecorded(
    db: &dyn Db,
    project: Project,
    root: &super::RootPolicy,
    action: &str,
) -> Option<Unrecorded> {
    under_line(db, project, root, action)
        .iter()
        .find_map(|current| Unrecorded::of(db, project, current))
}

/// Whether the action called `action` reaches the devices of a Matter
/// connection's fabric, itself or through the actions it calls that have no
/// line of their own.
pub(super) fn reaches_fabric(
    db: &dyn Db,
    project: Project,
    root: &super::RootPolicy,
    action: &str,
) -> bool {
    under_line(db, project, root, action).iter().any(|current| {
        acts(db, project, current)
            .iter()
            .any(|act| matches!(act, Act::Fabric(_)))
    })
}

/// The first thing running the action called `run` does that only a line
/// under `actions:` lets anyone do, and none does: a command to an endpoint
/// read from no record, by an action without a line of its own, or a call
/// on the fabric's devices with no line on the way to it.
fn unlined(db: &dyn Db, project: Project, run: &str) -> Option<Unrecorded> {
    let policies = Policies::new(db, project);
    let root = policies.root();
    calls_from(db, project, run)
        .iter()
        .filter(|action| root.action(action).is_none())
        .filter_map(|action| Unrecorded::of(db, project, action))
        .find(|found| found.command)
        .or_else(|| {
            root.action(run)
                .is_none()
                .then(|| unrecorded(db, project, root, run))
                .flatten()
        })
}

/// What the query called `name` reads: its entity and every included one.
pub fn query_reads(db: &dyn Db, project: Project, name: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(query) =
        crate::data::queries::query_model(db, project, Name::new(db, name.to_string())).as_ref()
    {
        out.push(query.entity.clone());
        let mut stack: Vec<&crate::data::queries::Include> = query.includes.iter().collect();
        while let Some(include) = stack.pop() {
            if !out.contains(&include.entity) {
                out.push(include.entity.clone());
            }
            stack.extend(include.includes.iter());
        }
    }
    out
}

/// One effect a route reaches, with the grants that decide it.
pub(super) struct Reached {
    entity: String,
    effect: Effect,
    pub(super) grants: Vec<Grant>,
    /// Who `grants` could ever let in: each whatever its `when:` says, and
    /// another record's grant as that record's list (chunk F6).
    pub(super) lets: Vec<Grant>,
    /// Whether the entity's records belong to a tenant.
    pub(super) tenant: bool,
    /// For a field whose own `policy:` narrows the record's: its name.
    field: Option<String>,
    /// Whether the field is changed only when the request supplies it
    /// ([`Act::MaySet`]).
    pub(super) may: bool,
    /// The line under `actions:` whose grants these are, as written, when
    /// a listed action's own body writes the record.
    line: Option<String>,
    /// The action whose body does this; `None` for what a query reads.
    by: Option<String>,
}

/// The action called `run` and every action it calls, itself or through
/// another, each once, `run` first.
pub(super) fn calls_from(db: &dyn Db, project: Project, run: &str) -> Vec<String> {
    let mut out = vec![run.to_string()];
    let mut at = 0;
    while let Some(current) = out.get(at).cloned() {
        for act in acts(db, project, &current) {
            if let Act::Calls(callee) = act
                && !out.contains(callee)
            {
                out.push(callee.clone());
            }
        }
        at += 1;
    }
    out
}

/// Everything the route running `action` (or the query `query`) reaches,
/// with the grants deciding each; and whether it reaches any entity or
/// signs anyone in.
pub(super) fn reached(
    db: &dyn Db,
    project: Project,
    access: &Policies<'_>,
    run: &str,
    query: bool,
) -> (Vec<Reached>, bool) {
    let entities = crate::data::Entities::new(db, project);
    let mut out: Vec<Reached> = Vec::new();
    let mut any = false;
    // Each effect once for each list of grants that decides it: an
    // entity's own, and each listed action's line its body writes under.
    let push = |entity: &str,
                effect: Effect,
                grants: Vec<Grant>,
                line: Option<String>,
                by: Option<&str>,
                out: &mut Vec<Reached>| {
        if out.iter().any(|r| {
            r.field.is_none() && r.entity == entity && r.effect == effect && r.grants == grants
        }) {
            return;
        }
        let tenant = access
            .entity(entity)
            .is_some_and(|policy| policy.tenancy.is_some());
        let lets = access.reaching(&grants);
        out.push(Reached {
            entity: entity.to_string(),
            effect,
            grants,
            lets,
            tenant,
            field: None,
            may: false,
            line,
            by: by.map(str::to_string),
        });
    };
    let own = |entity: &str, effect: Effect| -> Vec<Grant> {
        access
            .entity(entity)
            .map(|policy| policy.grants(effect).to_vec())
            .unwrap_or_default()
    };
    if query {
        for entity in query_reads(db, project, run) {
            any = true;
            push(
                &entity,
                Effect::Read,
                own(&entity, Effect::Read),
                None,
                None,
                &mut out,
            );
        }
        return (out, any);
    }
    // Each action's own body writes under its own line when it is listed,
    // wherever it is called from, as the plan builds its statements
    // (chunk 6.6b); its reads, and what it calls, keep their own grants.
    for current in calls_from(db, project, run) {
        let listed = access.root().action(&current);
        for act in acts(db, project, &current) {
            match act {
                Act::Entity(entity, effect) => {
                    any = true;
                    let (grants, line) = match (listed, effect) {
                        (Some(line), Effect::Create | Effect::Update | Effect::Delete) => (
                            match entities.get(entity) {
                                Some(model) => line.on(model, access.memberships()),
                                None => Vec::new(),
                            },
                            Some(line.written.clone()),
                        ),
                        _ => (own(entity, *effect), None),
                    };
                    push(entity, *effect, grants, line, Some(&current), &mut out);
                    // A new link record needs `update` on the record it
                    // links, whoever's line it is written under (chunk F6).
                    if *effect == Effect::Create {
                        for (linked, _) in access.links(entity) {
                            let grants = own(&linked, Effect::Update);
                            push(
                                &linked,
                                Effect::Update,
                                grants,
                                None,
                                Some(&current),
                                &mut out,
                            );
                        }
                    }
                }
                // A slot's asker needs either grant, as one list.
                Act::Uploads(entity) => {
                    any = true;
                    let mut grants = own(entity, Effect::Create);
                    for grant in own(entity, Effect::Update) {
                        if !grants.contains(&grant) {
                            grants.push(grant);
                        }
                    }
                    push(
                        entity,
                        Effect::Create,
                        grants,
                        None,
                        Some(&current),
                        &mut out,
                    );
                }
                Act::Calls(_) => {}
                Act::Queries(query) => {
                    for entity in query_reads(db, project, query) {
                        any = true;
                        push(
                            &entity,
                            Effect::Read,
                            own(&entity, Effect::Read),
                            None,
                            Some(&current),
                            &mut out,
                        );
                    }
                }
                Act::SignsIn => any = true,
                Act::KeepsClients | Act::Commands(_) | Act::Fabric(_) => {}
                Act::Field(entity, field, effect) | Act::MaySet(entity, field, effect) => {
                    let may = matches!(act, Act::MaySet(..));
                    let narrowed = access
                        .entity(entity)
                        .and_then(|policy| policy.field_grants(field, *effect));
                    if let Some(grants) = narrowed {
                        let known = out
                            .iter()
                            .position(|r| r.field.as_deref() == Some(field) && r.entity == *entity);
                        match known {
                            // A field always set says more than one that may be.
                            Some(at) if out[at].may && !may => out[at].may = false,
                            Some(_) => {}
                            None => out.push(Reached {
                                entity: entity.clone(),
                                effect: *effect,
                                grants: grants.to_vec(),
                                lets: access.reaching(grants),
                                tenant: false,
                                field: Some(field.clone()),
                                may,
                                line: None,
                                by: Some(current.clone()),
                            }),
                        }
                    }
                }
            }
        }
    }
    (out, any)
}

/// Whether `grant`, on a record of `on`, lets `who` in, for a page that
/// follows a record of `entity`. What depends on another record can't be
/// told from here, so it counts as letting them in: the page's own checks
/// only refuse what is always refused.
fn meets(grant: &Grant, on: &str, entity: &str, who: &ActionWho) -> bool {
    match grant.unconditional() {
        Grant::Signed | Grant::Public | Grant::Through { .. } | Grant::When { .. } => true,
        Grant::System => false,
        Grant::Caller { field, .. } => {
            on != entity || matches!(who, ActionWho::Field { field: held, .. } if held == field)
        }
        Grant::Role {
            membership, role, ..
        } => {
            matches!(who, ActionWho::Role { membership: held, role: named }
                if held == membership && named == role)
        }
    }
}

/// Whether one entry of an `actions:` line lets `who` in.
fn entry_meets(entry: &ActionWho, entity: &str, who: &ActionWho) -> bool {
    match entry {
        ActionWho::Signed | ActionWho::Public => true,
        ActionWho::System => false,
        ActionWho::Field { entity: on, .. } => on != entity || entry == who,
        ActionWho::Role { .. } => entry == who,
    }
}

/// Each person, by a field of `entity` or by a role, that policy names for
/// what the action called `run` does: its own line's where it is listed,
/// and otherwise the grants of what it writes.
pub(crate) fn named_for(db: &dyn Db, project: Project, run: &str, entity: &str) -> Vec<ActionWho> {
    let access = Policies::new(db, project);
    let mut out: Vec<ActionWho> = Vec::new();
    if let Some(line) = access.root().action(run) {
        out.extend(line.who.iter().cloned());
    } else {
        let (reached, _) = reached(db, project, &access, run, false);
        for reach in reached.iter().filter(|reach| reach.effect != Effect::Read) {
            for grant in &reach.grants {
                out.extend(match grant.unconditional() {
                    Grant::Caller { field, kind } => Some(ActionWho::Field {
                        entity: reach.entity.clone(),
                        field: field.clone(),
                        kind: *kind,
                    }),
                    Grant::Role {
                        membership, role, ..
                    } => Some(ActionWho::Role {
                        membership: membership.clone(),
                        role: role.clone(),
                    }),
                    _ => None,
                });
            }
        }
    }
    let mut seen: Vec<ActionWho> = Vec::new();
    for who in out {
        let named = match &who {
            ActionWho::Field { entity: on, .. } => on == entity,
            ActionWho::Role { .. } => true,
            _ => false,
        };
        if named && !seen.contains(&who) {
            seen.push(who);
        }
    }
    seen
}

/// Whether the action, or with `true` the query, called `run` lets `who`
/// in on a page that follows a record of `entity` (area 22, "Who sees
/// what"): its own line where it is listed, and otherwise the grants of
/// what it writes, or of the record it reads.
pub(crate) fn admits(
    db: &dyn Db,
    project: Project,
    (run, query): (&str, bool),
    entity: &str,
    who: &ActionWho,
) -> bool {
    let access = Policies::new(db, project);
    let line = if query {
        access.root().query(run)
    } else {
        access.root().action(run)
    };
    if line.is_some_and(|line| !line.who.iter().any(|entry| entry_meets(entry, entity, who))) {
        return false;
    }
    let (reached, _) = reached(db, project, &access, run, query);
    reached
        .iter()
        // A read is filtered, so only the page's own record has to be
        // readable; a list nobody is on is policy's own error.
        .filter(|r| r.field.is_none() && r.line.is_none() && !r.grants.is_empty())
        .filter(|r| r.effect != Effect::Read || query && r.entity == entity)
        .all(|r| {
            r.grants
                .iter()
                .any(|grant| meets(grant, &r.entity, entity, who))
        })
}

/// Who policy lets read a record of `entity` through the query `run`: each
/// by the field or role that lets them, and whether anyone else may.
pub(crate) fn readers(
    db: &dyn Db,
    project: Project,
    run: Option<&crate::routes::Run>,
    entity: &str,
) -> (Vec<ActionWho>, bool) {
    let access = Policies::new(db, project);
    let line = run
        .filter(|run| run.query)
        .and_then(|run| access.root().query(&run.name));
    let mut out: Vec<ActionWho> = Vec::new();
    let mut open = false;
    let grants = access
        .entity(entity)
        .map(|policy| policy.grants(Effect::Read))
        .unwrap_or_default();
    for grant in grants {
        let who = match grant.unconditional() {
            Grant::Caller { field, kind } => ActionWho::Field {
                entity: entity.to_string(),
                field: field.clone(),
                kind: *kind,
            },
            Grant::Role {
                membership, role, ..
            } => ActionWho::Role {
                membership: membership.clone(),
                role: role.clone(),
            },
            Grant::System => continue,
            Grant::Signed | Grant::Public | Grant::Through { .. } | Grant::When { .. } => {
                open = true;
                continue;
            }
        };
        if line.is_none_or(|line| {
            line.who
                .iter()
                .any(|entry| entry_meets(entry, entity, &who))
        }) && !out.contains(&who)
        {
            out.push(who);
        }
    }
    (out, open)
}

/// What a route that lists a user's tokens or a service's keys itself
/// (`sessions.tokens`, `Service.keys`; area 8) reaches: a read of the
/// holder's record, the grant its listing is limited by (area 9, question
/// 8).
fn generated_reach(
    db: &dyn Db,
    project: Project,
    access: &Policies<'_>,
    op: SessionOp,
) -> (Vec<Reached>, bool) {
    let identity = crate::identity::identity(db, project);
    let user = identity
        .variant(PrincipalKind::User)
        .map(|v| v.entity.clone());
    let service = identity
        .variant(PrincipalKind::Service)
        .map(|v| v.entity.clone());
    let Some(Act::Entity(entity, effect)) = session_act(op, user.as_deref(), service.as_deref())
    else {
        return (Vec::new(), true);
    };
    let tenant = access
        .entity(&entity)
        .is_some_and(|policy| policy.tenancy.is_some());
    let grants = access
        .entity(&entity)
        .map(|policy| policy.grants(effect).to_vec())
        .unwrap_or_default();
    (
        vec![Reached {
            entity,
            effect,
            lets: access.reaching(&grants),
            grants,
            tenant,
            field: None,
            may: false,
            line: None,
            by: None,
        }],
        true,
    )
}

/// What `effect` does to an entity, for a headline: "creates a `Note`".
pub(crate) fn doing(effect: Effect, entity: &str) -> String {
    match effect {
        Effect::Create => format!("creates a `{entity}`"),
        Effect::Read => format!("reads `{entity}` records"),
        Effect::Update => format!("changes `{entity}` records"),
        Effect::Delete => format!("deletes `{entity}` records"),
    }
}

/// The policy problems of the routes `file` declares: one per route at
/// most, at the first thing it reaches that it may never do.
#[salsa::tracked(returns(ref))]
pub fn reach_problems(db: &dyn Db, project: Project, file: File) -> Vec<Diagnostic> {
    // Policy checks what the routes reach once the routes and the policy
    // read cleanly: a route table with problems is reported first.
    if !item_tree(db, file)
        .items
        .iter()
        .any(|item| item.kind == ItemKind::Routes)
        || !super::policy_clean(db, project)
        || !crate::routes::routes_clean(db, project)
    {
        return Vec::new();
    }
    let path = file.path(db);
    let access = &Policies::new(db, project);
    let lookup = Lookup::new(db, project);
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for item in &item_tree(db, file).items {
        if item.kind != ItemKind::Routes || !seen.insert(item.name.as_str()) {
            continue;
        }
        let Some(read) = crate::routes::group_read(db, project, Name::new(db, item.name.clone()))
        else {
            continue;
        };
        if read.path != *path {
            continue;
        }
        let Some(model) = &read.model else { continue };
        // Each route, then, for one that waits for its work, the query it
        // answers with (chunk 6.3), and a socket's `opened:` and `closed:`
        // (area 7, "WebSockets"), each checked as a route running it would
        // be.
        let answers: Vec<crate::routes::RouteModel> = model
            .routes
            .iter()
            .flat_map(|route| {
                let settle = route.settle.as_ref().map(|settle| settle.answer.clone());
                [settle, route.opened.clone(), route.closed.clone()]
                    .into_iter()
                    .flatten()
                    .map(|run| crate::routes::RouteModel {
                        run: Some(run),
                        opened: None,
                        closed: None,
                        subscribe: None,
                        settle: None,
                        ..route.clone()
                    })
            })
            .collect();
        for route in model.routes.iter().chain(&answers) {
            // A socket the client only listens on runs nothing for a
            // message; who may hear it is its channel's (chunk WS2b).
            let Some(run) = &route.run else {
                continue;
            };
            let label = route.label();
            let Some(span) = read
                .spans
                .iter()
                .find(|(l, _)| *l == label)
                .map(|(_, span)| span.clone())
            else {
                continue;
            };
            route_reach(
                db,
                project,
                (access, &lookup),
                &model.api,
                (&label, span),
                run,
                !route.authentication.needs_caller(),
                &mut out,
            );
        }
    }
    out
}

/// The policy problem of one door into the app, at `span`: a route
/// labelled `label` in API `api`, or a tool served there (area 7, "Actions
/// as tools for agents"), running `run`, called by anyone when `anyone`.
/// One problem at most, at the first thing it reaches that it may never
/// do.
#[allow(clippy::too_many_arguments)]
pub(crate) fn route_reach(
    db: &dyn Db,
    project: Project,
    (access, lookup): (&Policies<'_>, &Lookup<'_>),
    api: &str,
    (label, span): (&str, jadpo_diag::Span),
    called: &crate::routes::Run,
    anyone: bool,
    out: &mut Vec<Diagnostic>,
) {
    let label = label.to_string();
    // A query with problems of its own reaches nothing known; its
    // problems are reported where it is declared.
    if called.query
        && called.generated.is_none()
        && crate::data::queries::query_read(db, project, Name::new(db, called.name.clone()))
            .as_ref()
            .is_some_and(|read| read.model.is_none())
    {
        return;
    }
    let run = if called.query {
        called.name.clone()
    } else {
        match crate::graph::declaration_key(lookup, &called.name) {
            Some(key) => crate::graph::registry(db, project).now_name(&key),
            None => return,
        }
    };
    let (reached, any) = match called.generated {
        Some(op) => generated_reach(db, project, access, op),
        None => reached(db, project, access, &run, called.query),
    };
    // A listed query's line never names `Access.public` (area 9,
    // "Listing a query"), so a route anyone may call can't run it.
    if called.query
        && anyone
        && let Some(line) = access.root().query(&run)
    {
        out.push(public_missing(
            &label,
            span,
            &format!("`{}`'s line under `actions:`", line.written),
            &format!(
                "Remove `authentication: RouteAuthentication.none` from the route, since `{}`'s line can't name `Access.public`",
                line.written
            ),
        ));
        return;
    }
    let listed = (!called.query)
        .then(|| access.root().action(&run))
        .flatten();
    if let Some(line) = listed
        && line_gate(db, project, &run) == Some(LineGate::Nobody)
    {
        // The line's own problem says it once (`policy.matter_devices_tenant`).
        if super::fabric_line_refused(db, project, access, line) {
            return;
        }
        out.push(nobody_passes(
            &label,
            span,
            &called.name,
            line,
            access,
            unrecorded(db, project, access.root(), &run).as_ref(),
        ));
        return;
    }
    // A device's own is decided by no record (area 9, "Commands to a Matter
    // device").
    if !called.query
        && let Some(found) = unlined(db, project, &run)
    {
        out.push(unlined_problem(&label, span, lookup, &found));
        return;
    }
    // Keeping OAuth clients is let in by the action's own line
    // alone (area 8, "Acting as an OAuth provider").
    if !called.query
        && listed.is_none()
        && calls_from(db, project, &run)
            .iter()
            .any(|action| acts(db, project, action).contains(&Act::KeepsClients))
    {
        out.push(
            Diagnostic::new(
                &rule::POLICY_EFFECT_UNGRANTED,
                format!("`{label}` runs `{}`, which keeps OAuth clients", called.name),
            )
            .at(span, "no line under `actions:`")
            .reason(format!(
                "A client application may ask anyone for access to their data, so `OAuthClient`'s operations are let in only by the line root `policy {{ }}` gives the action under `actions:`, never by the entities `{}` also reaches.",
                called.name
            ))
            .next(format!(
                "List `{}: [...]` under `actions:` in `policy.jadpo`",
                written_action(lookup, &called.name)
            )),
        );
        return;
    }
    if !any {
        match listed {
            None => out.push(
                Diagnostic::new(
                    &rule::POLICY_EFFECT_UNGRANTED,
                    format!("`{label}` runs `{}`, which nobody may call", called.name),
                )
                .at(span, "reaches no entity")
                .reason(format!(
                    "An action takes its permission from the entities it reaches, and `{}` reaches none, so it is refused to everyone unless root `policy {{ }}` lists who may call it under `actions:`.",
                    called.name
                ))
                .next(format!(
                    "List `{}: [...]` under `actions:` in `policy.jadpo`",
                    written_action(lookup, &called.name)
                )),
            ),
            Some(line) if anyone && !line.who.contains(&ActionWho::Public) => out.push(
                public_missing(&label, span, &format!("`{}`'s line under `actions:`", line.written), "Add `Access.public` to the line, or remove `authentication: RouteAuthentication.none` from the route"),
            ),
            Some(_) => {}
        }
        return;
    }
    // A role that needs a way in counts only on an API that can
    // carry it (chunk A10): one whose every letting-in grant is
    // such a role can never succeed here.
    let methods = crate::routes::apis::accepted_methods(db, project, api);
    let ways = super::requires::Ways::of(db, project);
    let uncarried = |grants: &[Grant]| -> Option<String> {
        let mut needs: Vec<String> = Vec::new();
        for grant in grants {
            match grant {
                Grant::System => {}
                Grant::Role {
                    membership, role, ..
                } => {
                    let held = access
                        .memberships()
                        .iter()
                        .find(|m| m.entity == *membership)?;
                    let requirement = held.requirement(role)?;
                    if ways.carried(requirement, &methods) {
                        return None;
                    }
                    needs.push(format!(
                        "`{}.{role}` counts only for someone {}",
                        held.roles,
                        requirement.describe()
                    ));
                }
                _ => return None,
            }
        }
        (!needs.is_empty()).then(|| crate::and_list(&needs))
    };
    let mut carried_problem = None;
    for reach in reached.iter().filter(|reach| reach.field.is_none()) {
        if let Some(needs) = uncarried(&reach.lets) {
            carried_problem = Some(
                Diagnostic::new(
                    &rule::POLICY_EFFECT_UNGRANTED,
                    format!(
                        "`{label}` {}, which no one signed in to API `{}` may do",
                        doing(reach.effect, &reach.entity),
                        api
                    ),
                )
                .at(span.clone(), format!("{} here", reach.effect.word()))
                .reason(format!(
                    "Only roles let anyone {} `{}` here, and {needs}, which a request to API `{}` can't carry: a provider's sign-in comes as a browser session, `external_token`'s as its token, and an API token or a service key carries neither, so this route could never succeed.",
                    reach.effect.word(),
                    reach.entity,
                    api
                ))
                .next(format!(
                    "Serve the route from an API that accepts the sign-in the role needs, or loosen `{}`'s requirement",
                    reach.entity
                )),
            );
            break;
        }
    }
    let line_grants: Option<Vec<Grant>> = if called.query {
        access.root().query(&run).map(|line| {
            line.who
                .iter()
                .filter_map(|who| match who {
                    ActionWho::Role { membership, role } => Some(Grant::Role {
                        membership: membership.clone(),
                        role: role.clone(),
                        via: None,
                    }),
                    ActionWho::Signed => Some(Grant::Signed),
                    ActionWho::Public => Some(Grant::Public),
                    _ => None,
                })
                .collect()
        })
    } else {
        match line_gate(db, project, &run) {
            Some(LineGate::Roles(roles)) => Some(
                roles
                    .into_iter()
                    .map(|(membership, role)| Grant::Role {
                        membership,
                        role,
                        via: None,
                    })
                    .collect(),
            ),
            _ => None,
        }
    };
    if carried_problem.is_none()
        && let Some(grants) = line_grants
        && let Some(needs) = uncarried(&grants)
    {
        carried_problem = Some(
            Diagnostic::new(
                &rule::POLICY_EFFECT_UNGRANTED,
                format!(
                    "`{label}` runs `{}`, which no one signed in to API `{}` may",
                    called.name, api
                ),
            )
            .at(span.clone(), "no one here may")
            .reason(format!(
                "Its line under `actions:` names only roles, and {needs}, which a request to API `{}` can't carry: a provider's sign-in comes as a browser session, `external_token`'s as its token, and an API token or a service key carries neither, so this route could never succeed.",
                api
            ))
            .next("Serve the route from an API that accepts the sign-in the role needs, or loosen the role's requirement"),
        );
    }
    if let Some(problem) = carried_problem {
        out.push(problem);
        return;
    }
    for reach in &reached {
        let real = reach.lets.iter().any(|g| !matches!(g, Grant::System));
        if !real && let Some(field) = &reach.field {
            let server_only = access
                .entity(&reach.entity)
                .and_then(|policy| policy.field(field))
                .is_some_and(|own| own.server_only);
            let why = if server_only {
                format!(
                    "`{}.{field}` is `FieldAccess.server_only`, which no client may change",
                    reach.entity
                )
            } else {
                format!(
                    "`{}.{field}`'s own `{}:` names nobody",
                    reach.entity,
                    reach.effect.word()
                )
            };
            // Who may set a field is the owner's decision (chunk
            // 10.4b): a route that may set one nobody may is
            // refused here, whether it always sets it or only when
            // the request supplies it, and the way to allow it is
            // a line a person accepts.
            let (sets, outcome) = if reach.may {
                ("may set", "every request that supplies it is refused")
            } else {
                ("sets", "this route could never succeed")
            };
            let allow = if server_only {
                format!("remove `FieldAccess.server_only` from `{field}`")
            } else {
                format!("name who may in `{field}`'s own `{}:`", reach.effect.word())
            };
            out.push(
                Diagnostic::new(
                    &rule::POLICY_EFFECT_UNGRANTED,
                    format!(
                        "`{label}` {sets} `{}.{field}`, which nobody may",
                        reach.entity
                    ),
                )
                .at(span, format!("{sets} `{field}`"))
                .reason(format!(
                    "Policy is always on, and a field's own `policy:` narrows who may change it: {why}, so {outcome}. Who may set a field is the app owner's decision, not the code's, and letting more people set it is a widening a person accepts."
                ))
                .next(format!(
                    "Leave `{field}` out of what this route's action writes, or ask the app's owner whether a request may set it: they {allow}"
                )),
            );
            break;
        }
        if reach.field.is_some() {
            return;
        }
        if !real {
            let from = match &reach.line {
                Some(line) => {
                    format!(
                        "`{line}`'s line under `actions:` grants nobody on `{}`",
                        reach.entity
                    )
                }
                _ => format!(
                    "`{}`'s policy grants nobody `{}`",
                    reach.entity,
                    reach.effect.word()
                ),
            };
            out.push(
                Diagnostic::new(
                    &rule::POLICY_EFFECT_UNGRANTED,
                    format!("`{label}` {}, which nobody may do", doing(reach.effect, &reach.entity)),
                )
                .at(span, format!("{} here", reach.effect.word()))
                .reason(format!(
                    "Policy is always on: every create, read, update and delete a route reaches needs a grant, and {from}, so this route could never succeed."
                ))
                .next(format!(
                    "Add `{}: [...]` to `{}`'s `policy:`, naming who may {} one",
                    reach.effect.word(),
                    reach.entity,
                    reach.effect.word()
                )),
            );
            break;
        }
        if anyone && (reach.tenant || !reach.lets.contains(&Grant::Public)) {
            let why = if reach.tenant && reach.lets.contains(&Grant::Public) {
                format!(
                    "`{}`'s records belong to a tenant, and every grant on them, `Access.public` included, applies only within the tenants where the caller has a membership",
                    reach.entity
                )
            } else {
                format!(
                    "`{}`'s `{}:` doesn't name `Access.public`",
                    reach.entity,
                    reach.effect.word()
                )
            };
            out.push(
                Diagnostic::new(
                    &rule::POLICY_PUBLIC_GRANT_MISSING,
                    format!(
                        "`{label}` lets anyone call it, but not everyone may {} `{}`",
                        reach.effect.word(),
                        reach.entity
                    ),
                )
                .at(span, "anyone may call it")
                .reason(format!(
                    "A route with `authentication: RouteAuthentication.none` has no caller, so everything it reaches needs `Access.public`; {why}. Either alone is not enough."
                ))
                .next(if reach.tenant {
                    "Remove `authentication: RouteAuthentication.none` from the route".to_string()
                } else {
                    format!(
                        "Add `Access.public` to `{}`'s `{}:`, or remove `authentication: RouteAuthentication.none` from the route",
                        reach.entity,
                        reach.effect.word()
                    )
                }),
            );
            break;
        }
    }
}

/// What the system, running an action or a query, reaches that it should
/// never be let in to that way, or can't be let in to at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SystemRefused {
    /// A grant list naming `Access.public` and not `Access.system`.
    PublicEntity { entity: String, effect: Effect },
    /// The action's line under `actions:`, naming the same.
    PublicLine { written: String },
    /// No list grants anyone this: an entity's own, or the `written` line
    /// under `actions:` deciding this write of a listed action's own body.
    Ungranted {
        entity: String,
        effect: Effect,
        line: Option<String>,
    },
    /// A field's own list that names nobody.
    UngrantedField {
        entity: String,
        field: String,
        effect: Effect,
    },
    /// An entity's list naming only people. `by` is the action that reaches
    /// it, `None` for a query's own read.
    People {
        entity: String,
        effect: Effect,
        by: Option<String>,
    },
    /// A field's own list naming only people.
    PeopleField {
        entity: String,
        field: String,
        effect: Effect,
        by: Option<String>,
    },
    /// An action's line under `actions:` naming only people.
    PeopleLine { written: String },
    /// Something with a Matter device that no record decides, done by the
    /// action `written` with no line that lets anyone.
    Unlined { written: String, found: Unrecorded },
    /// A listed query's line, which can't name `Access.system`.
    ListedQuery { written: String },
}

/// The first thing the action called `run`, run as the system, reaches
/// that doesn't let the system in by a grant of its own (area 9, "Background
/// work"). Every list that decides a statement or an action it could reach
/// must name `Access.system`, whichever branch runs, as a route anyone may
/// call must reach only what names `Access.public`.
///
/// So a list naming `Access.public` and not `Access.system` is refused, as it
/// tests no caller and would let the system in without the entity ever
/// granting background work (decided 2026-10-19); one naming nobody, which
/// can only ever be refused (chunk A22); and one naming only people, which
/// the system is never among (chunk A23). The line under `actions:` of `run`
/// and of every action it calls, itself or through another, lets its caller
/// in as it starts, wherever it is called from (chunk 6.6b). A listed query's
/// line can't name the system at all.
///
/// A `FieldAccess.server_only` field isn't among them: its own list lets the
/// system write it ([`super::FieldPolicy::grants`]), and the record's decides.
pub fn system_refused(db: &dyn Db, project: Project, run: &str) -> Option<SystemRefused> {
    let access = &Policies::new(db, project);
    let actions = calls_from(db, project, run);
    let line_naming = |who: Option<&ActionWho>| {
        actions.iter().find_map(|action| {
            let line = access.root().action(action)?;
            let named = match who {
                Some(who) => line.who.contains(who),
                None => true,
            };
            (named && !line.who.contains(&ActionWho::System)).then(|| line.written.clone())
        })
    };
    if let Some(written) = line_naming(Some(&ActionWho::Public)) {
        return Some(SystemRefused::PublicLine { written });
    }
    if let Some(found) = system_refused_reached(db, project, access, run, false) {
        return Some(found);
    }
    if let Some(found) = unlined(db, project, run) {
        return Some(SystemRefused::Unlined {
            written: written_action(&Lookup::new(db, project), &found.action),
            found,
        });
    }
    if let Some(written) = line_naming(None) {
        return Some(SystemRefused::PeopleLine { written });
    }
    actions.iter().find_map(|action| {
        acts(db, project, action).iter().find_map(|act| match act {
            Act::Queries(query) => listed_query(access, query),
            _ => None,
        })
    })
}

/// What refuses the system `entity`'s own read, which a schedule over its
/// records makes at every tick (area 12, "At times kept in records"; chunk
/// SC1), when its `read:` doesn't let the system in.
pub fn system_refused_read(db: &dyn Db, project: Project, entity: &str) -> Option<SystemRefused> {
    let access = &Policies::new(db, project);
    let grants = access
        .entity(entity)
        .map(|policy| policy.grants(Effect::Read).to_vec())
        .unwrap_or_default();
    let lets = access.reaching(&grants);
    if lets.contains(&Grant::System) {
        return None;
    }
    let entity = entity.to_string();
    Some(if lets.contains(&Grant::Public) {
        SystemRefused::PublicEntity {
            entity,
            effect: Effect::Read,
        }
    } else if lets.is_empty() {
        SystemRefused::Ungranted {
            entity,
            effect: Effect::Read,
            line: None,
        }
    } else {
        SystemRefused::People {
            entity,
            effect: Effect::Read,
            by: None,
        }
    })
}

/// The same for the query called `query`, which a batch's run reads as
/// the system (chunk 6.4c).
pub fn system_refused_query(db: &dyn Db, project: Project, query: &str) -> Option<SystemRefused> {
    let access = &Policies::new(db, project);
    system_refused_reached(db, project, access, query, true).or_else(|| listed_query(access, query))
}

/// The first of a tenant's entities the action called `run` (or, with
/// `query`, the query) reaches, itself or through what it calls, with
/// what it does there: what a batch naming no tenant would find none of
/// (chunk 10.7d). `None` when it reaches only what every tenant shares.
pub fn tenant_reached(
    db: &dyn Db,
    project: Project,
    run: &str,
    query: bool,
) -> Option<(String, Effect)> {
    let access = &Policies::new(db, project);
    let (reached, _) = reached(db, project, access, run, query);
    reached
        .into_iter()
        .find(|reach| reach.tenant && reach.field.is_none())
        .map(|reach| (reach.entity, reach.effect))
}

fn listed_query(access: &Policies<'_>, query: &str) -> Option<SystemRefused> {
    access
        .root()
        .query(query)
        .map(|line| SystemRefused::ListedQuery {
            written: line.written.clone(),
        })
}

fn system_refused_reached(
    db: &dyn Db,
    project: Project,
    access: &Policies<'_>,
    run: &str,
    query: bool,
) -> Option<SystemRefused> {
    let (reached, _) = reached(db, project, access, run, query);
    reached.into_iter().find_map(|reach| {
        if reach.lets.contains(&Grant::System) {
            return None;
        }
        if reach.lets.contains(&Grant::Public) {
            return Some(SystemRefused::PublicEntity {
                entity: reach.entity,
                effect: reach.effect,
            });
        }
        Some(match (reach.lets.is_empty(), reach.field, reach.line) {
            (true, Some(field), _) => SystemRefused::UngrantedField {
                entity: reach.entity,
                field,
                effect: reach.effect,
            },
            (true, None, line) => SystemRefused::Ungranted {
                entity: reach.entity,
                effect: reach.effect,
                line,
            },
            (false, Some(field), _) => SystemRefused::PeopleField {
                entity: reach.entity,
                field,
                effect: reach.effect,
                by: reach.by,
            },
            (false, None, Some(written)) => SystemRefused::PeopleLine { written },
            (false, None, None) => SystemRefused::People {
                entity: reach.entity,
                effect: reach.effect,
                by: reach.by,
            },
        })
    })
}

/// Whether policy may refuse the caller of the action called `run` with
/// 403 `not_permitted` (area 9, "When policy says no"): it, or an action
/// it calls, is listed under `actions:`, or creates, changes or deletes a
/// record, or runs a listed query. A record a read can't see is its
/// code's own not-found failure instead.
pub fn may_refuse(db: &dyn Db, project: Project, run: &str) -> bool {
    let root = super::root_policy(db, project);
    let mut seen = BTreeSet::from([run.to_string()]);
    let mut queue = vec![run.to_string()];
    while let Some(current) = queue.pop() {
        // An action listed under `actions:`, the route's or one it calls.
        if root.action(&current).is_some() {
            return true;
        }
        for act in acts(db, project, &current) {
            match act {
                Act::Entity(_, Effect::Create | Effect::Update | Effect::Delete) => return true,
                Act::Queries(query) if root.query(query).is_some() => return true,
                Act::Calls(callee) if seen.insert(callee.clone()) => queue.push(callee.clone()),
                _ => {}
            }
        }
    }
    false
}

/// `policy.effect_ungranted`: a route running an action whose line under
/// `actions:` lets nobody call it.
fn nobody_passes(
    label: &str,
    span: jadpo_diag::Span,
    run: &str,
    line: &super::ActionGrants,
    access: &Policies<'_>,
    unrecorded: Option<&Unrecorded>,
) -> Diagnostic {
    let system_only = line.who.iter().all(|who| *who == ActionWho::System);
    let why = if system_only {
        "names only `Access.system`: schedules and subscribers, which no request is".to_string()
    } else {
        let held: Vec<String> = line
            .who
            .iter()
            .zip(&line.written_who)
            .filter_map(|(who, text)| match who {
                ActionWho::Field { entity, .. } => Some(format!(
                    "`{text}`, the caller a `{entity}` the action changes points at"
                )),
                ActionWho::Role { membership, .. } => access
                    .membership(membership)
                    .and_then(|m| m.scope_entity.as_deref())
                    .map(|scope| {
                        format!(
                            "`{text}`, a role held in the `{scope}` a record the action changes belongs to"
                        )
                    }),
                _ => None,
            })
            .collect();
        match unrecorded {
            // Its own writes don't decide it: the command would go out
            // before they were refused.
            Some(found) => format!(
                "names {}, and {} {}, which no record decides",
                crate::and_list(&held),
                if found.action == run {
                    format!("`{run}`")
                } else {
                    format!("`{}`, which `{run}` calls,", found.action)
                },
                found.doing()
            ),
            None => format!(
                "names {}, and `{run}` changes no such record itself",
                crate::and_list(&held)
            ),
        }
    };
    Diagnostic::new(
        &rule::POLICY_EFFECT_UNGRANTED,
        format!("`{label}` runs `{run}`, which nobody may call"),
    )
    .at(span, "nobody passes its line")
    .reason(format!(
        "`{}`'s line under `actions:` {why}, so no caller passes the line as the action starts and this route could never succeed.",
        line.written
    ))
    .next(format!(
        "List `Access.authenticated` or a role held across the whole application for `{}` under `actions:`",
        line.written
    ))
}

/// `policy.effect_ungranted`: a route reaching a Matter device in a way no
/// record decides, `found`, with no line that lets anyone.
fn unlined_problem(
    label: &str,
    span: jadpo_diag::Span,
    lookup: &Lookup<'_>,
    found: &Unrecorded,
) -> Diagnostic {
    let action = &found.action;
    let list = format!(
        "ist `{}: [...]` under `actions:` in `policy.jadpo`",
        written_action(lookup, action)
    );
    let problem = Diagnostic::new(
        &rule::POLICY_EFFECT_UNGRANTED,
        if found.command {
            format!("`{label}` {}", found.doing())
        } else {
            format!(
                "`{label}` {}, and no line under `actions:` lets it",
                found.doing()
            )
        },
    )
    .at(span, "no line under `actions:`");
    if found.command {
        problem
            .reason(format!(
                "A command to an endpoint read from a record is an update of that record, which the record's `update:` decides. `{action}` doesn't read this endpoint from a record itself, so only `{action}`'s own line under `actions:` in root `policy {{ }}` can say who may send it, wherever `{action}` is called from and whatever else it reaches."
            ))
            .next(format!(
                "Read the endpoint from its record where the command is sent, as in `{}(record.endpoint)`, or l{list}",
                found.call
            ))
    } else {
        problem
            .reason(format!(
                "The devices on a Matter connection's fabric are none of the app's records, so only a line under `actions:` in root `policy {{ }}` can say who may reach them: `{action}`'s own, or that of an action that calls it, whatever else either reaches."
            ))
            .next(format!("L{list}"))
    }
}

fn public_missing(label: &str, span: jadpo_diag::Span, what: &str, next: &str) -> Diagnostic {
    Diagnostic::new(
        &rule::POLICY_PUBLIC_GRANT_MISSING,
        format!("`{label}` lets anyone call it, but {what} doesn't"),
    )
    .at(span, "anyone may call it")
    .reason("A route with `authentication: RouteAuthentication.none` has no caller, so what it runs needs `Access.public`. Either alone is not enough.")
    .next(next)
}

/// How `actions:` names the action called `name`: `domain.action`, or the
/// bare name in a single-file project.
pub(super) fn written_action(lookup: &Lookup<'_>, name: &str) -> String {
    use crate::lookups::NameView;
    match lookup
        .declared(name)
        .iter()
        .find(|s| s.kind == jadpo_db::ItemKind::Action)
        .map(|s| &s.ownership)
    {
        Some(jadpo_db::Ownership::Domain(domain)) => format!("{domain}.{name}"),
        _ => name.to_string(),
    }
}
