//! OAuth grants (area 11, "OAuth grants" to "Disconnecting"; chunk K12).
//!
//! A connection's credential may be a grant owned by one of the app's
//! records: `credential: OAuthGrant { owner: client_id: client_secret:
//! scopes: return_to: }`, for a package whose `provider.jadpo` gives its
//! `oauth:` addresses ([`crate::connections`] reads both where they are
//! written). This module holds each such connection to the rest of the
//! app: its owner an entity kept in a database, the tokens' key
//! `application { grants: { encryption_key: config.<name> } }`, a
//! `SigningKey` setting, and a browser session's `origin:`, the site the
//! provider sends the person back to. What it gives the routes, the
//! schema, the plan and the personal-data report is [`Grants`].

use jadpo_db::{Db, Project};
use jadpo_diag::{Diagnostic, Span, nearest, rule};
use jadpo_syntax::ast::{self, AstNode};

use crate::config::singletons;
use crate::tree::{self, node_span};
use crate::types::TypeView;

/// The keys `application { grants: }` takes.
pub const KEYS: [&str; 1] = ["encryption_key"];

/// The checked grants of the app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grants {
    /// The `SigningKey` setting `grants: { encryption_key: }` reads.
    pub key: Option<String>,
    /// Each connection whose credential is a grant and reads cleanly, in
    /// the order `connections:` lists them.
    pub connections: Vec<GrantConnection>,
    pub problems: Vec<Diagnostic>,
}

impl Grants {
    /// The connection called `name`, when its credential is a grant.
    pub fn connection(&self, name: &str) -> Option<&GrantConnection> {
        self.connections.iter().find(|found| found.name == name)
    }

    /// The stores grants are kept in, each once, in order.
    pub fn stores(&self) -> Vec<String> {
        let mut stores: Vec<String> = self
            .connections
            .iter()
            .map(|connection| connection.store.clone())
            .collect();
        stores.sort();
        stores.dedup();
        stores
    }

    /// The entities that own grants, each once, in order.
    pub fn owner_entities(&self) -> Vec<String> {
        let mut found: Vec<String> = self
            .connections
            .iter()
            .map(|connection| connection.owner.clone())
            .collect();
        found.sort();
        found.dedup();
        found
    }
}

/// One connection whose credential is a grant.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GrantConnection {
    pub name: String,
    /// Its package, `GoogleCalendar.v3`, and its folder.
    pub package: String,
    pub folder: String,
    /// The entity whose records own its grants, and the store its records
    /// and their grants are kept in.
    pub owner: String,
    pub store: String,
    /// The settings its client's id and secret are read from.
    pub client_id: String,
    pub client_secret: String,
    /// The scopes it asks the owner for, in the order written.
    pub scopes: Vec<String>,
    /// The path on the app's own site the callback redirects to.
    pub return_to: String,
    /// The provider's addresses, from its package's `oauth:`.
    pub authorize: String,
    pub token: String,
    pub revoke: Option<String>,
}

