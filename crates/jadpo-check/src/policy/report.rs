//! The permissions report (area 9, "The permissions report"): who may do
//! what to every entity's records, the one global view of the policy
//! written beside each entity, which `jadpo check` writes to
//! `build/report/permissions.md` with a `.json` twin.
//!
//! A field whose own `policy:` narrows its record's grants gets a row of its
//! own beside "the record" (chunk 4.4b).
//!
//! It is read to answer "who may delete a project?" and, once the approval
//! review comes (area 14), to see what a change widened, so it is built
//! for small diffs: no times or totals, entities in a fixed order, one
//! entity's grants on one table row, and each grant exactly as written.

use jadpo_db::{Db, ItemKind, Ownership, Project};
use jadpo_graph::json::Value;

use super::{
    Access, ActionGrants, Effect, EntityPolicy, FieldPolicy, Grant, GrantList, Membership,
};
use crate::lookups::{Lookup, NameView};
use crate::types::{Def, FieldsBase, TypeView};

/// The report as Markdown and as JSON.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub markdown: String,
    pub json: Value,
}

/// `domain.Entity`, or the bare name outside a domain.
pub(crate) fn qualified(lookup: &Lookup<'_>, name: &str) -> String {
    match lookup
        .declared(name)
        .iter()
        .find(|s| s.kind == ItemKind::Entity)
        .map(|s| &s.ownership)
    {
        Some(Ownership::Domain(domain)) => format!("{domain}.{name}"),
        _ => name.to_string(),
    }
}

/// `domain.Role`, a role enum with its domain before it, or the bare name
/// outside a domain.
pub(crate) fn qualified_type(lookup: &Lookup<'_>, name: &str) -> String {
    match lookup
        .declared(name)
        .iter()
        .find(|s| matches!(s.kind, ItemKind::Type(_)))
        .map(|s| &s.ownership)
    {
        Some(Ownership::Domain(domain)) => format!("{domain}.{name}"),
        _ => name.to_string(),
    }
}

