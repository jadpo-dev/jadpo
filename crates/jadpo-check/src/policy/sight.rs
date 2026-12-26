//! Who may read an app's telemetry (area 16, "Who may read the
//! telemetry"; chunk O4): each role held across the whole application,
//! and what its holders may see, read from the app's own policy, which
//! the manifest protocol gives a monitoring product so that it needs no
//! permission system of its own.
//!
//! A role sees an action or a query that its policy lets it run on every
//! request, whatever records it is given: each create, read, update and
//! delete it reaches, in its own body and through what it calls, is
//! granted to the role by name, or to `Access.authenticated` or
//! `Access.public`, and its line under `actions:`, when it is listed, lets
//! the role in. A grant to a user field depends on the record, so it lets
//! no role in; and nothing reaching a tenant's records is seen, since
//! telemetry spans every tenant. A role sees a route that runs what it
//! sees. A role held in a record, a company's editor, sees nothing and
//! isn't listed: telemetry carries no record, so it would see every
//! company's requests.

use std::collections::BTreeSet;

use jadpo_db::{Db, Project};
use jadpo_graph::{Key, Kind};

use super::reach::{Reached, line_gate, reached};
use super::{Grant, LineGate, Policies};
use crate::deployables::Deployable;
use crate::lookups::Lookup;
use crate::types::{Def, TypeView};

/// One role and what its holders may see.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sight {
    /// `desk.StaffRole.admin`: the role enum, with its domain before it,
    /// and the value.
    pub role: String,
    /// The keys of the actions, queries and routes it sees, sorted.
    pub sees: Vec<String>,
}

/// A role held across the whole application: its membership entity and
/// its value.
struct Role<'a> {
    membership: &'a str,
    value: String,
}

impl Role<'_> {
    fn admitted(&self, grants: &[Grant]) -> bool {
        grants.iter().any(|grant| match grant {
            Grant::Public | Grant::Signed => true,
            Grant::Role {
                membership, role, ..
            } => membership == self.membership && *role == self.value,
            // A condition on the record or another record's grant lets a
            // role in to some records only, never to every one (chunk F6).
            Grant::Caller { .. } | Grant::System | Grant::When { .. } | Grant::Through { .. } => {
                false
            }
        })
    }

    fn gated(&self, gate: Option<LineGate>) -> bool {
        match gate {
            None | Some(LineGate::Anyone | LineGate::Signed | LineGate::Statements) => true,
            Some(LineGate::Roles(roles)) => roles
                .iter()
                .any(|(membership, role)| membership == self.membership && *role == self.value),
            Some(LineGate::Nobody) => false,
        }
    }

    /// Whether every effect `reached` names lets it in: none of a
    /// tenant's, and a field changed only when it is given aside.
    fn granted(&self, reached: &[Reached]) -> bool {
        reached
            .iter()
            .filter(|reached| !reached.may)
            .all(|reached| !reached.tenant && self.admitted(&reached.grants))
    }
}

/// Each role held across the whole application, in name order, and what
/// it sees of what `deployable` reaches (`reached`, its callables by key)
/// and the routes it serves.
pub fn sights(
    db: &dyn Db,
    project: Project,
    deployable: &Deployable,
    reached_keys: &BTreeSet<Key>,
) -> Vec<Sight> {
    let policies = Policies::new(db, project);
    let lookup = Lookup::new(db, project);
    let registry = crate::graph::registry(db, project);
    let mut roles: Vec<(String, Role<'_>)> = Vec::new();
    for membership in policies
        .memberships()
        .iter()
        .filter(|membership| membership.scope.is_none())
    {
        let Some(Def::Enum { variants }) = lookup.def(&membership.roles) else {
            continue;
        };
        let named = super::report::qualified_type(&lookup, &membership.roles);
        for variant in variants.iter() {
            roles.push((
                format!("{named}.{}", variant.name),
                Role {
                    membership: &membership.entity,
                    value: variant.name.clone(),
                },
            ));
        }
    }
    roles.sort_by(|a, b| a.0.cmp(&b.0));
    if roles.is_empty() {
        return Vec::new();
    }
    // Whether `role` may run the action or query `name` now.
    let runs = |role: &Role<'_>, name: &str, query: bool| -> bool {
        let (reach, any) = reached(db, project, &policies, name, query);
        let gate = if query {
            policies.root().query_gate(name, policies.memberships())
        } else {
            line_gate(db, project, name)
        };
        // An action listed nowhere that reaches nothing is refused to
        // every caller.
        if !any && gate.is_none() {
            return false;
        }
        role.gated(gate) && role.granted(&reach)
    };
    let callables: Vec<(&Key, String, bool)> = reached_keys
        .iter()
        .filter_map(|key| match key.kind() {
            Some(Kind::Action) => Some((key, registry.now_name(key), false)),
            Some(Kind::Query) => Some((key, registry.now_name(key), true)),
            _ => None,
        })
        .collect();
    let groups = crate::routes::groups(db, project);
    roles
        .into_iter()
        .map(|(named, role)| {
            let mut sees: BTreeSet<String> = BTreeSet::new();
            for (key, name, query) in &callables {
                if runs(&role, name, *query) {
                    sees.insert(key.as_str().to_string());
                }
            }
            for (group, route) in groups.routes() {
                // A socket the client only listens on runs nothing for a
                // message (chunk WS2b): only its hooks are run as its
                // caller.
                let listens = route.listens();
                if !deployable.serves(&group.api)
                    || route
                        .run
                        .as_ref()
                        .is_some_and(|run| run.generated.is_some())
                {
                    continue;
                }
                let run = match route.run.as_ref() {
                    None => None,
                    Some(run) if run.query => Some((run.name.clone(), true)),
                    Some(run) => match crate::graph::declaration_key(&lookup, &run.name) {
                        Some(key) => Some((registry.now_name(&key), false)),
                        None => continue,
                    },
                };
                let answered = route
                    .settle
                    .as_ref()
                    .is_none_or(|settle| runs(&role, &settle.answer.name, settle.answer.query));
                // A socket's `opened:` and `closed:` run as its caller too.
                let hooks = route.opened.iter().chain(route.closed.iter()).all(|hook| {
                    crate::graph::declaration_key(&lookup, &hook.name)
                        .is_some_and(|key| runs(&role, &registry.now_name(&key), false))
                });
                let ran = run
                    .as_ref()
                    .map_or(listens, |(run, query)| runs(&role, run, *query));
                if answered && hooks && ran {
                    sees.insert(route.key.as_str().to_string());
                }
            }
            Sight {
                role: named,
                sees: sees.into_iter().collect(),
            }
        })
        .collect()
}