/// The app's grants and their problems.
#[salsa::tracked(returns(ref))]
pub fn grants(db: &dyn Db, project: Project) -> Grants {
    let mut out = Grants::default();
    let mut key_at: Option<Span> = None;
    for found in singletons(db, project, "application") {
        for (key, member) in tree::members(found.list.clone()) {
            if tree::name_text(&key).as_deref() != Some("grants") {
                continue;
            }
            key_at = Some(node_span(&found.path, key.syntax()));
            out.key = encryption_key(db, project, &found.path, &member, &mut out.problems);
        }
    }
    let identity = crate::identity::identity(db, project);
    let origin = identity
        .method(jadpo_std::AuthenticationMethod::BrowserSession)
        .is_some_and(|method| method.origin.is_some());
    let model = crate::data::data_model(db, project);
    let stores = crate::data::connections(db, project);
    for connection in &crate::connections::package_connections(db, project).connections {
        let Some(grant) = &connection.grant else {
            continue;
        };
        let at = Span::new(grant.at.0.clone(), grant.at.1, grant.at.2);
        let owner_at = Span::new(grant.owner_at.0.clone(), grant.owner_at.1, grant.owner_at.2);
        let mut ok = true;
        // The owner: an entity kept in a database, where its grants are
        // kept beside it (area 11, "Where grants are kept").
        let mut store = None;
        if let Some(owner) = &grant.owner {
            match model.entity(owner) {
                None => {
                    ok = false;
                    let near = nearest(owner, model.entities.iter().map(|e| e.name.as_str()));
                    let problem = Diagnostic::new(
                        &rule::CONNECTION_VALUE_INVALID,
                        format!("`{}`'s grant is owned by `{owner}`, which isn't an entity", connection.name),
                    )
                    .at(owner_at.clone(), "no such entity")
                    .reason("A grant belongs to one of the app's records, not to a session, so `owner:` names the entity whose records connect, such as `User` or `Organisation`.");
                    out.problems.push(match near {
                        Some(near) => problem
                            .next(format!("Write `owner: {near}`"))
                            .edit(owner_at.clone(), near),
                        None => problem
                            .next("Write `owner: <Entity>`, naming one of the app's entities"),
                    });
                }
                Some(entity) => {
                    let database = entity.store.as_deref().filter(|name| {
                        stores
                            .kind(name)
                            .is_some_and(crate::data::ConnectionKind::is_database)
                    });
                    match database {
                        Some(name) => store = Some(name.to_string()),
                        None => {
                            ok = false;
                            out.problems.push(
                                Diagnostic::new(
                                    &rule::CONNECTION_VALUE_INVALID,
                                    format!(
                                        "`{}`'s grants are owned by `{owner}`, which isn't kept in a database",
                                        connection.name
                                    ),
                                )
                                .at(owner_at.clone(), "not in a database")
                                .reason("The runtime keeps grants in `jadpo_grants` in the owner's store, as it keeps sessions, so they outlive every server and are found with their owner; a grant needs a database.")
                                .next(format!("Keep `{owner}` in a PostgreSQL store, or name an owner that is")),
                            );
                        }
                    }
                }
            }
        }
        // The provider's addresses are checked in its package.
        let oauth = connection.reach.oauth.as_ref();
        let authorize = oauth
            .and_then(|oauth| oauth.authorize.clone())
            .filter(|address| crate::packages::oauth_address(address));
        let token = oauth
            .and_then(|oauth| oauth.token.clone())
            .filter(|address| crate::packages::oauth_address(address));
        let revoke = oauth.and_then(|oauth| oauth.revoke.clone());
        if revoke
            .as_deref()
            .is_some_and(|address| !crate::packages::oauth_address(address))
        {
            ok = false;
        }
        if out.key.is_none() && key_at.is_none() {
            ok = false;
            out.problems.push(
                Diagnostic::new(
                    &rule::CONNECTION_KEY_MISSING,
                    format!(
                        "`{}`'s grant needs `application {{ grants: {{ encryption_key: }} }}`",
                        connection.name
                    ),
                )
                .at(at.clone(), "nothing to seal its tokens with")
                .reason("A grant's tokens act for its owner at the provider, so the runtime keeps them only encrypted, with a key read from secret configuration: a `SigningKey` setting, replaced through its `_PREVIOUS`.")
                .next("Declare `grant_encryption_key: SigningKey` in `config.jadpo`, and add `grants: { encryption_key: config.grant_encryption_key }` to `application { }`"),
            );
        }
        if !origin {
            ok = false;
            out.problems.push(
                Diagnostic::new(
                    &rule::SEMANTIC_AUTH_SETTING_REQUIRED,
                    format!(
                        "`{}`'s grant needs the browser session's `origin:`",
                        connection.name
                    ),
                )
                .at(at.clone(), "nowhere to come back to")
                .reason(format!(
                    "The provider sends the person back to `<origin>/connections/{}/callback`, the address registered with it, and on to `return_to:` on the same site, so the origin comes from configuration (Configuration), never from a request.",
                    connection.name
                ))
                .next("Declare `browser_session: { cookie: \"<name>\"  origin: config.<name> }` in `authentication { }`, `origin:` reading a `Url` setting"),
            );
        }
        let (
            Some(owner),
            Some(store),
            Some(client_id),
            Some(client_secret),
            Some(return_to),
            Some(authorize),
            Some(token),
            true,
        ) = (
            grant.owner.clone(),
            store,
            grant.client_id.clone(),
            grant.client_secret.clone(),
            grant.return_to.clone(),
            authorize,
            token,
            ok && !grant.scopes.is_empty(),
        )
        else {
            continue;
        };
        out.connections.push(GrantConnection {
            name: connection.name.clone(),
            package: connection.package.clone(),
            folder: connection.folder.clone(),
            owner,
            store,
            client_id,
            client_secret,
            scopes: grant.scopes.clone(),
            return_to,
            authorize,
            token,
            revoke,
        });
    }
    out
}

