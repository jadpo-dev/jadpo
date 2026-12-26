//! What the route table needs once every other part is numbered: the
//! keys and members its routes check, who signs in and with what, and
//! the rate limits its routes count.

use std::collections::HashMap;

use jadpo_db::{Db, Project};
use jadpo_graph::Key;
use jadpo_std::http::RouteTable;

use crate::{Types, bot_check_plan, deployable, policy, providers};

/// Gives each bulk email's unsubscribe its signing key, a route's bot
/// check its plan, and each tenant's flags route its member check.
pub(crate) fn finish_routes(
    db: &dyn Db,
    project: Project,
    types: &mut Types,
    routes: &mut RouteTable,
    numbering: &providers::Numbering,
    setting_number: &dyn Fn(&str) -> Option<u32>,
) {
    // A bulk email's unsubscribe checks its token against the key
    // `bulk: { signing_key: }` reads (chunk L2e).
    let bulk_key = jadpo_check::emails::settings(db, project)
        .bulk
        .as_ref()
        .and_then(|bulk| bulk.signing_key.as_deref())
        .and_then(setting_number);
    for route in &mut routes.routes {
        if let jadpo_std::http::Run::Unsubscribe { key, .. } = &mut route.run {
            *key = bulk_key;
        }
    }
    // How a route's bot check is made through its connection's package
    // (area 16, "Bot protection"; chunk C5), where a route is checked.
    if routes.routes.iter().any(|route| route.bot_check) {
        routes.bot_check = jadpo_check::bot_check::model(db, project)
            .as_ref()
            .and_then(|model| bot_check_plan(model, numbering, setting_number));
    }
    // `GET <prefix>/flags` answers a tenant's flags only to its
    // members (chunk B17).
    if jadpo_check::flags::flags(db, project)
        .flags
        .iter()
        .any(|flag| flag.client && flag.by_tenant)
    {
        // Its statement reads no JSON, so it numbers no JSON type.
        let no_json = std::cell::RefCell::new(Vec::new());
        let member = policy::tenant_member(db, project, types, &no_json);
        for route in &mut routes.routes {
            if let jadpo_std::http::Run::Flags { member: held, .. } = &mut route.run {
                held.clone_from(&member);
            }
        }
    }
}

/// Finishes who signs in, now `routes` carries it: a grant's tokens'
/// key, what a deployable serving no API of a method drops, who may make
/// a data request for someone else, and the action `on_first_sign_in:`
/// names.
pub(crate) fn finish_identity(
    db: &dyn Db,
    project: Project,
    routes: &mut RouteTable,
    gates: &HashMap<String, jadpo_std::policy::Gate>,
    pruning: Option<&deployable::Pruning<'_>>,
    callable_number: &dyn Fn(&Key) -> Option<u32>,
    setting_number: &dyn Fn(&str) -> Option<u32>,
) {
    // A grant's tokens are sealed with the key `grants: {
    // encryption_key: }` reads (chunk K12).
    if let Some(grants) = routes
        .identity
        .as_mut()
        .and_then(|identity| identity.grants.as_mut())
    {
        grants.encryption_key = jadpo_check::grants::grants(db, project)
            .key
            .as_deref()
            .and_then(setting_number);
    }
    // A deployable keeps a method's signing key only where an API it
    // serves takes that method, and the browser session's origin only
    // where one takes browser sessions, whose cookie writes it checks
    // and whose passkey and magic-link routes it serves (chunk 8.4c):
    // one serving none starts without them. Who signs in stays, for
    // the credentials an action issues.
    if pruning.is_some()
        && let Some(identity) = routes.identity.as_mut()
    {
        let taken = |method: jadpo_std::AuthenticationMethod| {
            routes.apis.iter().any(|api| api.methods.contains(&method))
        };
        identity.signing_keys.retain(|(method, _)| taken(*method));
        if !taken(jadpo_std::AuthenticationMethod::ExternalToken) {
            identity.external_token = None;
        }
        if !taken(jadpo_std::AuthenticationMethod::BrowserSession) {
            // A passkey's answer is checked against the origin, so a
            // route a person confirms with one keeps it (chunk R1).
            if !routes.routes.iter().any(|route| route.confirm) {
                identity.origin = None;
            }
            identity.providers = None;
        }
    }
    // Who may make a data request for someone else (area 15, "Made by
    // staff"), as its line under `actions:` says.
    if let Some(privacy) = routes
        .identity
        .as_mut()
        .and_then(|identity| identity.privacy.as_mut())
    {
        privacy.create_request = gates.get(jadpo_std::http::PRIVACY_CREATE_REQUEST).cloned();
    }
    // The action `on_first_sign_in:` names, by its callable's number
    // (area 8, "A person the app has not seen"), where a deployable
    // keeps it: one that serves no API redeems no link and signs no
    // external token in.
    if let Some(identity) = routes.identity.as_mut()
        && let Some(name) = &jadpo_check::identity::first_sign_in_action(db, project).0
    {
        let lookup = jadpo_check::lookups::Lookup::new(db, project);
        let number = jadpo_check::graph::declaration_key(&lookup, name)
            .filter(|key| {
                pruning.is_none_or(|pruning| {
                    pruning.keep.callables.contains(key)
                        || pruning
                            .keep
                            .serves
                            .iter()
                            .any(|api| api != jadpo_check::webhooks::DEFAULT_PREFIX)
                })
            })
            .and_then(|key| callable_number(&key));
        if let Some(magic) = identity.magic_links.as_mut() {
            magic.first_sign_in = number;
        }
        if let Some(first) = identity
            .external_token
            .as_mut()
            .and_then(|external| external.first_sign_in.as_mut())
        {
            first.action = number;
        }
        if let Some(providers) = identity.providers.as_mut() {
            providers.first_sign_in.action = number;
        }
    }
}

/// The store rate limits are counted in, numbered from every limit the
/// app writes, so a limit has one namespace in every deployable; each
/// keeps the bindings its own `routes` count, and those of the default
/// limits.
pub(crate) fn rate_limits(
    db: &dyn Db,
    project: Project,
    routes: &RouteTable,
) -> Option<jadpo_std::http::RateLimitStore> {
    jadpo_check::rate_limits::store_plan(db, project).map(|mut store| {
        let counted: Vec<jadpo_std::http::RateLimit> = routes
            .routes
            .iter()
            .filter_map(|route| route.rate_limit.as_ref()?.own().map(|own| own.limit))
            .chain(jadpo_std::http::COUNTED_LIMITS)
            .collect();
        store
            .bindings
            .retain(|binding| counted.contains(&binding.limit));
        store
    })
}