/// Each role whose membership says how it must be signed in to (area 9,
/// "Roles that need a way in"; chunk A10), as `domain.Role.value` with
/// what it needs, in name order.
pub fn role_requirements(
    lookup: &Lookup<'_>,
    access: &Access,
) -> Vec<(String, super::requires::Requirement)> {
    let mut out: Vec<(String, super::requires::Requirement)> = access
        .memberships
        .iter()
        .flat_map(|membership| {
            let roles = qualified_type(lookup, &membership.roles);
            membership
                .requires
                .iter()
                .flatten()
                .map(move |(role, requirement)| (format!("{roles}.{role}"), requirement.clone()))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// One cell: the list as written, or "nobody".
fn cell(policy: &EntityPolicy, effect: Effect) -> String {
    listed(policy.lists.get(&effect))
}

fn listed(list: Option<&GrantList>) -> String {
    match list {
        Some(list) if !list.written.is_empty() => list
            .written
            .iter()
            .map(|who| format!("`{who}`"))
            .collect::<Vec<_>>()
            .join(", "),
        _ => "nobody".to_string(),
    }
}

/// One cell of a field's row (area 9, "The permissions report"): its own
/// list where it narrows the record's, "server only" for a field no client
/// may read or write, and "as the record" where it follows the record's.
fn field_cell(field: &FieldPolicy, effect: Effect) -> String {
    if field.server_only && effect != Effect::Delete {
        return "server only".to_string();
    }
    match field.lists.get(&effect) {
        Some(list) => listed(Some(list)),
        None => "as the record".to_string(),
    }
}

/// Who may read `field` of an entity, as the report on personal data shows
/// it: the field's own list where it has one, or its record's.
pub(crate) fn who_reads(policy: Option<&EntityPolicy>, field: &str) -> String {
    let Some(policy) = policy else {
        return "nobody".to_string();
    };
    match policy.field(field) {
        Some(field) if field.server_only => "server only".to_string(),
        Some(field) if field.lists.contains_key(&Effect::Read) => {
            listed(field.lists.get(&Effect::Read))
        }
        _ => cell(policy, Effect::Read),
    }
}

fn and_list(items: &[String]) -> String {
    crate::and_list(items)
}

/// The line under an entity's table: where its records belong, the role
/// it holds when it is a membership, and the fields only listed actions
/// change.
fn remarks(access: &Access, policy: &EntityPolicy, membership: Option<&Membership>) -> String {
    let mut out: Vec<String> = Vec::new();
    match (&access.root.tenant, &policy.tenancy) {
        (Some(tenant), Some(tenancy)) if tenancy.via == "id" => out.push(format!(
            "The tenant: a caller reaches only the `{tenant}` records they hold a membership in."
        )),
        (Some(tenant), Some(tenancy)) => out.push(format!(
            "Belongs to a `{tenant}` through `{}`.",
            tenancy.via
        )),
        (Some(tenant), None) => out.push(format!("Shared by every `{tenant}`.")),
        (None, _) => {}
    }
    if let Some(membership) = membership {
        out.push(match (&membership.scope, &membership.scope_entity) {
            (Some(scope), Some(entity)) => format!(
                "A membership: `{}` holds a `{}` (`{}`) in the `{entity}` `{scope}` names.",
                membership.member, membership.roles, membership.role
            ),
            _ => format!(
                "A membership: `{}` holds a `{}` (`{}`) across the whole application.",
                membership.member, membership.roles, membership.role
            ),
        });
    }
    if !policy.fixed.is_empty() {
        let fields: Vec<String> = policy.fixed.iter().map(|f| format!("`{f}`")).collect();
        out.push(format!(
            "Only an action listed under `actions:` changes {}.",
            and_list(&fields)
        ));
    }
    out.join(" ")
}

/// The project's permissions report.
pub fn report(db: &dyn Db, project: Project) -> Report {
    let access = super::access(db, project);
    let lookup = Lookup::new(db, project);
    let mut markdown = String::from(
        "# Permissions\n\n\
         Who may do what to each entity's records, from the `policy:` beside each entity \
         and root `policy.jadpo`. Written by `jadpo check`.\n\n\
         A list means any of the callers it names, and nobody else. `Access.authenticated` \
         is anyone signed in, `Access.public` anyone at all, and `Access.system` schedules \
         and subscribers.\n\n",
    );
    if let Some(tenant) = &access.root.tenant {
        markdown.push_str(&format!(
            "The tenant is `{tenant}`: every grant on a record that belongs to one applies \
             only within the `{tenant}`s where the caller holds a membership.\n\n"
        ));
        let system = access.entities.values().any(|policy| {
            policy
                .lists
                .values()
                .any(|list| list.grants.contains(&Grant::System))
        });
        if system {
            markdown.push_str(&format!(
                "`Access.system` holds no membership: a subscriber reaches only the \
                 `{tenant}` its event came from, and a schedule every `{tenant}`.\n\n"
            ));
        }
    }
    if access.narrows {
        markdown.push_str(
            "A token issued to another application is narrowed to its scopes: the \"scope\" row \
             names the scope it must carry as well as a grant, and \"refused\" means no scope \
             lets one in. Every other caller is unaffected.\n\n",
        );
    }
    if access
        .entities
        .values()
        .any(|policy| !policy.fields.is_empty())
    {
        markdown.push_str(
            "A field whose own `policy:` narrows its record's grants has a row of its own: \
             \"as the record\" follows the record's list, and \"server only\" means no client \
             may read or write it.\n\n",
        );
    }
    // Entities in name order of their qualified names, so a domain's sit
    // together.
    let mut entities: Vec<(String, &EntityPolicy)> = access
        .entities
        .values()
        .map(|policy| (qualified(&lookup, &policy.entity), policy))
        .collect();
    entities.sort_by(|a, b| a.0.cmp(&b.0));
    if entities.is_empty() {
        markdown.push_str("This project declares no entities yet.\n\n");
    }
    let commands = endpoint_commands(db, project);
    let mut json_entities = Vec::new();
    for (name, policy) in &entities {
        markdown.push_str(&format!(
            "| `{name}` | create | read | update | delete |\n|---|---|---|---|---|\n| the record | {} | {} | {} | {} |\n",
            cell(policy, Effect::Create),
            cell(policy, Effect::Read),
            cell(policy, Effect::Update),
            cell(policy, Effect::Delete),
        ));
        if access.narrows {
            let scope = |effect: Effect| match policy.scopes.get(&effect) {
                Some(need) => format!("`{}`", need.written),
                None => "refused".to_string(),
            };
            markdown.push_str(&format!(
                "| scope | {} | {} | {} | {} |\n",
                scope(Effect::Create),
                scope(Effect::Read),
                scope(Effect::Update),
                scope(Effect::Delete),
            ));
        }
        for field in &policy.fields {
            markdown.push_str(&format!(
                "| `{}` | {} | {} | {} | {} |\n",
                field.field,
                field_cell(field, Effect::Create),
                field_cell(field, Effect::Read),
                field_cell(field, Effect::Update),
                field_cell(field, Effect::Delete),
            ));
        }
        let membership = access.membership(&policy.entity);
        let mut remarks = remarks(access, policy, membership);
        // Its audit trail (area 16; chunk B11): who reads its history.
        let audit = crate::data::data_model(db, project)
            .entity(&policy.entity)
            .and_then(|entity| entity.audit.as_ref());
        if let Some(audit) = audit {
            let kept = match &audit.retention {
                Some(retention) => format!("for `{}`", retention.after_written),
                None => "until the record is erased".to_string(),
            };
            let line = format!(
                "Audited: each change is kept in its history {kept}, which `{}.history` shows to those who may read the record, without the fields they may not.",
                policy.entity
            );
            if !remarks.is_empty() {
                remarks.push(' ');
            }
            remarks.push_str(&line);
        }
        // The Matter commands sent to its endpoints, and who may send
        // them (area 9, "Commands to a Matter device"; chunk MT5).
        let endpoints = endpoint_fields(db, project, &lookup, &policy.entity);
        let sent = commands.get(&policy.entity);
        if !endpoints.is_empty() {
            let fields: Vec<String> = endpoints.iter().map(|f| format!("`{f}`")).collect();
            let line = match sent {
                Some(sent) => {
                    let calls: Vec<String> = sent.iter().map(|c| format!("`{c}`")).collect();
                    format!(
                        "Commands to its {}, {}, update the record: whoever may update it may send them, or an action's line under `actions:`.",
                        and_list(&fields),
                        and_list(&calls)
                    )
                }
                None => format!("Nothing sends a command to its {}.", and_list(&fields)),
            };
            if !remarks.is_empty() {
                remarks.push(' ');
            }
            remarks.push_str(&line);
        }
        if !remarks.is_empty() {
            markdown.push_str(&format!("\n{remarks}\n"));
        }
        markdown.push('\n');
        let mut entry = Value::object();
        entry.set("entity", name.as_str());
        let mut grants = Value::object();
        for effect in Effect::ALL {
            let written: Vec<String> = policy
                .lists
                .get(&effect)
                .map(|list| list.written.clone())
                .unwrap_or_default();
            grants.set(effect.word(), written);
        }
        entry.set("grants", grants);
        // The scope each effect needs of a narrowed token (chunk N2),
        // where a way in narrows: an effect left out is refused to one.
        if access.narrows {
            let mut scopes = Value::object();
            for (effect, need) in &policy.scopes {
                scopes.set(effect.word(), need.written.as_str());
            }
            entry.set("scopes", scopes);
        }
        match (&access.root.tenant, &policy.tenancy) {
            (Some(_), Some(tenancy)) => entry.set("tenant", tenancy.via.as_str()),
            (Some(_), None) => entry.set("tenant", "shared"),
            (None, _) => {}
        }
        if let Some(membership) = membership {
            let mut held = Value::object();
            held.set("member", membership.member.as_str());
            held.set("role", membership.role.as_str());
            held.set("roles", membership.roles.as_str());
            held.set_some("scope", membership.scope.as_deref());
            entry.set("membership", held);
        }
        entry.set_some("fixed", policy.fixed.clone());
        if !endpoints.is_empty() {
            let sent: Vec<String> = sent
                .map(|s| s.iter().cloned().collect())
                .unwrap_or_default();
            entry.set("commands", sent);
        }
        if let Some(audit) = audit {
            let mut kept = Value::object();
            kept.set_some(
                "retention",
                audit.retention.as_ref().map(|r| r.after_written.as_str()),
            );
            entry.set("audit", kept);
        }
        if !policy.fields.is_empty() {
            let fields: Vec<Value> = policy
                .fields
                .iter()
                .map(|field| {
                    let mut own = Value::object();
                    own.set("field", field.field.as_str());
                    if field.server_only {
                        own.set("serverOnly", true);
                    } else {
                        let mut grants = Value::object();
                        for (effect, list) in &field.lists {
                            grants.set(effect.word(), list.written.clone());
                        }
                        own.set("grants", grants);
                    }
                    own
                })
                .collect();
            entry.set("fields", fields);
        }
        json_entities.push(entry);
    }
    markdown.push_str("## Actions listed separately\n\n");
    let mut actions: Vec<&ActionGrants> = access.root.actions.iter().collect();
    actions.sort_by(|a, b| a.written.cmp(&b.written));
    if actions.is_empty() {
        markdown
            .push_str("None: every action takes its permission from the entities it reaches.\n");
    } else {
        markdown.push_str(
            "Each replaces its entities' grants on the writes it makes itself; an action \
             that reaches no entity may be called only by these.\n\n\
             | action | who may call it |\n|---|---|\n",
        );
        for line in &actions {
            let who: Vec<String> = line.written_who.iter().map(|w| format!("`{w}`")).collect();
            markdown.push_str(&format!(
                "| `{}` | {} |\n",
                line.written,
                if who.is_empty() {
                    "nobody".to_string()
                } else {
                    who.join(", ")
                }
            ));
        }
    }
    // The commands to a Matter endpoint no record decides, when there are
    // any (area 9, "Commands to a Matter device").
    let unrecorded = unrecorded_commands(db, project, &lookup, access);
    if !unrecorded.is_empty() {
        markdown.push_str(
            "\n## Commands to an endpoint read from no record\n\n\
             No record's `update:` decides these, so only the line of the action that \
             sends each one does, wherever that action is called from.\n\n\
             | command | action | who may send it |\n|---|---|---|\n",
        );
        for row in &unrecorded {
            let who: Vec<String> = row.who.iter().map(|who| format!("`{who}`")).collect();
            markdown.push_str(&format!(
                "| `{}` | `{}` | {} |\n",
                row.call,
                row.action,
                if who.is_empty() {
                    "nobody".to_string()
                } else {
                    who.join(", ")
                }
            ));
        }
    }
    // The queries listed separately (area 9, "Listing a query"), when
    // there are any.
    let mut queries: Vec<&ActionGrants> = access.root.queries.iter().collect();
    queries.sort_by(|a, b| a.written.cmp(&b.written));
    if !queries.is_empty() {
        markdown.push_str(
            "\n## Queries listed separately\n\n\
             Each is run only by these, checked as it starts; its records are still \
             those its entity's `read:` lets the caller see.\n\n\
             | query | who may run it |\n|---|---|\n",
        );
        for line in &queries {
            let who: Vec<String> = line.written_who.iter().map(|w| format!("`{w}`")).collect();
            markdown.push_str(&format!(
                "| `{}` | {} |\n",
                line.written,
                if who.is_empty() {
                    "nobody".to_string()
                } else {
                    who.join(", ")
                }
            ));
        }
    }
    // Each channel, and who may hear it (area 9, "Who may subscribe to a
    // channel"; chunk WS2), when there are any.
    let channels = channel_rows(db, project, &lookup, access);
    if !channels.is_empty() {
        markdown.push_str(
            "\n## Channels\n\n\
             Who may hear each channel's messages, asked as a socket opens, at each of its \
             messages and once a minute.\n\n\
             | channel | key | who may subscribe |\n|---|---|---|\n",
        );
        for row in &channels {
            let key = row
                .key
                .as_deref()
                .map_or("none".to_string(), |key| format!("`{key}.id`"));
            markdown.push_str(&format!("| `{}` | {key} | {} |\n", row.channel, row.who));
        }
    }
    // The roles whose membership says how each must be signed in to
    // (chunk A10), when any does.
    let roles = role_requirements(&lookup, access);
    if !roles.is_empty() {
        markdown.push_str(
            "
## Roles that need a way in

             A role counts on a request only when the caller's session was started as its              row says; signed in another way, the person is themselves without the role,              and holds no membership in its tenant for that request.

             | role | signed in through | strength |
|---|---|---|
",
        );
        for (role, requirement) in &roles {
            let ways = match &requirement.sign_in {
                Some(ways) => ways
                    .iter()
                    .map(|way| format!("`{way}`"))
                    .collect::<Vec<_>>()
                    .join(", "),
                None => "any way in".to_string(),
            };
            let strength = if requirement.multi_factor {
                "a second factor"
            } else {
                "any"
            };
            markdown.push_str(&format!(
                "| `{role}` | {ways} | {strength} |
"
            ));
        }
    }
    let mut json = Value::object();
    json.set("format", jadpo_graph::manifest::FORMAT);
    json.set_some("tenant", access.root.tenant.as_deref());
    json.set("entities", json_entities);
    if !roles.is_empty() {
        json.set(
            "roles",
            roles
                .iter()
                .map(|(role, requirement)| {
                    let mut entry = Value::object();
                    entry.set("role", role.as_str());
                    entry.set_some("signIn", requirement.sign_in.clone());
                    entry.set("multiFactor", requirement.multi_factor);
                    entry
                })
                .collect::<Vec<_>>(),
        );
    }
    json.set(
        "actions",
        actions
            .iter()
            .map(|line| {
                let mut entry = Value::object();
                entry.set("action", line.written.as_str());
                entry.set("who", line.written_who.clone());
                entry
            })
            .collect::<Vec<_>>(),
    );
    if !unrecorded.is_empty() {
        json.set(
            "commands",
            unrecorded
                .iter()
                .map(|row| {
                    let mut entry = Value::object();
                    entry.set("command", row.call.as_str());
                    entry.set("action", row.action.as_str());
                    entry.set("who", row.who.clone());
                    entry
                })
                .collect::<Vec<_>>(),
        );
    }
    if !channels.is_empty() {
        json.set(
            "channels",
            channels
                .iter()
                .map(|row| {
                    let mut entry = Value::object();
                    entry.set("channel", row.channel.as_str());
                    entry.set_some("key", row.key.as_deref());
                    match &row.line {
                        Some(who) => entry.set("who", who.clone()),
                        None => entry.set("readers", row.key.as_deref().unwrap_or_default()),
                    }
                    entry
                })
                .collect::<Vec<_>>(),
        );
    }
    if !queries.is_empty() {
        json.set(
            "queries",
            queries
                .iter()
                .map(|line| {
                    let mut entry = Value::object();
                    entry.set("query", line.written.as_str());
                    entry.set("who", line.written_who.clone());
                    entry
                })
                .collect::<Vec<_>>(),
        );
    }
    Report { markdown, json }
}

/// Where a record of `entity` holds a `Matter.Endpoint`, or one that may
/// be `none`: a field, `endpoint`, or one of an `Object` it holds,
/// `place.endpoint`, in order.
fn endpoint_fields(
    db: &dyn Db,
    project: Project,
    lookup: &Lookup<'_>,
    entity: &str,
) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(model) = crate::data::data_model(db, project).entity(entity) {
        for field in &model.fields {
            endpoints_in(lookup, &field.ty, &field.name, &mut Vec::new(), &mut out);
        }
    }
    out
}

/// Adds to `out` where the value of type `ty` that `path` reads holds an
/// endpoint, itself or in the `Object`s in it; `within` are those it is in.
fn endpoints_in(
    lookup: &Lookup<'_>,
    ty: &crate::types::Ty,
    path: &str,
    within: &mut Vec<String>,
    out: &mut Vec<String>,
) {
    let crate::types::Ty::Named(name) = ty.strip_nullable() else {
        return;
    };
    if name == jadpo_std::matter::ENDPOINT {
        out.push(path.to_string());
        return;
    }
    if within.contains(name) {
        return;
    }
    let Some(Def::Fields {
        base: FieldsBase::Object,
        fields,
        ..
    }) = lookup.def(name)
    else {
        return;
    };
    within.push(name.clone());
    for field in fields {
        let path = format!("{path}.{}", field.name);
        endpoints_in(lookup, &field.declared, &path, within, out);
    }
    within.pop();
}

/// The Matter commands and writes the app's actions send to each entity's
/// endpoints, by entity, each as written after the connection:
/// `on_off.toggle`.
fn endpoint_commands(
    db: &dyn Db,
    project: Project,
) -> std::collections::BTreeMap<String, std::collections::BTreeSet<String>> {
    let mut out: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        std::collections::BTreeMap::new();
    for &file in project.files(db) {
        for callable in crate::types::callables_of(db, file) {
            for fact in &crate::types::body_facts(db, project, callable).facts {
                if let crate::types::Fact::Commands(Some(entity), call) = fact {
                    out.entry(entity.clone()).or_default().insert(call.clone());
                }
            }
        }
    }
    out
}

/// A Matter command or write an action sends to an endpoint read from no
/// record, as written after the connection, with who the action's own line
/// under `actions:` lets send it: nobody, when it has none.
struct UnrecordedCommand {
    call: String,
    action: String,
    who: Vec<String>,
}

/// Every command to an endpoint read from no record, by the command and
/// then the action (area 9, "Commands to a Matter device").
fn unrecorded_commands(
    db: &dyn Db,
    project: Project,
    lookup: &Lookup<'_>,
    access: &Access,
) -> Vec<UnrecordedCommand> {
    let mut out = std::collections::BTreeMap::new();
    for &file in project.files(db) {
        for item in &jadpo_db::item_tree(db, file).items {
            if item.kind != ItemKind::Action {
                continue;
            }
            let name = item.name.as_str();
            for act in super::reach::acts(db, project, name) {
                if let super::reach::Act::Commands(call) = act {
                    let who = access
                        .root
                        .action(name)
                        .map(|line| line.written_who.clone())
                        .unwrap_or_default();
                    let action = super::reach::written_action(lookup, name);
                    out.insert((call.clone(), action), who);
                }
            }
        }
    }
    out.into_iter()
        .map(|((call, action), who)| UnrecordedCommand { call, action, who })
        .collect()
}

/// One channel in the report: its domain and name, the entity whose `id`
/// keys it, and who may hear it, as the table shows it and as its line
/// under `channels:` writes it, when it has one.
struct ChannelRow {
    channel: String,
    key: Option<String>,
    who: String,
    line: Option<Vec<String>>,
}

/// Every channel that checked, in name order: a keyed one without a line
/// lets in its record's readers.
fn channel_rows(
    db: &dyn Db,
    project: Project,
    lookup: &Lookup<'_>,
    access: &Access,
) -> Vec<ChannelRow> {
    let mut rows: Vec<ChannelRow> = crate::channels::analysis(db, project)
        .channels
        .iter()
        .filter(|facts| facts.sound)
        .map(|facts| {
            let key = facts.key.as_deref().map(|key| qualified(lookup, key));
            let line = access
                .root
                .channel(&facts.born)
                .map(|line| line.written_who.clone());
            let who = match (&line, &key) {
                (Some(who), _) if who.is_empty() => "nobody".to_string(),
                (Some(who), _) => who
                    .iter()
                    .map(|who| format!("`{who}`"))
                    .collect::<Vec<_>>()
                    .join(", "),
                (None, Some(key)) => format!("whoever may read the `{key}`"),
                (None, None) => "nobody".to_string(),
            };
            ChannelRow {
                channel: facts.born.clone(),
                key,
                who,
                line,
            }
        })
        .collect();
    rows.sort_by(|a, b| a.channel.cmp(&b.channel));
    rows
}