/// `grants: { encryption_key: config.<name> }`: the `SigningKey` setting
/// the tokens are sealed with.
fn encryption_key(
    db: &dyn Db,
    project: Project,
    path: &str,
    member: &ast::Member,
    out: &mut Vec<Diagnostic>,
) -> Option<String> {
    let declare = "Declare `grant_encryption_key: SigningKey` in `config.jadpo`, and write `grants: { encryption_key: config.grant_encryption_key }`";
    let reason = "A grant's tokens act for its owner at the provider, so they are kept encrypted with a key read only from secret configuration (Configuration): a `SigningKey` setting, read as `config.<name>`, replaced by moving the old value to the variable with `_PREVIOUS` after its name.";
    let span = node_span(path, member.syntax());
    let Some(block) = member.block() else {
        out.push(
            Diagnostic::new(&rule::CONNECTION_VALUE_INVALID, "`grants:` isn't a block")
                .at(span, "not a block")
                .reason(reason)
                .next(declare),
        );
        return None;
    };
    let mut setting = None;
    let mut given = false;
    for (key, entry) in tree::members(Some(block)) {
        let written = tree::name_text(&key).unwrap_or_default();
        let key_span = node_span(path, key.syntax());
        if written != "encryption_key" {
            let near = nearest(&written, KEYS.iter().copied());
            let problem = Diagnostic::new(
                &rule::CONNECTION_KEY_INVALID,
                format!("`grants:` has no key `{written}:`"),
            )
            .at(key_span.clone(), "not one of its keys")
            .reason(
                "`grants:` takes `encryption_key:`, the key every grant's tokens are sealed with.",
            );
            out.push(match near {
                Some(near) => problem
                    .next(format!("Use `{near}:` instead of `{written}:`"))
                    .edit(key_span, near),
                None => problem.next(format!("Remove `{written}:`")),
            });
            continue;
        }
        given = true;
        let value = entry.value();
        let value_span = value.as_ref().map_or_else(
            || node_span(path, entry.syntax()),
            |value| node_span(path, value.syntax()),
        );
        let read = value
            .as_ref()
            .and_then(tree::dotted)
            .filter(|(first, rest)| {
                tree::name_ref_text(first).as_deref() == Some("config") && rest.len() == 1
            })
            .and_then(|(_, rest)| rest.first().and_then(tree::name_ref_text));
        let Some(read) = read else {
            let literal = matches!(value, Some(ast::Expr::Literal(_)));
            let (message, label) = if literal {
                (
                    "A grant encryption key is written in the source",
                    "a secret in source",
                )
            } else {
                (
                    "`encryption_key:` doesn't read a setting",
                    "not `config.<name>`",
                )
            };
            out.push(
                Diagnostic::new(&rule::CONNECTION_VALUE_INVALID, message)
                    .at(value_span, label)
                    .reason(reason)
                    .next(declare),
            );
            continue;
        };
        let config = crate::config::config(db, project);
        if let Some(found) = config.setting(&read) {
            let lookup = crate::lookups::Lookup::new(db, project);
            if lookup.base_prim(&found.ty) != Some(jadpo_std::Builtin::SigningKey) {
                out.push(
                    Diagnostic::new(
                        &rule::CONNECTION_VALUE_INVALID,
                        format!("`encryption_key:` reads `{read}`, which isn't a `SigningKey`"),
                    )
                    .at(value_span, format!("`{read}` is `{}`", found.ty))
                    .reason(reason)
                    .next(format!("Declare `{read}: SigningKey` in `config.jadpo`")),
                );
                continue;
            }
        }
        setting = Some(read);
    }
    if !given {
        out.push(
            Diagnostic::new(
                &rule::CONNECTION_KEY_MISSING,
                "`grants:` doesn't give `encryption_key:`",
            )
            .at(span, "no `encryption_key:`")
            .reason(reason)
            .next(declare),
        );
    }
    setting
}
