//! One OpenAPI 3.1 document per API (area 7, "OpenAPI"), written by `jadpo
//! check` into `build/openapi/<api>.json`: every route with its
//! placeholders, input, output and success status, the failures it can
//! reach under their statuses, the 400, 413, 429, 500 and 504 every route
//! can answer, the 422 of a route that takes input, the 503 of one that
//! uses a store, and on every route but a `GET` the `Idempotency-Key`
//! header (required when the API says so), described by what the route
//! keeps, with the 409 and 422 a key's repeat can answer where a key is
//! claimed, all with the `///` descriptions. Each route's responses come
//! from what it runs (chunk 4.9): what it can be refused, whether it uses
//! a store, and whether its response is kept for a repeat. Its
//! title is the application's name and its version the first 12 hex
//! digits of the SHA-256 of the API's record (area 18), so it changes
//! exactly when the record does and is never stored. Health (`/health/live`, `/health/ready`) is the runtime's own
//! and in no document. The sign-in methods the API accepts are its
//! security schemes (area 8; area 7, "Generated authentication routes in OpenAPI"): a route anyone may call
//! says `security: []`, and every other answers 401, 403 and 503 for the
//! ways signing in fails. With a revocation delay and service keys, an API
//! that accepts them lists the runtime's `POST /auth/exchange`, marked
//! `x-jadpo-generated` (area 7, "Generated authentication routes in OpenAPI"), and each API that serves its
//! document lists `GET <prefix>/openapi.json` the same way
//! ([`super::served`], chunk 7.2).
//!
//! The `x-jadpo` fields carry what plain OpenAPI lacks (area 7, chunk
//! 7.2), so area 11's importer makes an exact package from the document:
//! `x-jadpo-rate-limit` on every route, written or generated (area 16),
//! `x-jadpo-changes` on every operation (a route that runs an action
//! changes something), `x-jadpo-idempotency` on every operation that
//! reads an `Idempotency-Key` (the header, whether the API requires it,
//! what a key keeps, for how long, and the codes a key's repeat answers
//! with), `x-jadpo-failure` on each failure the application declares (its
//! `code` and `kind`) and `x-jadpo-constraints` on every field,
//! placeholder and output: its type and rules as the API record writes
//! them. Each
//! route's operation is tagged with its group, and the group's `///`
//! description is the tag's.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::{Db, Project};
use jadpo_graph::json::Value;
use jadpo_graph::{Base, Detail, Key, Section};
use jadpo_std::http::PrincipalKind;

use super::wire::{Wire, field_type, reference};
use super::{GroupModel, RouteModel, Segment, groups, routes_clean};
use crate::graph::{declaration_key, type_ref};
use crate::lookups::Lookup;

/// The responses every route shares, by status, with the code and message
/// each sends (area 7, "How failures reach the client").
const SHARED: [(&str, &str, &str, &str); 10] = [
    (
        "400",
        "InvalidRequest",
        "invalid_request",
        "The request can't be read: its path or query string isn't valid UTF-8, a header's value isn't printable ASCII, the body isn't JSON or isn't sent as `application/json`, or the `Idempotency-Key` header is missing where the API requires it or isn't 1 to 255 printable ASCII characters.",
    ),
    (
        "409",
        "IdempotencyKeyInFlight",
        "conflict",
        "A request with this `Idempotency-Key` is still running; retry once it has finished.",
    ),
    (
        "412",
        "PreconditionFailed",
        "precondition_failed",
        "The request sent `If-Match` or `If-Unmodified-Since`; Jadpo sends no entity tags or dates, so the condition can't hold and nothing ran. A change made from an old copy sends the record's version in the body instead.",
    ),
    (
        "413",
        "RequestTooLarge",
        "request_too_large",
        "The body is over 1 MB.",
    ),
    (
        "422",
        "InvalidInput",
        "invalid_input",
        "A field is missing, unknown or breaks a rule; each problem names the field and the rule, never the value.",
    ),
    (
        "422",
        "IdempotencyKeyReused",
        "idempotency_key_reused",
        "This `Idempotency-Key` was already used with a different request.",
    ),
    (
        "429",
        "RateLimited",
        "rate_limited",
        "Too many requests from this caller; wait as `Retry-After` says.",
    ),
    (
        "503",
        "Unavailable",
        "unavailable",
        "A store the route needs can't be reached, or kept changing under it; nothing was kept, so a retry runs again.",
    ),
    (
        "500",
        "InternalFault",
        "internal_fault",
        "The server failed to answer; the `request_id` traces it.",
    ),
    (
        "504",
        "DeadlineExceeded",
        "deadline_exceeded",
        "The route's deadline passed; nothing the request did was kept.",
    ),
];

/// When a refusal from signing in can answer a route.
#[derive(Clone, Copy, PartialEq, Eq)]
enum When {
    /// Every route that needs a caller.
    Always,
    /// A write, where the API accepts browser sessions.
    CookieWrite,
    /// Where the API accepts a method that signs users in.
    Users,
    /// Where the API accepts service keys.
    Services,
    /// A route that selects one kind of caller, where the API accepts a
    /// method that signs in the other.
    OtherKind,
    External,
}

/// What signing in can answer (area 8, "Failures"): each status, schema
/// name and code, its description, and when it answers.
const SIGN_IN: [(&str, &str, &str, &str, When); 10] = [
    (
        "401",
        "AuthenticationRequired",
        "authentication_required",
        "The request carries no credential.",
        When::Always,
    ),
    (
        "401",
        "InvalidCredentials",
        "invalid_credentials",
        "The credential is malformed, expired or unknown; a browser session's cookies are cleared.",
        When::Always,
    ),
    (
        "401",
        "AmbiguousCredentials",
        "ambiguous_credentials",
        "The request carries more than one credential, such as a cookie and a bearer token.",
        When::Always,
    ),
    (
        "403",
        "AccountDisabled",
        "user_disabled",
        "The signed-in user's record isn't active.",
        When::Users,
    ),
    (
        "403",
        "ServiceDisabled",
        "service_disabled",
        "The signed-in service's record isn't active.",
        When::Services,
    ),
    (
        "403",
        "CsrfRejected",
        "csrf_rejected",
        "A write that came with the session's cookie has no `Origin` naming this server, or no `X-Jadpo-CSRF` matching the session.",
        When::CookieWrite,
    ),
    (
        "403",
        "WrongKindOfCaller",
        "not_permitted",
        "A service called a route for users, or a user one for services.",
        When::OtherKind,
    ),
    (
        "503",
        "AuthenticationUnavailable",
        "authentication_unavailable",
        "The store sessions are kept in can't be reached.",
        When::Always,
    ),
    (
        "403",
        "ExternalSignInRefused",
        "sign_in_refused",
        "No provisioned active application user has this verified provider subject.",
        When::External,
    ),
    (
        "500",
        "AuthenticationMisconfigured",
        "authentication_misconfigured",
        "The configured issuer, discovery metadata or signing keys are invalid.",
        When::External,
    ),
];

/// The OpenAPI document of `api`, titled `title` at `version`; `None`
/// while a route has a problem or the API has no routes.
pub fn document(
    db: &dyn Db,
    project: Project,
    api: &str,
    title: &str,
    version: &str,
) -> Option<Value> {
    if !routes_clean(db, project) {
        return None;
    }
    let graph = crate::graph::graph(db, project);
    let lookup = Lookup::new(db, project);
    let groups = groups(db, project);
    let routes: Vec<(&GroupModel, &RouteModel)> = groups
        .routes()
        .filter(|(group, _)| group.api == api)
        .collect();
    let identity = crate::identity::identity(db, project);
    // The passkey and magic-link routes belong to the first API that
    // accepts browser sessions (area 8).
    let here = super::served::sign_in_api(db, project).as_deref() == Some(api);
    let passkeys = identity.passkeys().filter(|_| here);
    let magic_links = identity.magic_link_routes().filter(|_| here);
    let signs_in = here;
    let providers: &[crate::sign_in_providers::Provider] =
        if here { &identity.providers } else { &[] };
    // An OAuth provider's endpoints, at the same origin (area 8, "Acting
    // as an OAuth provider").
    let oauth = here && identity.oauth().is_some();
    let webhooks = crate::webhooks::declared_in(db, project, api);
    // A bulk email's unsubscribe (chunk L2e).
    let unsubscribe = super::served::unsubscribe_api(db, project).as_deref() == Some(api);
    // Each grant's routes, in the same API as sign-in (chunk K12).
    let grants: &[crate::grants::GrantConnection] =
        if super::served::grants_api(db, project).as_deref() == Some(api) {
            &crate::grants::grants(db, project).connections
        } else {
            &[]
        };
    // Jadpo's own magic-link and data requests are checked for bots once
    // `bot_check:` names a connection (area 16; chunk C5).
    let bot_check = crate::bot_check::settings(db, project).connection.is_some();
    if routes.is_empty()
        && passkeys.is_none()
        && magic_links.is_none()
        && providers.is_empty()
        && !oauth
        && grants.is_empty()
        && webhooks.is_empty()
        && !unsubscribe
    {
        return None;
    }
    let wire = Wire {
        graph,
        locales: crate::locales::locales(db, project).plan.as_ref(),
    };
    let declared = super::api_table(db, project).get(api);
    let required = declared.is_some_and(|api| api.idempotency == jadpo_std::Idempotency::Required);
    // The methods it accepts: its own list, or every declared one.
    let methods = super::apis::accepted_methods(db, project, api);
    let mut refs: BTreeSet<Key> = BTreeSet::new();
    let mut failure_schemas: BTreeMap<String, Value> = BTreeMap::new();
    let mut paths: BTreeMap<String, Value> = BTreeMap::new();
    let mut tags: BTreeMap<String, Option<String>> = BTreeMap::new();
    for (group, route) in &routes {
        let facts = facts(db, project, &lookup, route);
        let mut operation = if route.socket {
            // The channel it hears, by its wire name and its message's
            // type (chunk WS2).
            let heard = route.subscribe.as_ref().and_then(|subscribe| {
                let facts = crate::channels::analysis(db, project).get(&subscribe.channel)?;
                Some((facts.wire_name.clone(), facts.message.clone()?))
            });
            socket_operation(
                &wire,
                &lookup,
                (route, heard),
                &methods,
                &mut refs,
                &mut failure_schemas,
            )
        } else {
            operation(
                &wire,
                &lookup,
                route,
                required,
                &facts,
                &methods,
                &mut refs,
                &mut failure_schemas,
            )
        };
        if !route.authentication.needs_caller() {
            operation.set("security", Vec::<Value>::new());
        }
        // What it's limited to (area 16, "What a client sees").
        let limited = super::limit::shown(super::api_table(db, project), group, route);
        operation.set("x-jadpo-rate-limit", limit_extension(&limited));
        operation.set("tags", vec![Value::from(group.name.as_str())]);
        tags.entry(group.name.clone())
            .or_insert_with(|| group.doc.clone());
        let entry = paths.entry(route.path()).or_insert_with(Value::object);
        entry.set(&route.method.word().to_ascii_lowercase(), operation);
        // Its `…/confirmation`, which the runtime answers (area 8).
        if route.confirm {
            let mut confirmation = confirmation_operation(
                &wire,
                &lookup,
                route,
                &methods,
                &mut refs,
                &mut failure_schemas,
            );
            confirmation.set("tags", vec![Value::from(group.name.as_str())]);
            let entry = paths
                .entry(super::generated::confirmation_path(route))
                .or_insert_with(Value::object);
            confirmation.set(
                "x-jadpo-rate-limit",
                limit_extension(&generated(route.authentication)),
            );
            entry.set(
                &jadpo_std::http::confirmation_method(route.method)
                    .word()
                    .to_ascii_lowercase(),
                confirmation,
            );
        }
    }
    // Its own document (area 7, "OpenAPI").
    if let Some(served) = super::served::served_by(db, project, api) {
        let entry = paths.entry(served.path()).or_insert_with(Value::object);
        let mut operation = served_operation(&served, &methods, &mut failure_schemas);
        operation.set(
            "x-jadpo-rate-limit",
            limit_extension(&generated(served.authentication)),
        );
        entry.set("get", operation);
    }
    // Its flags (area 16; chunk B10).
    if let Some(served) = super::served::flags_served_by(db, project, api) {
        let entry = paths.entry(served.path()).or_insert_with(Value::object);
        let mut operation = flags_operation(
            crate::flags::flags(db, project),
            &served,
            &methods,
            &mut failure_schemas,
        );
        operation.set(
            "x-jadpo-rate-limit",
            limit_extension(&generated(served.authentication)),
        );
        entry.set("get", operation);
    }
    let exchange =
        identity.exchanges() && methods.contains(&jadpo_std::AuthenticationMethod::ServiceKey);
    if exchange {
        let entry = paths
            .entry(format!("/{}", jadpo_std::http::EXCHANGE_PATH.join("/")))
            .or_insert_with(Value::object);
        let mut operation = exchange_operation(&methods, &mut failure_schemas);
        operation.set(
            "x-jadpo-rate-limit",
            limit_extension(&generated(jadpo_std::http::Authentication::Required)),
        );
        entry.set("post", operation);
    }
    for webhook in &webhooks {
        let entry = paths.entry(webhook.path()).or_insert_with(Value::object);
        let mut operation = webhook_operation(webhook, &mut failure_schemas);
        operation.set(
            "x-jadpo-rate-limit",
            limit_extension(&generated(jadpo_std::http::Authentication::Public)),
        );
        entry.set("post", operation);
    }
    if let Some(passkey) = passkeys {
        for step in jadpo_std::http::PasskeyStep::ALL {
            let path: String = step
                .segments(&passkey.path)
                .iter()
                .map(|text| format!("/{text}"))
                .collect();
            let entry = paths.entry(path).or_insert_with(Value::object);
            let mut operation = passkey_operation(step, &methods, &mut failure_schemas);
            operation.set(
                "x-jadpo-rate-limit",
                limit_extension(&generated(step.authentication())),
            );
            entry.set(&step.method().word().to_ascii_lowercase(), operation);
        }
    }
    if let Some(magic) = magic_links {
        let api_tokens = identity.built(jadpo_std::AuthenticationMethod::ApiToken);
        for step in jadpo_std::http::MagicLinkStep::ALL {
            if step == jadpo_std::http::MagicLinkStep::Redeem && !api_tokens {
                continue;
            }
            let path: String = step
                .segments(&magic.path)
                .iter()
                .map(|text| format!("/{text}"))
                .collect();
            let entry = paths.entry(path).or_insert_with(Value::object);
            let mut operation = magic_link_operation(step, &mut failure_schemas);
            if step == jadpo_std::http::MagicLinkStep::Request && bot_check {
                bot_checked(&mut operation, &mut failure_schemas);
            }
            operation.set(
                "x-jadpo-rate-limit",
                limit_extension(&super::limit::magic_link(step, magic)),
            );
            entry.set(&step.method().word().to_ascii_lowercase(), operation);
        }
    }
    if unsubscribe {
        let entry = paths
            .entry(format!("/{}", jadpo_std::email::UNSUBSCRIBE_PATH.join("/")))
            .or_insert_with(Value::object);
        let mut operation = unsubscribe_operation(&mut failure_schemas);
        operation.set(
            "x-jadpo-rate-limit",
            limit_extension(&generated(jadpo_std::http::Authentication::Public)),
        );
        entry.set("post", operation);
    }
    let privacy = crate::privacy::privacy(db, project);
    if privacy.routes() && signs_in {
        for step in jadpo_std::http::PrivacyStep::ALL {
            if !step.self_service() || privacy.self_service.is_some() {
                let path: String = step
                    .segments(&privacy.path)
                    .iter()
                    .map(|text| format!("/{text}"))
                    .collect();
                let entry = paths.entry(path).or_insert_with(Value::object);
                let mut operation = privacy_operation(step, &mut failure_schemas);
                if step == jadpo_std::http::PrivacyStep::Request && bot_check {
                    bot_checked(&mut operation, &mut failure_schemas);
                }
                operation.set(
                    "x-jadpo-rate-limit",
                    limit_extension(&super::limit::privacy(step)),
                );
                entry.set(&step.method().word().to_ascii_lowercase(), operation);
            }
        }
    }
    for provider in providers {
        for step in jadpo_std::http::ProviderStep::ALL {
            let path: String = step
                .segments(&provider.name)
                .iter()
                .map(|text| format!("/{text}"))
                .collect();
            let entry = paths.entry(path).or_insert_with(Value::object);
            let mut operation = provider_operation(&provider.name, step, &mut failure_schemas);
            operation.set(
                "x-jadpo-rate-limit",
                limit_extension(&generated(step.authentication())),
            );
            entry.set(&step.method().word().to_ascii_lowercase(), operation);
        }
    }
    if oauth {
        for step in jadpo_std::oauth::OAuthStep::served(crate::tools::serves_tools(db, project)) {
            let entry = paths.entry(step.path()).or_insert_with(Value::object);
            let mut operation = oauth_operation(step);
            operation.set(
                "x-jadpo-rate-limit",
                limit_extension(&generated(step.authentication())),
            );
            entry.set(&step.method().word().to_ascii_lowercase(), operation);
        }
    }
    for grant in grants {
        for step in jadpo_std::http::GrantStep::ALL {
            let path: String = step
                .segments(&grant.name)
                .iter()
                .map(|text| format!("/{text}"))
                .collect();
            let entry = paths.entry(path).or_insert_with(Value::object);
            let mut operation = grant_operation(&grant.name, step, &mut failure_schemas);
            operation.set(
                "x-jadpo-rate-limit",
                limit_extension(&generated(step.authentication())),
            );
            entry.set(&step.method().word().to_ascii_lowercase(), operation);
        }
    }
    // Each store of files' own addresses, which any API's clients may be
    // given (area 16, "Uploading" and "Downloading").
    for store in crate::data::connections(db, project).files() {
        for address in jadpo_std::files::FileAddress::ALL {
            let entry = paths
                .entry(address.path(&store))
                .or_insert_with(Value::object);
            let mut operation = file_operation(address, &store, &mut failure_schemas);
            operation.set(
                "x-jadpo-rate-limit",
                limit_extension(&generated(jadpo_std::http::Authentication::Public)),
            );
            entry.set(&address.method().word().to_ascii_lowercase(), operation);
        }
    }

    // The public events the app publishes (area 7, "The `x-jadpo`
    // fields"; area 12, "Where events travel"), each by the type it is
    // named by outside, with its payload's schema.
    let published = published_events(db, project, &wire, &mut refs);
    // Every object and enum the routes name, until none is new.
    let mut schemas: BTreeMap<String, Value> = BTreeMap::new();
    let mut done: BTreeSet<Key> = BTreeSet::new();
    while let Some(key) = refs.iter().find(|key| !done.contains(*key)).cloned() {
        done.insert(key.clone());
        let name = wire.name(&key);
        let schema = component_schema(&wire, &key, &mut refs);
        schemas.insert(name, schema);
    }
    if exchange {
        schemas.insert(
            jadpo_std::http::EXCHANGED_TOKEN.to_string(),
            exchanged_schema(),
        );
    }
    if passkeys.is_some() {
        schemas.insert(
            jadpo_std::http::PASSKEY_VIEW.to_string(),
            passkey_view_schema(),
        );
    }
    for (_, name, code, description) in SHARED {
        schemas.insert(
            name.to_string(),
            envelope(code, description, problems_details(code)),
        );
    }
    schemas.extend(failure_schemas);

    let mut responses = Value::object();
    for (_, name, _, description) in SHARED {
        responses.set(name, response(description, Some(reference(name))));
    }

    let mut info = Value::object();
    info.set("title", title);
    info.set("version", version);
    let mut components = Value::object();
    components.set("schemas", Value::Object(schemas));
    components.set("responses", responses);
    let mut security = Vec::new();
    let mut schemes = Value::object();
    for method in &methods {
        let bearer = match method {
            jadpo_std::AuthenticationMethod::ApiToken => Some(
                "An API token, `jadpo_token_` and 64 hexadecimal digits, which a route whose action calls `sessions.issue_token` gives once.",
            ),
            jadpo_std::AuthenticationMethod::ExternalToken => Some(
                "A signed JWT from the configured issuer, checked against its published keys and the configured audience. Its subject resolves an active application user on every request; provider profile claims grant no authority.",
            ),
            jadpo_std::AuthenticationMethod::ServiceKey => Some(
                "A service key, `jadpo_key_` and 64 hexadecimal digits, which a route whose action calls `issue_key` gives once.",
            ),
            jadpo_std::AuthenticationMethod::OauthToken => Some(
                "An OAuth access token, `jadpo_oauth_` and 64 hexadecimal digits, which `/oauth/token` gives a client a person allowed, for an hour. It acts for that person, narrowed to the scopes they allowed.",
            ),
            _ => None,
        };
        if let Some(description) = bearer.filter(|_| identity.built(*method)) {
            let mut scheme = Value::object();
            scheme.set("type", "http");
            scheme.set("scheme", "bearer");
            if *method == jadpo_std::AuthenticationMethod::ExternalToken {
                scheme.set("bearerFormat", "JWT");
            }
            scheme.set("description", description);
            schemes.set(method.name(), scheme);
            let mut requirement = Value::object();
            requirement.set(method.name(), Vec::<Value>::new());
            security.push(requirement);
        }
        if *method == jadpo_std::AuthenticationMethod::BrowserSession
            && let Some(cookie) = identity.cookie()
        {
            let configured = identity
                .method(jadpo_std::AuthenticationMethod::BrowserSession)
                .is_some_and(|method| method.origin.is_some());
            let mut scheme = Value::object();
            scheme.set("type", "apiKey");
            scheme.set("in", "cookie");
            scheme.set("name", cookie);
            scheme.set(
                "description",
                format!(
                    "A browser session, which a route whose action calls `sessions.start` begins. A write also sends `X-Jadpo-CSRF` with the token from the `{cookie}_csrf` cookie, and an `Origin` {}.",
                    if configured {
                        "that is the application's configured origin"
                    } else {
                        "naming this server"
                    }
                ),
            );
            schemes.set(method.name(), scheme);
            let mut requirement = Value::object();
            requirement.set(method.name(), Vec::<Value>::new());
            security.push(requirement);
        }
    }
    if !security.is_empty() {
        components.set("securitySchemes", schemes);
    }
    let mut out = Value::object();
    out.set("openapi", "3.1.0");
    out.set("info", info);
    out.set_some("security", security);
    out.set("paths", Value::Object(paths));
    out.set("components", components);
    let tags: Vec<Value> = tags
        .into_iter()
        .map(|(name, doc)| {
            let mut tag = Value::object();
            tag.set("name", name.as_str());
            tag.set_some("description", doc.as_deref());
            tag
        })
        .collect();
    out.set_some("tags", tags);
    if let Some(published) = published {
        out.set("x-jadpo-events", published);
    }
    Some(out)
}

/// `x-jadpo-events`: how each event the app publishes is signed, Standard
/// Webhooks' scheme, and each one by the type it is named by outside,
/// its payload's schema a component; `None` when the app publishes none.
/// An audit entry, the runtime's own event, has no component of its own.
fn published_events(
    db: &dyn Db,
    project: Project,
    wire: &Wire<'_>,
    refs: &mut BTreeSet<Key>,
) -> Option<Value> {
    let publishing = crate::published::publishing(db, project);
    let mut events: BTreeMap<String, Value> = BTreeMap::new();
    for event in publishing
        .list
        .iter()
        .flat_map(|published| &published.events)
    {
        if event.key.as_str() == jadpo_std::audit::AUDIT_EVENT_KEY {
            events.insert(event.type_name.clone(), Value::object());
            continue;
        }
        refs.insert(event.key.clone());
        events.insert(event.type_name.clone(), reference(&wire.name(&event.key)));
    }
    // And each one the addresses customers register receive, signed the
    // same way (area 16, "Outgoing webhooks"; chunk C1b).
    for entity in &crate::outgoing::webhooks(db, project).entities {
        for event in &entity.events {
            refs.insert(event.key.clone());
            events.insert(event.type_name.clone(), reference(&wire.name(&event.key)));
        }
    }
    if events.is_empty() {
        return None;
    }
    let mut out = Value::object();
    out.set("signature", "standard_webhooks");
    out.set("events", Value::Object(events));
    Some(out)
}

/// The runtime's `GET <prefix>/openapi.json` (area 7, "OpenAPI"): this
/// document, under the API's own default authentication.
/// `x-jadpo-rate-limit`: what a route is limited to (area 7, "The
/// `x-jadpo` fields").
/// A route whose limits are off (`rate_limit: none`, area 16) says `"none"`.
fn limit_extension(shown: &super::limit::Shown) -> Value {
    let Some(limit) = shown.limit else {
        return Value::from(super::limit::NONE);
    };
    let mut out = Value::object();
    out.set("requests", i64::from(limit.limit.requests));
    out.set("within", super::limit::within(limit.limit));
    out.set("by", limit.by.name());
    if !shown.also.is_empty() {
        let also = shown
            .also
            .iter()
            .map(|also| {
                let mut one = Value::object();
                one.set("requests", i64::from(also.limit.requests));
                one.set("within", super::limit::within(also.limit));
                one.set("by", "email");
                if let Some(counts) = also.counts {
                    one.set("counts", counts);
                }
                one
            })
            .collect::<Vec<_>>();
        out.set("also", also);
    }
    out
}

/// What a route the runtime answers, with no limits beyond the defaults
/// for who may call it, is limited to.
fn generated(authentication: jadpo_std::http::Authentication) -> super::limit::Shown {
    super::limit::generated(authentication, Vec::new())
}

/// A store of files' own address (area 16, "Uploading" and "Downloading").
fn file_operation(
    address: jadpo_std::files::FileAddress,
    store: &str,
    failure_schemas: &mut BTreeMap<String, Value>,
) -> Value {
    use jadpo_std::files::FileAddress as A;
    let mut out = Value::object();
    out.set(
        "operationId",
        format!(
            "{}_{}_{}",
            address.method().word().to_ascii_lowercase(),
            store.replace(['-', '.'], "_"),
            address.label().replace(' ', "_"),
        ),
    );
    out.set(
        "description",
        match address {
            A::Upload => "Keeps the file a slot's address was given for, once; an ordinary create or update attaches it by the slot's token.",
            A::UploadPart => "Keeps one part of a large file a slot's address was given for; a part may be sent again.",
            A::Download => "Answers with the file a signed link names.",
        },
    );
    out.set("x-jadpo-generated", true);
    out.set("x-jadpo-changes", address != A::Download);
    out.set("security", Vec::<Value>::new());
    let parameter = |name: &str, description: &str| {
        let mut one = Value::object();
        one.set("name", name);
        one.set("in", "path");
        one.set("required", true);
        one.set("description", description);
        let mut schema = Value::object();
        schema.set("type", "string");
        one.set("schema", schema);
        one
    };
    out.set(
        "parameters",
        match address {
            A::Upload => vec![parameter("token", "The token the slot gave.")],
            A::UploadPart => vec![
                parameter("token", "The token the slot gave."),
                parameter("part", "The part's number, from 1."),
            ],
            A::Download => vec![parameter("link", "The signed link the file's value gave.")],
        },
    );
    let bytes = || {
        let mut schema = Value::object();
        schema.set("type", "string");
        schema.set("contentEncoding", "binary");
        let mut media = Value::object();
        media.set("schema", schema);
        let mut content = Value::object();
        content.set("application/octet-stream", media);
        content
    };
    let mut responses = Value::object();
    if address == A::Download {
        let mut ok = Value::object();
        ok.set("description", "The file.");
        ok.set("content", bytes());
        responses.set("200", ok);
    } else {
        let mut body = Value::object();
        body.set("required", true);
        body.set("content", bytes());
        out.set("requestBody", body);
        let mut kept = Value::object();
        kept.set("description", "The file is kept.");
        responses.set("204", kept);
    }
    let mut failures: Vec<(&str, &str, &str, &str)> = vec![
        (
            "403",
            "FileLinkInvalid",
            "link_invalid",
            "The link or address has been changed, or isn't for this store.",
        ),
        (
            "403",
            "FileLinkExpired",
            "link_expired",
            "The link or address has expired.",
        ),
    ];
    if address == A::Download {
        failures.push((
            "404",
            "FileNotFound",
            "file_not_found",
            "The file no longer exists.",
        ));
    } else {
        failures.extend([
            (
                "409",
                "UploadAlreadySent",
                "upload_already_sent",
                "A file has already been sent to this slot.",
            ),
            (
                "413",
                "FileTooLarge",
                "file_too_large",
                "This file is over the size this slot takes.",
            ),
            (
                "415",
                "FileTypeRefused",
                "file_type_refused",
                "This file isn't a type this slot takes.",
            ),
            (
                "503",
                "StorageFull",
                "storage_full",
                "There is no room to keep this file.",
            ),
        ]);
    }
    let mut by_status: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    for (status, name, code, description) in failures {
        failure_schemas.insert(name.to_string(), envelope(code, description, None));
        by_status.entry(status).or_default().push((code, name));
    }
    for (status, mut failures) in by_status {
        failures.sort();
        let mut schemas: Vec<Value> = failures.iter().map(|(_, name)| reference(name)).collect();
        let codes: Vec<String> = failures
            .iter()
            .map(|(code, _)| format!("`{code}`"))
            .collect();
        let schema = if schemas.len() == 1 {
            schemas.remove(0)
        } else {
            let mut any = Value::object();
            any.set("oneOf", schemas);
            any
        };
        responses.set(
            status,
            response(
                &format!("Fails with {}.", crate::and_list(&codes)),
                Some(schema),
            ),
        );
    }
    responses.set("429", shared_response("RateLimited"));
    responses.set("500", shared_response("InternalFault"));
    out.set("responses", responses);
    out
}

fn served_operation(
    served: &super::served::Served,
    methods: &[jadpo_std::AuthenticationMethod],
    failure_schemas: &mut BTreeMap<String, Value>,
) -> Value {
    let mut document = Value::object();
    document.set("type", "object");
    document.set("description", "An OpenAPI 3.1 document.");
    generated_get(
        served,
        methods,
        failure_schemas,
        "This document: the API's routes, what each takes and answers with, and how clients sign in.",
        response("This document.", Some(document)),
    )
}

/// The runtime's `GET <prefix>/flags` (area 16, "Flags in browsers and
/// apps"; chunk B10): each `client: true` flag by name, worked out for the
/// caller, a `Bool` as a boolean and an enum as its variant's name.
fn flags_operation(
    flags: &crate::flags::Flags,
    served: &super::served::Served,
    methods: &[jadpo_std::AuthenticationMethod],
    failure_schemas: &mut BTreeMap<String, Value>,
) -> Value {
    let mut schema = Value::object();
    schema.set("type", "object");
    let mut properties = Value::object();
    let mut required = Vec::new();
    for flag in flags.flags.iter().filter(|flag| flag.client) {
        let mut property = Value::object();
        match &flag.enum_type {
            None => property.set("type", "boolean"),
            Some(_) => {
                property.set("type", "string");
                property.set(
                    "enum",
                    flag.values
                        .iter()
                        .map(|value| Value::from(value.as_str()))
                        .collect::<Vec<_>>(),
                );
            }
        }
        // A tenant's flag is answered only for `?tenant=` to its members
        // (chunk B17).
        if flag.by_tenant {
            property.set(
                "description",
                "Decided by tenant: answered for the tenant `tenant` names, to a member of it, and left out otherwise.",
            );
        } else {
            required.push(Value::from(flag.name.as_str()));
        }
        properties.set(&flag.name, property);
    }
    schema.set("properties", properties);
    schema.set("required", required);
    schema.set("additionalProperties", false);
    let mut operation = generated_get(
        served,
        methods,
        failure_schemas,
        "The flags with `client: true`, each worked out for the caller as the server works it out.",
        response("Each flag's value for the caller.", Some(schema)),
    );
    if flags.flags.iter().any(|flag| flag.client && flag.by_tenant) {
        let mut uuid = Value::object();
        uuid.set("type", "string");
        uuid.set("format", "uuid");
        let mut tenant = Value::object();
        tenant.set("name", "tenant");
        tenant.set("in", "query");
        tenant.set("required", false);
        tenant.set(
            "description",
            "The tenant whose flags decided by tenant are answered, when the caller is a member of it.",
        );
        tenant.set("schema", uuid);
        operation.set("parameters", vec![tenant]);
    }
    operation
}

/// A `GET` the runtime answers itself under the API's own default
/// authentication: `description` and its `200` answer, `ok`.
fn generated_get(
    served: &super::served::Served,
    methods: &[jadpo_std::AuthenticationMethod],
    failure_schemas: &mut BTreeMap<String, Value>,
    description: &str,
    ok: Value,
) -> Value {
    use jadpo_std::AuthenticationMethod as M;
    let mut out = Value::object();
    out.set(
        "operationId",
        format!(
            "get_{}",
            served
                .segments
                .iter()
                .map(|segment| segment.replace(['-', '.'], "_"))
                .collect::<Vec<_>>()
                .join("_")
        ),
    );
    out.set("description", description);
    out.set("x-jadpo-generated", true);
    out.set("x-jadpo-changes", false);
    let mut responses = Value::object();
    responses.set("200", ok);
    if served.authentication.needs_caller() {
        let users = methods.iter().any(|method| {
            matches!(
                method,
                M::BrowserSession | M::ApiToken | M::ExternalToken | M::OauthToken
            )
        });
        let services = methods.contains(&M::ServiceKey);
        let mut by_status: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
        for (status, name, code, description, when) in SIGN_IN {
            let answers = match when {
                When::Always => true,
                When::External => methods.contains(&M::ExternalToken),
                When::Users => users,
                When::Services => services,
                When::CookieWrite | When::OtherKind => false,
            };
            if !answers {
                continue;
            }
            failure_schemas.insert(name.to_string(), envelope(code, description, None));
            by_status.entry(status).or_default().push((code, name));
        }
        for (status, mut failures) in by_status {
            failures.sort();
            let mut schemas: Vec<Value> =
                failures.iter().map(|(_, name)| reference(name)).collect();
            let codes: Vec<String> = failures
                .iter()
                .map(|(code, _)| format!("`{code}`"))
                .collect();
            let schema = if schemas.len() == 1 {
                schemas.remove(0)
            } else {
                let mut any = Value::object();
                any.set("oneOf", schemas);
                any
            };
            responses.set(
                status,
                response(
                    &format!("Fails with {}.", crate::and_list(&codes)),
                    Some(schema),
                ),
            );
        }
    } else {
        out.set("security", Vec::<Value>::new());
    }
    responses.set("400", shared_response("InvalidRequest"));
    responses.set("412", shared_response("PreconditionFailed"));
    responses.set("413", shared_response("RequestTooLarge"));
    responses.set("422", shared_response("InvalidInput"));
    responses.set("429", shared_response("RateLimited"));
    responses.set("500", shared_response("InternalFault"));
    responses.set("504", shared_response("DeadlineExceeded"));
    out.set("responses", responses);
    out
}

/// A connection's generated webhook (area 11, "Receiving from outside";
/// chunk 7.7): the provider's JSON body, checked by its signature and kept
/// for the app's subscribers, answered with no content.
fn webhook_operation(
    webhook: &crate::webhooks::WebhookModel,
    failure_schemas: &mut BTreeMap<String, Value>,
) -> Value {
    let mut out = Value::object();
    out.set(
        "operationId",
        format!(
            "post_{}",
            webhook
                .segments
                .iter()
                .map(|segment| segment.replace(['-', '.'], "_"))
                .collect::<Vec<_>>()
                .join("_")
        ),
    );
    out.set(
        "description",
        format!(
            "Receives `{}`'s webhooks from its provider: each checked by its signature, a repeat of an event already received answered alike, and each event its package declares kept for the app's subscribers.",
            webhook.package
        ),
    );
    out.set("x-jadpo-generated", true);
    out.set("x-jadpo-changes", true);
    out.set("security", Vec::<Value>::new());
    let mut object = Value::object();
    object.set("type", "object");
    let mut json = Value::object();
    json.set("schema", object);
    let mut content = Value::object();
    content.set("application/json", json);
    let mut body = Value::object();
    body.set("required", true);
    body.set("content", content);
    out.set("requestBody", body);
    let mut responses = Value::object();
    let mut received = Value::object();
    received.set("description", "Received.");
    responses.set("204", received);
    failure_schemas.insert(
        "SignatureMismatch".to_string(),
        envelope(
            "unauthenticated",
            "The webhook's signature doesn't match, or it was signed more than five minutes ago.",
            None,
        ),
    );
    responses.set("400", shared_response("InvalidRequest"));
    responses.set(
        "401",
        response(
            "Fails with `unauthenticated`.",
            Some(reference("SignatureMismatch")),
        ),
    );
    responses.set("413", shared_response("RequestTooLarge"));
    responses.set("422", shared_response("InvalidInput"));
    responses.set("429", shared_response("RateLimited"));
    responses.set("500", shared_response("InternalFault"));
    responses.set("503", shared_response("Unavailable"));
    out.set("responses", responses);
    out
}

/// `x-jadpo-idempotency` (area 7, chunk 7.2): how an operation that reads
/// an `Idempotency-Key` treats one, so a client, and area 11's importer,
/// knows whether repeating it under the same key is safe.
fn idempotency_extension(required: bool, keys: Keys) -> Value {
    let mut out = Value::object();
    out.set("header", "Idempotency-Key");
    out.set("required", required);
    out.set(
        "keeps",
        match keys {
            Keys::Kept => "response",
            Keys::Claimed => "request",
            Keys::Nothing | Keys::Derived => "nothing",
        },
    );
    out.set(
        "window",
        jadpo_std::Dur {
            millis: i128::from(jadpo_std::http::IDEMPOTENCY_KEEP_MS),
        }
        .to_string(),
    );
    out.set("max_length", jadpo_std::http::IDEMPOTENCY_KEY_MAX);
    out.set("in_use", "conflict");
    out.set("reused", "idempotency_key_reused");
    out
}

/// The runtime's `POST /auth/exchange` (area 8, "Ways to sign in"): a
/// service key in, a short-lived token out, with what signing in with the
/// key can answer.
fn exchange_operation(
    methods: &[jadpo_std::AuthenticationMethod],
    failure_schemas: &mut BTreeMap<String, Value>,
) -> Value {
    use jadpo_std::AuthenticationMethod as M;
    let mut out = Value::object();
    out.set("operationId", "post_auth_exchange");
    out.set(
        "description",
        "Trades the service key the request signs in with for a token that signs the service in without a read until it expires, within the application's revocation delay; once it has, exchange the key again.",
    );
    out.set("x-jadpo-generated", true);
    // It keeps nothing: the key's read signed its token.
    out.set("x-jadpo-changes", false);
    let mut requirement = Value::object();
    requirement.set(M::ServiceKey.name(), Vec::<Value>::new());
    out.set("security", vec![requirement]);
    let mut responses = Value::object();
    let mut json = Value::object();
    json.set("schema", reference(jadpo_std::http::EXCHANGED_TOKEN));
    let mut content = Value::object();
    content.set("application/json", json);
    let mut success = Value::object();
    success.set("description", "The token, and when it expires.");
    success.set("content", content);
    responses.set("200", success);
    let users = methods.iter().any(|method| {
        matches!(
            method,
            M::BrowserSession | M::ApiToken | M::ExternalToken | M::OauthToken
        )
    });
    let mut by_status: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    for (status, name, code, description, when) in SIGN_IN {
        let answers = match when {
            When::Always | When::Services => true,
            When::OtherKind => users,
            When::CookieWrite => methods.contains(&M::BrowserSession),
            When::Users | When::External => false,
        };
        if !answers {
            continue;
        }
        failure_schemas.insert(name.to_string(), envelope(code, description, None));
        by_status.entry(status).or_default().push((code, name));
    }
    for (status, mut failures) in by_status {
        failures.sort();
        let mut schemas: Vec<Value> = failures.iter().map(|(_, name)| reference(name)).collect();
        let codes: Vec<String> = failures
            .iter()
            .map(|(code, _)| format!("`{code}`"))
            .collect();
        let schema = if schemas.len() == 1 {
            schemas.remove(0)
        } else {
            let mut any = Value::object();
            any.set("oneOf", schemas);
            any
        };
        responses.set(
            status,
            response(
                &format!("Fails with {}.", crate::and_list(&codes)),
                Some(schema),
            ),
        );
    }
    responses.set("400", shared_response("InvalidRequest"));
    responses.set("412", shared_response("PreconditionFailed"));
    responses.set("413", shared_response("RequestTooLarge"));
    responses.set("422", shared_response("InvalidInput"));
    responses.set("429", shared_response("RateLimited"));
    responses.set("500", shared_response("InternalFault"));
    responses.set("504", shared_response("DeadlineExceeded"));
    out.set("responses", responses);
    out
}

/// One of the runtime's passkey routes (area 8, "Passkeys"): WebAuthn's
/// own JSON in and out of the ceremonies, a passkey as its holder sees it
/// from the rest, with every failure it can answer.
fn passkey_operation(
    step: jadpo_std::http::PasskeyStep,
    methods: &[jadpo_std::AuthenticationMethod],
    failure_schemas: &mut BTreeMap<String, Value>,
) -> Value {
    use jadpo_std::http::PasskeyStep as S;
    let object = |description: &str| {
        let mut out = Value::object();
        out.set("type", "object");
        out.set("description", description);
        out
    };
    let mut out = Value::object();
    out.set(
        "operationId",
        format!(
            "{}_{}",
            step.method().word().to_ascii_lowercase(),
            step.label().replace([' ', '-'], "_")
        ),
    );
    out.set(
        "description",
        match step {
            S::SignInOptions => "Gives the options for `navigator.credentials.get()` and a cookie binding them to this browser; the challenge is used once and expires.",
            S::SignIn => "Checks the device's answer, as WebAuthn's `toJSON()` writes it, against the challenge this browser was given, and starts a browser session.",
            S::RegisterOptions => "Gives the options for `navigator.credentials.create()`, bound to this session; the challenge is used once and expires.",
            S::Register => "Checks the device's new passkey against the challenge this session was given, and keeps it with the person's name for it.",
            S::List => "The signed-in person's passkeys, oldest first.",
            S::Rename => "Renames one of the signed-in person's passkeys.",
            S::Remove => "Removes one of the signed-in person's passkeys.",
        },
    );
    out.set("x-jadpo-generated", true);
    out.set(
        "x-jadpo-changes",
        step.method() != jadpo_std::HttpMethod::Get,
    );
    if !step.authentication().needs_caller() {
        out.set("security", Vec::<Value>::new());
    }
    if matches!(step, S::Rename | S::Remove) {
        let mut parameter = Value::object();
        parameter.set("name", "passkey_id");
        parameter.set("in", "path");
        parameter.set("required", true);
        let mut schema = Value::object();
        schema.set("type", "string");
        schema.set("format", "uuid");
        parameter.set("schema", schema);
        out.set("parameters", vec![parameter]);
    }
    let body: Option<(Vec<&str>, Value)> = match step {
        S::SignIn => Some((vec!["credential"], Value::object())),
        S::Register => Some((vec!["name", "credential"], Value::object())),
        S::Rename => Some((vec!["name"], Value::object())),
        _ => None,
    };
    if let Some((fields, _)) = body {
        let mut properties = Value::object();
        for field in &fields {
            properties.set(
                field,
                if *field == "credential" {
                    object("The device's answer, as WebAuthn's `PublicKeyCredential.toJSON()` writes it.")
                } else {
                    let mut name = Value::object();
                    name.set("type", "string");
                    name.set("description", "The person's name for the passkey: one line, 1 to 200 characters.");
                    name
                },
            );
        }
        let mut schema = Value::object();
        schema.set("type", "object");
        schema.set("properties", properties);
        schema.set(
            "required",
            fields
                .iter()
                .map(|field| Value::from(*field))
                .collect::<Vec<_>>(),
        );
        schema.set("additionalProperties", false);
        let mut json = Value::object();
        json.set("schema", schema);
        let mut content = Value::object();
        content.set("application/json", json);
        let mut request = Value::object();
        request.set("required", true);
        request.set("content", content);
        out.set("requestBody", request);
    }
    let mut responses = Value::object();
    let status = step.status().code().to_string();
    let success = match step {
        S::SignInOptions => response(
            "WebAuthn's request options under `publicKey`, with `mediation`.",
            Some(object(
                "`{ publicKey, mediation }`, as `PublicKeyCredential.parseRequestOptionsFromJSON()` reads `publicKey`.",
            )),
        ),
        S::RegisterOptions => response(
            "WebAuthn's creation options under `publicKey`.",
            Some(object(
                "`{ publicKey }`, as `PublicKeyCredential.parseCreationOptionsFromJSON()` reads `publicKey`.",
            )),
        ),
        S::Register | S::Rename => response(
            "The passkey, as its holder sees it.",
            Some(reference(jadpo_std::http::PASSKEY_VIEW)),
        ),
        S::List => {
            let mut list = Value::object();
            list.set("type", "array");
            list.set("items", reference(jadpo_std::http::PASSKEY_VIEW));
            response("The person's passkeys, oldest first.", Some(list))
        }
        S::SignIn => response("Signed in: the response sets the session's cookies.", None),
        S::Remove => response("Removed.", None),
    };
    responses.set(&status, success);
    let mut failures: Vec<(&str, &str, &str, &str)> = Vec::new();
    match step {
        S::SignInOptions => {}
        S::SignIn => {
            failures.push((
                "401",
                "PasskeyChallengeExpired",
                "passkey_challenge_expired",
                "The challenge expired, was used, was replaced, or was given to another browser.",
            ));
            failures.push((
                "401",
                "PasskeyRejected",
                "passkey_rejected",
                "The answer doesn't check, or its passkey isn't registered.",
            ));
            failures.push((
                "403",
                "AccountDisabled",
                "user_disabled",
                "The signed-in user's record isn't active.",
            ));
        }
        S::RegisterOptions => {}
        S::Register => {
            failures.push((
                "401",
                "PasskeyChallengeExpired",
                "passkey_challenge_expired",
                "The challenge expired, was used, was replaced, or was given to another session.",
            ));
            failures.push((
                "401",
                "PasskeyRejected",
                "passkey_rejected",
                "The answer doesn't check, or its passkey isn't registered.",
            ));
            failures.push((
                "409",
                "PasskeyAlreadyRegistered",
                "passkey_already_registered",
                "The passkey is registered already.",
            ));
            failures.push((
                "409",
                "PasskeyLimitReached",
                "passkey_limit_reached",
                "The person has 20 passkeys already.",
            ));
        }
        S::List => {}
        S::Rename | S::Remove => {
            failures.push((
                "404",
                "PasskeyNotFound",
                "passkey_not_found",
                "No passkey of the signed-in person has this `id`.",
            ));
        }
    }
    if !step.authentication().needs_caller() {
        failures.push(("403", "CsrfRejected", "csrf_rejected", "A write that came with the session's cookie has no `Origin` naming this server, or no `X-Jadpo-CSRF` matching the session."));
    } else {
        use jadpo_std::AuthenticationMethod as M;
        let users = methods.iter().any(|method| {
            matches!(
                method,
                M::BrowserSession | M::ApiToken | M::ExternalToken | M::OauthToken
            )
        });
        for (status, name, code, description, when) in SIGN_IN {
            let answers = match when {
                When::Always | When::Users => true,
                When::CookieWrite => step.method() != jadpo_std::HttpMethod::Get,
                When::OtherKind => methods.contains(&M::ServiceKey) && users,
                When::Services | When::External => false,
            };
            if answers {
                failures.push((status, name, code, description));
            }
        }
    }
    let mut by_status: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    for (status, name, code, description) in failures {
        failure_schemas.insert(name.to_string(), envelope(code, description, None));
        by_status.entry(status).or_default().push((code, name));
    }
    for (status, mut failures) in by_status {
        failures.sort();
        failures.dedup();
        let mut schemas: Vec<Value> = failures.iter().map(|(_, name)| reference(name)).collect();
        let codes: Vec<String> = failures
            .iter()
            .map(|(code, _)| format!("`{code}`"))
            .collect();
        let schema = if schemas.len() == 1 {
            schemas.remove(0)
        } else {
            let mut any = Value::object();
            any.set("oneOf", schemas);
            any
        };
        responses.set(
            status,
            response(
                &format!("Fails with {}.", crate::and_list(&codes)),
                Some(schema),
            ),
        );
    }
    responses.set("400", shared_response("InvalidRequest"));
    responses.set("412", shared_response("PreconditionFailed"));
    responses.set("413", shared_response("RequestTooLarge"));
    responses.set("422", shared_response("InvalidInput"));
    responses.set("429", shared_response("RateLimited"));
    responses.set("500", shared_response("InternalFault"));
    responses.set("504", shared_response("DeadlineExceeded"));
    out.set("responses", responses);
    out
}

/// One of the runtime's magic-link routes (area 8, "Magic links"): its
/// fixed body and answer, with every failure it can answer.
/// A sign-in provider's route (area 8, "Providers"; chunk A7b): the
/// start answers with the provider's address, the callback redirects.
fn provider_operation(
    name: &str,
    step: jadpo_std::http::ProviderStep,
    failure_schemas: &mut BTreeMap<String, Value>,
) -> Value {
    use jadpo_std::http::ProviderStep as S;
    let text = |description: &str| {
        let mut out = Value::object();
        out.set("type", "string");
        out.set("description", description);
        out
    };
    let mut out = Value::object();
    out.set(
        "operationId",
        format!(
            "{}_{name}_{}",
            step.method().word().to_ascii_lowercase(),
            step.label().replace([' ', '-'], "_")
        ),
    );
    out.set(
        "description",
        match step {
            S::Start => "Starts signing in through the provider: answers with its sign-in address, which the browser goes to, and sets the cookie binding the sign-in to this browser.",
            S::Callback => "Where the provider sends the browser back: checks the sign-in, starts a browser session and redirects to the path asked for, or to it with `?error=<code>`.",
        },
    );
    out.set("x-jadpo-generated", true);
    out.set("x-jadpo-changes", true);
    out.set("security", Vec::<Value>::new());
    let mut responses = Value::object();
    match step {
        S::Start => {
            let mut properties = Value::object();
            properties.set(
                "return_to",
                text("Where to go once signed in: a path on this site, starting with one `/`. Without it, `/`."),
            );
            let mut schema = Value::object();
            schema.set("type", "object");
            schema.set("properties", properties);
            schema.set("additionalProperties", false);
            let mut json = Value::object();
            json.set("schema", schema);
            let mut content = Value::object();
            content.set("application/json", json);
            let mut request = Value::object();
            request.set("required", false);
            request.set("content", content);
            out.set("requestBody", request);
            let mut properties = Value::object();
            let mut address = text("The provider's sign-in address, to send the browser to.");
            address.set("format", "uri");
            properties.set("address", address);
            let mut answer = Value::object();
            answer.set("type", "object");
            answer.set("properties", properties);
            answer.set("required", vec![Value::from("address")]);
            answer.set("additionalProperties", false);
            responses.set(
                "200",
                response(
                    "The provider's address; the response sets the binding cookie.",
                    Some(answer),
                ),
            );
            let failures = [
                (
                    "403",
                    "CsrfRejected",
                    "csrf_rejected",
                    "The request has no `Origin` naming this site.",
                ),
                (
                    "422",
                    "SignInReturnInvalid",
                    "sign_in_return_invalid",
                    "`return_to` isn't a path on this site.",
                ),
                (
                    "503",
                    "AuthenticationUnavailable",
                    "authentication_unavailable",
                    "The provider or the store can't be reached.",
                ),
            ];
            for (status, schema_name, code, description) in failures {
                failure_schemas.insert(schema_name.to_string(), envelope(code, description, None));
                responses.set(status, response(description, Some(reference(schema_name))));
            }
        }
        S::Callback => {
            let mut parameters = Vec::new();
            for (query, description) in [
                ("code", "The authorization code the provider gives."),
                ("state", "The sign-in's `state`, which works once."),
                ("error", "The provider's refusal, when it refused."),
            ] {
                let mut parameter = Value::object();
                parameter.set("name", query);
                parameter.set("in", "query");
                parameter.set("required", false);
                parameter.set("schema", text(description));
                parameters.push(parameter);
            }
            out.set("parameters", parameters);
            responses.set(
                "303",
                response(
                    "To the path asked for, signed in, or to it with `?error=` and `sign_in_provider_failed`, `sign_in_refused`, `user_disabled`, `authentication_unavailable` or `authentication_misconfigured`.",
                    None,
                ),
            );
        }
    }
    out.set("responses", responses);
    out
}

/// One of an OAuth provider's endpoints (area 8, "Acting as an OAuth
/// provider"): the protocol's own, so described rather than modelled.
fn oauth_operation(step: jadpo_std::oauth::OAuthStep) -> Value {
    use jadpo_std::oauth::OAuthStep as S;
    let mut out = Value::object();
    out.set(
        "operationId",
        format!(
            "{}_{}",
            step.method().word().to_ascii_lowercase(),
            step.label().to_ascii_lowercase().replace([' ', '-'], "_")
        ),
    );
    out.set(
        "description",
        match step {
            S::Authorize => "OAuth 2.1 authorization with PKCE (`S256`): checks the client and its redirect URI, keeps the request for 10 minutes, sets the cookie binding it to this browser and sends the browser to the app's consent page with `?request=<id>`. A refused request is sent back to the redirect URI with `?error=`.",
            S::Token => "Trades an authorization code and its PKCE verifier for an access token, a refresh token, and an ID token when `openid` was asked for (`grant_type=authorization_code`); or a refresh token, used once, for the next access and refresh tokens (`grant_type=refresh_token`). Form-encoded; a confidential client also sends its secret. Failures are RFC 6749 §5.2's.",
            S::Revoke => "Ends one of the client's own tokens (RFC 7009): an access token, or a refresh token with every token of that approval. Form-encoded, `token`; a confidential client also sends its secret. A token that isn't one, or has ended, is answered as revoked.",
            S::Jwks => "The public key ID tokens are signed with, as a JSON Web Key Set (`ES256`).",
            S::OpenIdConfiguration => "The OpenID Connect discovery document: the issuer, the endpoints, the scopes and what is supported.",
            S::ServerMetadata => "The OAuth authorization server metadata (RFC 8414), the same as the OpenID Connect discovery document.",
            S::Register => "A public client registering itself (RFC 7591), as an agent does before signing in to an MCP endpoint: its `redirect_uris`, and optionally `client_name`, as JSON. It is given a `client_id` and no secret. At most 10 registrations a minute from one address.",
        },
    );
    out.set("x-jadpo-generated", true);
    if matches!(step, S::Token | S::Revoke | S::Register) {
        out.set("x-jadpo-changes", true);
    }
    out.set("security", Vec::<Value>::new());
    let mut responses = Value::object();
    match step {
        S::Authorize => responses.set(
            "303",
            response(
                "To the consent page, or back to the client's redirect URI with `?error=` and the request's `state`.",
                None,
            ),
        ),
        S::Token => {
            responses.set("200", response("The access token, `Bearer`, with `expires_in`, `refresh_token`, `scope` and, for `openid` with a code, `id_token`.", None));
            responses.set("400", response("`invalid_request`, `invalid_grant`, `invalid_scope` or `unsupported_grant_type`.", None));
            responses.set("401", response("`invalid_client`.", None));
        }
        S::Revoke => {
            responses.set("200", response("The token is revoked, or wasn't one.", None));
            responses.set("400", response("`invalid_request`, or `unauthorized_client` for a token given to another client.", None));
            responses.set("401", response("`invalid_client`.", None));
        }
        S::Register => {
            responses.set("201", response("The client's metadata as registered, with its `client_id` and `client_id_issued_at`.", None));
            responses.set("400", response("`invalid_redirect_uri` or `invalid_client_metadata`.", None));
        }
        S::Jwks | S::OpenIdConfiguration | S::ServerMetadata => {
            responses.set("200", response("The document.", None));
        }
    }
    out.set("responses", responses);
    out
}

/// One of a connection's grant routes (area 11, "Connecting" and "Whether
/// an owner is connected"; chunks K12 and K12c): the start answers with the
/// provider's consent address, the callback redirects, the disconnection
/// answers with nothing, and the status with whether the owner is
/// connected.
fn grant_operation(
    name: &str,
    step: jadpo_std::http::GrantStep,
    failure_schemas: &mut BTreeMap<String, Value>,
) -> Value {
    use jadpo_std::http::GrantStep as S;
    let text = |description: &str| {
        let mut out = Value::object();
        out.set("type", "string");
        out.set("description", description);
        out
    };
    let mut out = Value::object();
    out.set(
        "operationId",
        format!(
            "{}_{name}_{}",
            step.method().word().to_ascii_lowercase(),
            step.label().replace([' ', '-'], "_")
        ),
    );
    out.set(
        "description",
        match step {
            S::Start => "Starts connecting an owner's account at the provider: answers with the provider's consent address, which the browser goes to. The caller must be allowed to update the owner's record.",
            S::Callback => "Where the provider sends the person back. A connection started in this browser keeps the owner's grant, once, and redirects to the connection's `return_to`, or to it with `?error=<code>`. One started with an API token or any other credential redirects there with `?completion=<code>`, for that credential to complete.",
            S::Complete => "Completes a connection started with an API token or any credential but the browser session's: keeps the owner's grant, once, when the caller who started it sends the code the callback gave with the same credential.",
            S::Disconnect => "Deletes the owner's grant, revoking it at the provider where the provider takes a revocation. The caller must be allowed to update the owner's record.",
            S::Status => "Whether the owner is connected at the provider, with the scopes it granted and when it last connected. The caller must be allowed to read the owner's record.",
        },
    );
    out.set("x-jadpo-generated", true);
    if step != S::Status {
        out.set("x-jadpo-changes", true);
    }
    if !step.authentication().needs_caller() {
        out.set("security", Vec::<Value>::new());
    }
    let mut responses = Value::object();
    match step {
        S::Start | S::Disconnect => {
            let mut properties = Value::object();
            let mut owner = text("The `id` of the record whose grant it is.");
            owner.set("format", "uuid");
            properties.set("owner", owner);
            let mut schema = Value::object();
            schema.set("type", "object");
            schema.set("properties", properties);
            schema.set("required", vec![Value::from("owner")]);
            schema.set("additionalProperties", false);
            let mut json = Value::object();
            json.set("schema", schema);
            let mut content = Value::object();
            content.set("application/json", json);
            let mut request = Value::object();
            request.set("required", true);
            request.set("content", content);
            out.set("requestBody", request);
            if step == S::Start {
                let mut properties = Value::object();
                let mut address = text("The provider's consent address, to send the browser to.");
                address.set("format", "uri");
                properties.set("address", address);
                let mut answer = Value::object();
                answer.set("type", "object");
                answer.set("properties", properties);
                answer.set("required", vec![Value::from("address")]);
                answer.set("additionalProperties", false);
                responses.set(
                    "200",
                    response("The provider's consent address.", Some(answer)),
                );
            } else {
                responses.set(
                    "204",
                    response("The grant is deleted, or there was none.", None),
                );
            }
            failure_schemas.insert(
                "NotPermitted".to_string(),
                envelope(
                    "not_permitted",
                    "The caller may not update the owner's record, or there is no such record.",
                    None,
                ),
            );
            responses.set(
                "403",
                response(
                    "Fails with `not_permitted`.",
                    Some(reference("NotPermitted")),
                ),
            );
            responses.set("400", shared_response("InvalidRequest"));
            responses.set("413", shared_response("RequestTooLarge"));
            responses.set("422", shared_response("InvalidInput"));
            responses.set("429", shared_response("RateLimited"));
            responses.set("500", shared_response("InternalFault"));
            responses.set("503", shared_response("Unavailable"));
            responses.set("504", shared_response("DeadlineExceeded"));
        }
        S::Complete => {
            let mut properties = Value::object();
            properties.set(
                jadpo_std::http::COMPLETION,
                text("The code the callback's redirect gave after `?completion=`."),
            );
            let mut schema = Value::object();
            schema.set("type", "object");
            schema.set("properties", properties);
            schema.set("required", vec![Value::from(jadpo_std::http::COMPLETION)]);
            schema.set("additionalProperties", false);
            let mut json = Value::object();
            json.set("schema", schema);
            let mut content = Value::object();
            content.set("application/json", json);
            let mut request = Value::object();
            request.set("required", true);
            request.set("content", content);
            out.set("requestBody", request);
            responses.set("204", response("The owner's grant is kept.", None));
            failure_schemas.insert(
                "GrantFailed".to_string(),
                envelope(
                    jadpo_std::http::GRANT_FAILED,
                    "The code is unknown, used, expired or another caller's, or the provider refused it or couldn't be reached. Nothing is kept; start connecting again.",
                    None,
                ),
            );
            responses.set(
                "403",
                response("Fails with `grant_failed`.", Some(reference("GrantFailed"))),
            );
            responses.set("400", shared_response("InvalidRequest"));
            responses.set("413", shared_response("RequestTooLarge"));
            responses.set("429", shared_response("RateLimited"));
            responses.set("500", shared_response("InternalFault"));
            responses.set("503", shared_response("Unavailable"));
            responses.set("504", shared_response("DeadlineExceeded"));
        }
        S::Status => {
            let mut owner = text("The `id` of the record whose grant it is.");
            owner.set("format", "uuid");
            let mut parameter = Value::object();
            parameter.set("name", "owner");
            parameter.set("in", "query");
            parameter.set("required", true);
            parameter.set("schema", owner);
            out.set("parameters", vec![parameter]);
            let mut properties = Value::object();
            let mut connected = Value::object();
            connected.set("type", "boolean");
            connected.set("description", "Whether the owner has a grant.");
            properties.set("connected", connected);
            let mut scopes = Value::object();
            scopes.set("type", "array");
            scopes.set("items", text("A scope the provider granted."));
            scopes.set(
                "description",
                "The scopes the provider granted, none when not connected.",
            );
            properties.set("scopes", scopes);
            let mut at = Value::object();
            at.set(
                "type",
                Value::from(vec![Value::from("string"), Value::from("null")]),
            );
            at.set("format", "date-time");
            at.set(
                "description",
                "When the owner last connected, the consent the scopes come from; null when not connected.",
            );
            properties.set("connected_at", at);
            let mut answer = Value::object();
            answer.set("type", "object");
            answer.set("properties", properties);
            answer.set(
                "required",
                vec![
                    Value::from("connected"),
                    Value::from("scopes"),
                    Value::from("connected_at"),
                ],
            );
            answer.set("additionalProperties", false);
            responses.set(
                "200",
                response("Whether the owner is connected.", Some(answer)),
            );
            failure_schemas.insert(
                "NotPermittedToRead".to_string(),
                envelope(
                    "not_permitted",
                    "The caller may not read the owner's record, or there is no such record.",
                    None,
                ),
            );
            responses.set(
                "403",
                response(
                    "Fails with `not_permitted`.",
                    Some(reference("NotPermittedToRead")),
                ),
            );
            responses.set("400", shared_response("InvalidRequest"));
            responses.set("429", shared_response("RateLimited"));
            responses.set("500", shared_response("InternalFault"));
            responses.set("503", shared_response("Unavailable"));
            responses.set("504", shared_response("DeadlineExceeded"));
        }
        S::Callback => {
            let mut parameters = Vec::new();
            for (query, description) in [
                ("code", "The authorization code the provider gives."),
                ("state", "The connection's `state`, which works once."),
                ("error", "The provider's refusal, when it refused."),
            ] {
                let mut parameter = Value::object();
                parameter.set("name", query);
                parameter.set("in", "query");
                parameter.set("required", false);
                parameter.set("schema", text(description));
                parameters.push(parameter);
            }
            out.set("parameters", parameters);
            responses.set(
                "303",
                response(
                    "To the connection's `return_to`: connected; or with `?completion=<code>` for a connection started with any credential but the browser session's, to complete; or with `?error=` and `grant_declined`, `grant_other_browser` or `grant_failed`.",
                    None,
                ),
            );
        }
    }
    out.set("responses", responses);
    out
}

/// A bulk email's one-click unsubscribe (area 16, "Bulk mail"; chunk L2e):
/// the token in the query, as RFC 8058's `List-Unsubscribe` posts it, or
/// in a JSON body, as the frontend's page does.
fn unsubscribe_operation(failure_schemas: &mut BTreeMap<String, Value>) -> Value {
    let mut out = Value::object();
    out.set("operationId", "post_unsubscribe");
    out.set(
        "description",
        "Stops the application's bulk mail to the address an unsubscribe link's token names. Its token is in the query, as a mail reader's one-click unsubscribe posts it (RFC 8058), or in a JSON body, as the frontend's page posts it.",
    );
    out.set("x-jadpo-generated", true);
    out.set("x-jadpo-changes", true);
    out.set("security", Vec::<Value>::new());
    let mut token = Value::object();
    token.set("type", "string");
    token.set("description", "The unsubscribe link's token.");
    let mut parameter = Value::object();
    parameter.set("name", "token");
    parameter.set("in", "query");
    parameter.set("required", false);
    parameter.set("schema", token.clone());
    out.set("parameters", vec![parameter]);
    let mut properties = Value::object();
    properties.set("token", token);
    let mut schema = Value::object();
    schema.set("type", "object");
    schema.set("properties", properties);
    schema.set("additionalProperties", false);
    let mut json = Value::object();
    json.set("schema", schema);
    let mut content = Value::object();
    content.set("application/json", json);
    let mut request = Value::object();
    request.set("required", false);
    request.set("content", content);
    out.set("requestBody", request);
    let mut responses = Value::object();
    responses.set("204", response("The address gets no more bulk mail.", None));
    failure_schemas.insert(
        "UnsubscribeLinkInvalid".to_string(),
        envelope(
            "unsubscribe_link_invalid",
            "The token isn't one this application's bulk mail carries.",
            None,
        ),
    );
    responses.set(
        "404",
        response(
            "Fails with `unsubscribe_link_invalid`.",
            Some(reference("UnsubscribeLinkInvalid")),
        ),
    );
    responses.set("400", shared_response("InvalidRequest"));
    responses.set("413", shared_response("RequestTooLarge"));
    responses.set("429", shared_response("RateLimited"));
    responses.set("500", shared_response("InternalFault"));
    responses.set("504", shared_response("DeadlineExceeded"));
    out.set("responses", responses);
    out
}

/// A generated data-request route's operation (area 15, "Data requests").
fn privacy_operation(
    step: jadpo_std::http::PrivacyStep,
    failure_schemas: &mut BTreeMap<String, Value>,
) -> Value {
    use jadpo_std::http::PrivacyStep as S;
    let text = |description: &str| {
        let mut out = Value::object();
        out.set("type", "string");
        out.set("description", description);
        out
    };
    let mut out = Value::object();
    out.set(
        "operationId",
        format!(
            "{}_{}",
            step.method().word().to_ascii_lowercase(),
            step.label().replace([' ', '-'], "_")
        ),
    );
    out.set(
        "description",
        match step {
            S::Request => "Sends an email to check the address, once the request commits, when an account has it. The answer is the same for every address.",
            S::Confirm => "Takes a checked link's token and what the person wants, once, and makes the request.",
            S::Cancel => "Cancels the erasure whose cancel link's token it is given.",
            S::Export => "Makes an export of the signed-in person's own data, ready to download once it is built.",
            S::Erasure => "Makes an erasure of the signed-in person's own data, after its cooling-off period.",
            S::Download => "Gives the export a download link's token names, once: the file is gone after it.",
        },
    );
    out.set("x-jadpo-generated", true);
    out.set("x-jadpo-changes", true);
    if !step.authentication().needs_caller() {
        out.set("security", Vec::<Value>::new());
    }
    let kind = || {
        let mut kind = text("What the person wants: `export` or `erasure`.");
        kind.set("enum", vec![Value::from("export"), Value::from("erasure")]);
        kind
    };
    let schema = match step {
        S::Request => {
            let mut properties = Value::object();
            let mut address = text("The address to check.");
            address.set("format", "email");
            properties.set("address", address);
            properties.set(
                "locale",
                text("The email's language, when the application supports it; otherwise the request's `Accept-Language` decides."),
            );
            Some((properties, vec![Value::from("address")]))
        }
        S::Confirm => {
            let mut properties = Value::object();
            properties.set("token", text("The link's token, 64 hexadecimal digits."));
            properties.set("kind", kind());
            Some((properties, vec![Value::from("token"), Value::from("kind")]))
        }
        S::Cancel => {
            let mut properties = Value::object();
            properties.set(
                "token",
                text("The cancel link's token, 64 hexadecimal digits."),
            );
            Some((properties, vec![Value::from("token")]))
        }
        S::Download => {
            let mut properties = Value::object();
            properties.set(
                "token",
                text("The download link's token, 64 hexadecimal digits."),
            );
            Some((properties, vec![Value::from("token")]))
        }
        S::Export | S::Erasure => None,
    };
    if let Some((properties, required)) = schema {
        let mut schema = Value::object();
        schema.set("type", "object");
        schema.set("properties", properties);
        schema.set("required", required);
        schema.set("additionalProperties", false);
        let mut json = Value::object();
        json.set("schema", schema);
        let mut content = Value::object();
        content.set("application/json", json);
        let mut request = Value::object();
        request.set("required", true);
        request.set("content", content);
        out.set("requestBody", request);
    }
    let mut responses = Value::object();
    let status = step.status().code().to_string();
    let accepted = || {
        let mut properties = Value::object();
        properties.set("request_id", text("The request's `id`."));
        properties.set("kind", kind());
        let mut deadline =
            text("When the request must be finished by: one month after it was made.");
        deadline.set("format", "date-time");
        properties.set("deadline", deadline);
        let mut out = Value::object();
        out.set("type", "object");
        out.set("properties", properties);
        out.set(
            "required",
            vec![
                Value::from("request_id"),
                Value::from("kind"),
                Value::from("deadline"),
            ],
        );
        out.set("additionalProperties", false);
        out
    };
    let success = match step {
        S::Request => response(
            "Accepted: an email is sent if an account has the address.",
            None,
        ),
        S::Cancel => response("The erasure is cancelled.", None),
        S::Download => {
            let mut document = Value::object();
            document.set("type", "object");
            document.set(
                "description",
                "The person's export: everything held about them.",
            );
            response("The export, as a JSON file.", Some(document))
        }
        _ => response("Accepted: the request has been made.", Some(accepted())),
    };
    responses.set(&status, success);
    if matches!(step, S::Confirm | S::Cancel | S::Download) {
        failure_schemas.insert(
            "PrivacyLinkExpired".to_string(),
            envelope(
                "privacy_link_expired",
                "The link expired, was used or replaced, or is unknown.",
                None,
            ),
        );
        responses.set(
            "401",
            response(
                "Fails with `privacy_link_expired`.",
                Some(reference("PrivacyLinkExpired")),
            ),
        );
    }
    responses.set("400", shared_response("InvalidRequest"));
    responses.set("412", shared_response("PreconditionFailed"));
    responses.set("413", shared_response("RequestTooLarge"));
    responses.set("422", shared_response("InvalidInput"));
    if step == S::Request {
        responses.set("429", shared_response("RateLimited"));
    }
    responses.set("500", shared_response("InternalFault"));
    responses.set("504", shared_response("DeadlineExceeded"));
    out.set("responses", responses);
    out
}

fn magic_link_operation(
    step: jadpo_std::http::MagicLinkStep,
    failure_schemas: &mut BTreeMap<String, Value>,
) -> Value {
    use jadpo_std::http::MagicLinkStep as S;
    let text = |description: &str| {
        let mut out = Value::object();
        out.set("type", "string");
        out.set("description", description);
        out
    };
    let mut out = Value::object();
    out.set(
        "operationId",
        format!(
            "{}_{}",
            step.method().word().to_ascii_lowercase(),
            step.label().replace([' ', '-'], "_")
        ),
    );
    out.set(
        "description",
        match step {
            S::Request => "Sends a link and a six-digit code to the address once the request commits, when an account has it or a first sign-in may make one. The answer is the same for every address.",
            S::Confirm => "Takes a link's token, or an address and its code, once, and starts a browser session; answers with the path the person asked to go to.",
            S::Redeem => "Takes an address and its code, once, and issues an API token for the application's own client.",
        },
    );
    out.set("x-jadpo-generated", true);
    out.set("x-jadpo-changes", true);
    out.set("security", Vec::<Value>::new());
    let mut properties = Value::object();
    let mut required: Vec<Value> = Vec::new();
    match step {
        S::Request => {
            let mut address = text("The address to send the link and the code to.");
            address.set("format", "email");
            properties.set("address", address);
            properties.set(
                "return_to",
                text("Where to go once signed in: a path on this site, starting with one `/`. Without it, `/`."),
            );
            properties.set(
                "locale",
                text("The email's language, when the application supports it; otherwise the request's `Accept-Language` decides."),
            );
            required.push(Value::from("address"));
        }
        S::Confirm => {
            properties.set("token", text("The link's token, 64 hexadecimal digits."));
            let mut address = text("The address the code was sent to, with `code`.");
            address.set("format", "email");
            properties.set("address", address);
            properties.set("code", text("The six-digit code, with `address`."));
        }
        S::Redeem => {
            let mut address = text("The address the code was sent to.");
            address.set("format", "email");
            properties.set("address", address);
            properties.set("code", text("The six-digit code."));
            required.push(Value::from("address"));
            required.push(Value::from("code"));
        }
    }
    let mut schema = Value::object();
    schema.set("type", "object");
    schema.set("properties", properties);
    if !required.is_empty() {
        schema.set("required", required);
    }
    schema.set("additionalProperties", false);
    let mut json = Value::object();
    json.set("schema", schema);
    let mut content = Value::object();
    content.set("application/json", json);
    let mut request = Value::object();
    request.set("required", true);
    request.set("content", content);
    out.set("requestBody", request);
    let mut responses = Value::object();
    let status = step.status().code().to_string();
    let answer = |field: &str, description: &str| {
        let mut properties = Value::object();
        properties.set(field, text(description));
        let mut out = Value::object();
        out.set("type", "object");
        out.set("properties", properties);
        out.set("required", vec![Value::from(field)]);
        out.set("additionalProperties", false);
        out
    };
    let success = match step {
        S::Request => response(
            "Accepted: an email is sent if an account has the address.",
            None,
        ),
        S::Confirm => response(
            "Signed in: the response sets the session's cookies.",
            Some(answer(
                "return_to",
                "The path the person asked to go to, or `/`.",
            )),
        ),
        S::Redeem => response(
            "The API token, shown once.",
            Some(answer(
                "token",
                "The API token: `jadpo_token_` and 64 hexadecimal digits.",
            )),
        ),
    };
    responses.set(&status, success);
    let mut failures: Vec<(&str, &str, &str, &str)> = Vec::new();
    match step {
        S::Request => {}
        S::Confirm | S::Redeem => {
            if step == S::Confirm {
                failures.push((
                    "401",
                    "SignInLinkExpired",
                    "sign_in_link_expired",
                    "The link expired, was used or replaced, or is unknown.",
                ));
                failures.push((
                    "401",
                    "SignInLinkOtherBrowser",
                    "sign_in_link_other_browser",
                    "The link was opened in a browser other than the one that asked for it.",
                ));
                failures.push((
                    "403",
                    "CsrfRejected",
                    "csrf_rejected",
                    "The request has no `Origin` naming this site.",
                ));
            }
            failures.push((
                "401",
                "SignInCodeInvalid",
                "sign_in_code_invalid",
                "The code is wrong, used, ended, expired or replaced, or the address has none.",
            ));
            failures.push((
                "429",
                "SignInCodesDisabled",
                "sign_in_codes_disabled",
                "The address sent too many wrong codes today; its links still work.",
            ));
            failures.push(("429", "RateLimited", "rate_limited", "Too many requests."));
            failures.push((
                "403",
                "SignInRefused",
                "sign_in_refused",
                "The application refused a first sign-in.",
            ));
            failures.push((
                "403",
                "AccountDisabled",
                "user_disabled",
                "The user's record isn't active.",
            ));
            failures.push((
                "503",
                "AuthenticationUnavailable",
                "authentication_unavailable",
                "The store sessions are kept in can't be reached.",
            ));
        }
    }
    let mut by_status: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    for (status, name, code, description) in failures {
        failure_schemas.insert(name.to_string(), envelope(code, description, None));
        by_status.entry(status).or_default().push((code, name));
    }
    for (status, mut failures) in by_status {
        failures.sort();
        failures.dedup();
        let mut schemas: Vec<Value> = failures.iter().map(|(_, name)| reference(name)).collect();
        let codes: Vec<String> = failures
            .iter()
            .map(|(code, _)| format!("`{code}`"))
            .collect();
        let schema = if schemas.len() == 1 {
            schemas.remove(0)
        } else {
            let mut any = Value::object();
            any.set("oneOf", schemas);
            any
        };
        responses.set(
            status,
            response(
                &format!("Fails with {}.", crate::and_list(&codes)),
                Some(schema),
            ),
        );
    }
    responses.set("400", shared_response("InvalidRequest"));
    responses.set("412", shared_response("PreconditionFailed"));
    responses.set("413", shared_response("RequestTooLarge"));
    responses.set("422", shared_response("InvalidInput"));
    if step == S::Request {
        responses.set("429", shared_response("RateLimited"));
    }
    responses.set("500", shared_response("InternalFault"));
    responses.set("504", shared_response("DeadlineExceeded"));
    out.set("responses", responses);
    out
}

/// The JSON Schema of a passkey as its holder sees it.
fn passkey_view_schema() -> Value {
    let mut out = Value::object();
    out.set(
        "description",
        "A passkey as its holder sees it: never its key or credential ID.",
    );
    out.set("type", "object");
    let mut properties = Value::object();
    let field = |ty: Value, format: Option<&str>| {
        let mut out = Value::object();
        out.set("type", ty);
        if let Some(format) = format {
            out.set("format", format);
        }
        out
    };
    properties.set("id", field(Value::from("string"), Some("uuid")));
    properties.set("name", field(Value::from("string"), None));
    properties.set(
        "registered_at",
        field(Value::from("string"), Some("date-time")),
    );
    properties.set(
        "last_used_at",
        field(
            Value::from(vec![Value::from("string"), Value::from("null")]),
            Some("date-time"),
        ),
    );
    out.set("properties", properties);
    out.set(
        "required",
        ["id", "name", "registered_at", "last_used_at"]
            .iter()
            .map(|name| Value::from(*name))
            .collect::<Vec<_>>(),
    );
    out
}

/// The JSON Schema of what the exchange answers with.
fn exchanged_schema() -> Value {
    let mut out = Value::object();
    out.set(
        "description",
        "A short-lived token for a service, sent as `Authorization: Bearer`, and when it expires.",
    );
    out.set("type", "object");
    let mut properties = Value::object();
    let mut token = Value::object();
    token.set("type", "string");
    token.set(
        "description",
        format!(
            "`{}` and a signed part.",
            jadpo_std::http::SERVICE_TOKEN_PREFIX
        ),
    );
    properties.set("token", token);
    let mut expires = Value::object();
    expires.set("type", "string");
    expires.set("format", "date-time");
    properties.set("expires_at", expires);
    out.set("properties", properties);
    out.set(
        "required",
        vec![Value::from("token"), Value::from("expires_at")],
    );
    out.set("additionalProperties", false);
    out
}

/// What a route's responses follow from in what it runs.
struct Facts {
    /// Policy may refuse its caller with 403 `not_permitted`.
    refuses: bool,
    /// It uses a store, so it can answer 503 `unavailable`.
    store: bool,
    /// What a write keeps for an `Idempotency-Key`.
    keys: Keys,
    /// An OAuth access token may sign a service in: a client tied to one
    /// acts as it (area 8, "Client credentials").
    oauth_services: bool,
}

/// What a write keeps for an `Idempotency-Key` (area 7, "Idempotency
/// keys").
#[derive(Clone, Copy, PartialEq, Eq)]
enum Keys {
    /// The key and the response, so a repeat gets it.
    Kept,
    /// The key while the request runs, but not its response, which starts
    /// or ends a session or carries a new credential.
    Claimed,
    /// Nothing: the action writes no store, so running it again changes
    /// nothing.
    Nothing,
    /// Nothing, for want of a store to keep it in, though the action
    /// makes changing calls: their keys are derived from it (chunk 7.9a).
    Derived,
}

fn facts(db: &dyn Db, project: Project, lookup: &Lookup<'_>, route: &RouteModel) -> Facts {
    let oauth_services = crate::identity::identity(db, project)
        .oauth_service()
        .is_some();
    // A socket the client only listens on runs nothing for a message
    // (chunk WS2b): its refusals are its channel's.
    let Some(run) = route.run.as_ref() else {
        return Facts {
            refuses: false,
            store: false,
            keys: Keys::Nothing,
            oauth_services,
        };
    };
    if run.query || run.generated.is_some() {
        // A listed query refuses a caller its line doesn't let in (area
        // 9, "Listing a query").
        let listed = run.query
            && run.generated.is_none()
            && crate::policy::root_policy(db, project)
                .query(&run.name)
                .is_some();
        return Facts {
            refuses: listed,
            store: true,
            keys: Keys::Nothing,
            oauth_services,
        };
    }
    let Some(key) = crate::graph::declaration_key(lookup, &run.name) else {
        return Facts {
            refuses: false,
            store: false,
            keys: Keys::Nothing,
            oauth_services,
        };
    };
    let name = key.name();
    // Where the runtime keeps the key (chunk 7.9a): the store it writes,
    // or beside its events or its changing calls' record.
    let keys = if super::keys_store(db, project, &key).is_none() {
        let changes = crate::types::action_steps(db, project)
            .get(&key)
            .is_some_and(|steps| steps.changing > 0);
        if changes {
            Keys::Derived
        } else {
            Keys::Nothing
        }
    } else if route.output.as_ref().is_some_and(super::streams)
        || crate::types::unkept_responses(db, project).contains(name)
    {
        Keys::Claimed
    } else {
        Keys::Kept
    };
    Facts {
        refuses: crate::policy::reach::may_refuse(db, project, name),
        store: crate::types::used_stores(db, project)
            .get(name)
            .is_some_and(|stores| !stores.is_empty()),
        keys,
        oauth_services,
    }
}

fn response(description: &str, schema: Option<Value>) -> Value {
    let mut out = Value::object();
    out.set("description", description);
    if let Some(schema) = schema {
        let mut json = Value::object();
        json.set("schema", schema);
        let mut content = Value::object();
        content.set("application/json", json);
        out.set("content", content);
    }
    out
}

/// A streaming route's `200` (area 7, "Streaming a model's answer"):
/// `text/event-stream`, described with its three events, and each event's
/// data's schema in `x-jadpo-stream`, which plain OpenAPI 3.1 has no field
/// for.
fn stream_response() -> Value {
    use jadpo_std::ai::events;
    let mut text = Value::object();
    text.set("type", "string");
    let mut piece = Value::object();
    piece.set("type", "object");
    let mut properties = Value::object();
    let mut member = Value::object();
    member.set("type", "string");
    properties.set("text", member);
    piece.set("properties", properties);
    piece.set("required", vec![Value::from("text")]);
    piece.set("additionalProperties", false);
    let mut done = Value::object();
    done.set("type", "object");
    done.set("additionalProperties", false);
    let mut error = Value::object();
    error.set(
        "anyOf",
        vec![reference("Unavailable"), reference("InternalFault")],
    );
    let mut each = Value::object();
    each.set(events::PIECE, piece);
    each.set(events::DONE, done);
    each.set(events::ERROR, error);
    let mut stream = Value::object();
    stream.set("events", each);
    let mut media = Value::object();
    media.set("schema", text);
    media.set("x-jadpo-stream", stream);
    let mut content = Value::object();
    content.set(events::CONTENT_TYPE, media);
    let mut out = Value::object();
    out.set(
        "description",
        "The model's answer as server-sent events, sent as it is written: `piece` events, each `{\"text\": ...}` with the next part of the answer, then `done` (`{}`) once it is whole, or `error`, the failure envelope, if it stopped before. Events carry no `id:`, and a stream can't be resumed.",
    );
    out.set("content", content);
    out
}

/// `headers` with what `cache: immutable` writes (area 7, "Answers that
/// never change").
fn kept_headers(mut headers: Value) -> Value {
    let mut schema = Value::object();
    schema.set("type", "string");
    schema.set("const", jadpo_std::http::CACHE_IMMUTABLE);
    let mut header = Value::object();
    header.set(
        "description",
        "The answer never changes, so any cache may keep it for a year.",
    );
    header.set("schema", schema);
    headers.set("Cache-Control", header);
    headers
}

/// A `sends:` route's success (area 7, "Sending raw bytes"): its media type
/// with no schema, as OpenAPI 3.1 writes a binary body, its length, and in
/// `x-jadpo-sends` the `Output` field it is.
fn sends_response(output: String, sends: &jadpo_std::http::Sends, kept: bool) -> Value {
    let mut marked = Value::object();
    marked.set("output", output);
    marked.set("field", sends.field.as_str());
    let mut media = Value::object();
    media.set("x-jadpo-sends", marked);
    let mut content = Value::object();
    content.set(&sends.media_type, media);
    let mut length_schema = Value::object();
    length_schema.set("type", "integer");
    let mut length = Value::object();
    length.set("description", "The body's size in bytes.");
    length.set("schema", length_schema);
    let mut headers = Value::object();
    headers.set("Content-Length", length);
    let mut out = Value::object();
    out.set(
        "description",
        format!(
            "Success: the body is raw bytes, the `{}` field.",
            sends.field
        ),
    );
    out.set("content", content);
    out.set(
        "headers",
        if kept { kept_headers(headers) } else { headers },
    );
    out
}

fn shared_response(name: &str) -> Value {
    let mut out = Value::object();
    out.set("$ref", format!("#/components/responses/{name}"));
    out
}

/// The `details` an input problem carries: each `{ field, rule }`.
fn problems_details(code: &str) -> Option<Value> {
    if code != "invalid_input" {
        return None;
    }
    let mut problem = Value::object();
    problem.set("type", "object");
    let mut properties = Value::object();
    for name in ["field", "rule"] {
        let mut text = Value::object();
        text.set("type", "string");
        properties.set(name, text);
    }
    problem.set("properties", properties);
    problem.set("required", vec![Value::from("field"), Value::from("rule")]);
    let mut list = Value::object();
    list.set("type", "array");
    list.set("items", problem);
    let mut details = Value::object();
    details.set("type", "object");
    let mut props = Value::object();
    props.set("problems", list);
    details.set("properties", props);
    details.set("required", vec![Value::from("problems")]);
    Some(details)
}

/// The failure envelope (area 4) for one code, with its `details`.
fn envelope(code: &str, description: &str, details: Option<Value>) -> Value {
    let text = |constant: Option<&str>| {
        let mut out = Value::object();
        out.set("type", "string");
        if let Some(constant) = constant {
            out.set("const", constant);
        }
        out
    };
    let mut error = Value::object();
    error.set("type", "object");
    let mut properties = Value::object();
    properties.set("code", text(Some(code)));
    properties.set("message", text(None));
    properties.set("request_id", text(None));
    let mut required = vec![
        Value::from("code"),
        Value::from("message"),
        Value::from("request_id"),
    ];
    if let Some(details) = details {
        properties.set("details", details);
        required.push(Value::from("details"));
    }
    error.set("properties", properties);
    error.set("required", required);
    let mut outer = Value::object();
    outer.set("type", "object");
    outer.set("description", description);
    let mut props = Value::object();
    props.set("error", error);
    outer.set("properties", props);
    outer.set("required", vec![Value::from("error")]);
    outer
}

/// A route's placeholders and its input's header and query fields, as
/// OpenAPI parameters, with its body's schema set on `out` when it reads
/// one: the same for the route and its `…/confirmation` (area 8).
fn inputs(
    wire: &Wire<'_>,
    lookup: &Lookup<'_>,
    route: &RouteModel,
    refs: &mut BTreeSet<Key>,
    out: &mut Value,
) -> Vec<Value> {
    let mut parameters = Vec::new();
    for (name, ty) in route.params() {
        let mut parameter = Value::object();
        parameter.set("name", name);
        parameter.set("in", "path");
        parameter.set("required", true);
        parameter.set("schema", constrained(wire, &type_ref(lookup, ty), refs));
        parameters.push(parameter);
    }
    let input_key = route
        .input
        .as_ref()
        .and_then(|input| declaration_key(lookup, input));
    if let Some(key) = &input_key {
        for field in wire.fields(key) {
            let Detail::Field {
                optional,
                default,
                header,
                ..
            } = &field.detail
            else {
                continue;
            };
            let name = field.name.rsplit('.').next().unwrap_or(&field.name);
            let place = match (header, route.method.reads_query()) {
                (Some(_), _) => "header",
                (None, true) => "query",
                (None, false) => continue,
            };
            let mut parameter = Value::object();
            parameter.set("name", header.clone().unwrap_or_else(|| name.to_string()));
            parameter.set("in", place);
            parameter.set_some("required", !optional && default.is_none());
            parameter.set("schema", constrained(wire, &field_type(field), refs));
            // A header is named by the header, so the field it fills is
            // named beside it: a client names it as a route test does.
            if header.is_some() {
                parameter.set("x-jadpo-field", name);
            }
            parameters.push(parameter);
        }
        if !route.method.reads_query() {
            let mut body = Value::object();
            body.set("required", true);
            let mut json = Value::object();
            json.set("schema", reference(&wire.name(key)));
            let mut content = Value::object();
            content.set("application/json", json);
            body.set("content", content);
            out.set("requestBody", body);
            refs.insert(key.clone());
        }
    }
    parameters
}

/// The schema name of a bot-checked route's refusal (area 16, "Bot
/// protection"; chunk C5).
const BOT_CHECK_FAILED: &str = "BotCheckFailed";

/// When a bot-checked route answers `bot_check_failed`.
const BOT_CHECK_FAILED_WHEN: &str = "The request came without the challenge widget's token in `X-Bot-Check`, or with one its provider didn't pass; nothing ran.";

/// The `X-Bot-Check` header a bot-checked route reads (area 16).
fn bot_check_parameter() -> Value {
    let mut parameter = Value::object();
    parameter.set("name", jadpo_std::bot_check::HEADER);
    parameter.set("in", "header");
    parameter.set(
        "description",
        "The token the challenge widget gave the browser, checked with its provider before anything runs; each token is used once.",
    );
    parameter.set("required", true);
    let mut schema = Value::object();
    schema.set("type", "string");
    schema.set("maxLength", jadpo_std::bot_check::TOKEN_LIMIT as i64);
    parameter.set("schema", schema);
    parameter
}

/// A generated operation Jadpo checks for bots once `bot_check:` names a
/// connection (area 16, "Bot protection"): it reads `X-Bot-Check`, and
/// answers 403 `bot_check_failed`.
fn bot_checked(operation: &mut Value, failure_schemas: &mut BTreeMap<String, Value>) {
    failure_schemas.insert(
        BOT_CHECK_FAILED.to_string(),
        envelope(jadpo_std::bot_check::FAILED, BOT_CHECK_FAILED_WHEN, None),
    );
    let mut parameters: Vec<Value> = operation
        .get("parameters")
        .and_then(Value::as_array)
        .map(<[Value]>::to_vec)
        .unwrap_or_default();
    parameters.push(bot_check_parameter());
    operation.set("parameters", parameters);
    let mut responses = operation
        .get("responses")
        .cloned()
        .unwrap_or_else(Value::object);
    if responses.get("403").is_none() {
        responses.set(
            "403",
            response(
                &format!("Fails with `{}`.", jadpo_std::bot_check::FAILED),
                Some(reference(BOT_CHECK_FAILED)),
            ),
        );
    }
    operation.set("responses", responses);
}

/// The schema name of a confirmed route's refusal (area 8).
const CONFIRMATION_REQUIRED: &str = "ConfirmationRequired";

/// When a confirmed route answers `confirmation_required`.
const CONFIRMATION_REQUIRED_WHEN: &str = "The request came without the device's answer for it, with one that doesn't check or isn't from one of the signed-in person's own passkeys, or with one used already or older than two minutes.";

/// A confirmed route's generated `<path>/confirmation` (area 8, "Confirm
/// one request with a passkey"), asked with its method: it reads the
/// route's own input and answers with the options for
/// `navigator.credentials.get()`.
fn confirmation_operation(
    wire: &Wire<'_>,
    lookup: &Lookup<'_>,
    route: &RouteModel,
    methods: &[jadpo_std::AuthenticationMethod],
    refs: &mut BTreeSet<Key>,
    failure_schemas: &mut BTreeMap<String, Value>,
) -> Value {
    let mut out = Value::object();
    let id: Vec<String> = std::iter::once(route.method.word().to_ascii_lowercase())
        .chain(route.segments.iter().map(|segment| match segment {
            Segment::Fixed(text) => text.replace('-', "_"),
            Segment::Param { name, .. } => format!("by_{name}"),
        }))
        .chain(std::iter::once(
            jadpo_std::http::CONFIRMATION_SEGMENT.to_string(),
        ))
        .collect();
    out.set("operationId", id.join("_"));
    out.set(
        "description",
        format!(
            "Gives the options for `navigator.credentials.get()` that confirm one request to `{}` with this input, listing the signed-in person's passkeys and bound to them, the route and a digest of the input; the challenge is used once and expires after two minutes.",
            route.label()
        ),
    );
    out.set("x-jadpo-generated", true);
    out.set("x-jadpo-changes", true);
    let parameters = inputs(wire, lookup, route, refs, &mut out);
    out.set_some("parameters", parameters);
    let mut responses = Value::object();
    let mut options = Value::object();
    options.set("type", "object");
    options.set(
        "description",
        "`{ publicKey }`, as `PublicKeyCredential.parseRequestOptionsFromJSON()` reads `publicKey`.",
    );
    responses.set(
        "200",
        response(
            "WebAuthn's request options under `publicKey`.",
            Some(options),
        ),
    );
    let mut failures: Vec<(&str, &str, &str, &str)> = vec![(
        "403",
        CONFIRMATION_REQUIRED,
        jadpo_std::http::CONFIRMATION_REQUIRED,
        "The signed-in person has no passkey to confirm the request with.",
    )];
    use jadpo_std::AuthenticationMethod as M;
    let users = methods.iter().any(|method| {
        matches!(
            method,
            M::BrowserSession | M::ApiToken | M::ExternalToken | M::OauthToken
        )
    });
    for (status, name, code, description, when) in SIGN_IN {
        let answers = match when {
            When::Always | When::Users => true,
            When::CookieWrite => methods.contains(&M::BrowserSession),
            When::External => methods.contains(&M::ExternalToken),
            When::OtherKind => methods.contains(&M::ServiceKey) && users,
            When::Services => false,
        };
        if answers {
            failures.push((status, name, code, description));
        }
    }
    let mut by_status: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    for (status, name, code, description) in failures {
        if name != CONFIRMATION_REQUIRED {
            failure_schemas.insert(name.to_string(), envelope(code, description, None));
        } else {
            failure_schemas
                .entry(name.to_string())
                .or_insert_with(|| envelope(code, CONFIRMATION_REQUIRED_WHEN, None));
        }
        by_status.entry(status).or_default().push((code, name));
    }
    for (status, mut failures) in by_status {
        failures.sort();
        failures.dedup();
        let mut schemas: Vec<Value> = failures.iter().map(|(_, name)| reference(name)).collect();
        let codes: Vec<String> = failures
            .iter()
            .map(|(code, _)| format!("`{code}`"))
            .collect();
        let schema = if schemas.len() == 1 {
            schemas.remove(0)
        } else {
            let mut any = Value::object();
            any.set("oneOf", schemas);
            any
        };
        responses.set(
            status,
            response(
                &format!("Fails with {}.", crate::and_list(&codes)),
                Some(schema),
            ),
        );
    }
    responses.set("400", shared_response("InvalidRequest"));
    responses.set("412", shared_response("PreconditionFailed"));
    responses.set("413", shared_response("RequestTooLarge"));
    responses.set("422", shared_response("InvalidInput"));
    responses.set("429", shared_response("RateLimited"));
    responses.set("500", shared_response("InternalFault"));
    responses.set("503", shared_response("Unavailable"));
    responses.set("504", shared_response("DeadlineExceeded"));
    out.set("responses", responses);
    out
}

#[allow(clippy::too_many_arguments)]
fn operation(
    wire: &Wire<'_>,
    lookup: &Lookup<'_>,
    route: &RouteModel,
    key_required: bool,
    facts: &Facts,
    methods: &[jadpo_std::AuthenticationMethod],
    refs: &mut BTreeSet<Key>,
    failure_schemas: &mut BTreeMap<String, Value>,
) -> Value {
    let mut out = Value::object();
    let id: Vec<String> = std::iter::once(route.method.word().to_ascii_lowercase())
        .chain(route.segments.iter().map(|segment| match segment {
            Segment::Fixed(text) => text.replace('-', "_"),
            Segment::Param { name, .. } => format!("by_{name}"),
        }))
        .collect();
    out.set("operationId", id.join("_"));
    out.set_some("description", route.doc.as_deref());

    let mut parameters = inputs(wire, lookup, route, refs, &mut out);
    // A person confirms it with a passkey (area 8, "Confirm one request
    // with a passkey"): the device's answer comes in a header.
    if route.confirm {
        let mut parameter = Value::object();
        parameter.set("name", jadpo_std::http::CONFIRMATION_HEADER);
        parameter.set("in", "header");
        parameter.set(
            "description",
            "The device's answer to the options `<path>/confirmation` gave for this request, as WebAuthn's `PublicKeyCredential.toJSON()` writes it, in base64: used once, within two minutes, by one of the signed-in person's own passkeys.",
        );
        parameter.set("required", true);
        let mut schema = Value::object();
        schema.set("type", "string");
        parameter.set("schema", schema);
        parameters.push(parameter);
        out.set("x-jadpo-confirm", jadpo_std::Confirmation::Passkey.name());
    }
    // The challenge widget's token, checked before it runs (area 16, "Bot
    // protection").
    if route.bot_check {
        parameters.push(bot_check_parameter());
        out.set("x-jadpo-bot-check", true);
    }
    // Every write honours an `Idempotency-Key` (area 7, "Idempotent writes").
    let writes = route.method != jadpo_std::HttpMethod::Get;
    if writes {
        let mut parameter = Value::object();
        parameter.set("name", "Idempotency-Key");
        parameter.set("in", "header");
        parameter.set(
            "description",
            match facts.keys {
                // A repeat runs `answer:` again rather than replaying a
                // body (area 7, "Waiting for follow-on work").
                Keys::Kept if route.settle.is_some() => "Makes a retry safe: for 24 hours a repeat with the same key and request doesn't run the action again, but answers with `answer:` run again, showing how far the work has got, and the first response's status.",
                Keys::Kept => "Makes a retry safe: a repeat with the same key and request gets the first response for 24 hours instead of running again.",
                // A stream is never kept (area 7, "Streaming a model's
                // answer").
                Keys::Claimed if route.output.as_ref().is_some_and(super::streams) => "Keeps a retry from running alongside the first request until its action has committed; a stream isn't kept, so a retry once it has started runs again.",
                Keys::Claimed => "Keeps a retry from running alongside the first request; the response isn't kept, since it starts or ends a session or carries a new credential, so a retry once the first has finished runs again.",
                Keys::Nothing => "Accepted, but nothing is kept: the route writes no store, so running it again changes nothing.",
                Keys::Derived => "Accepted, but nothing is kept, since the application names no store to keep it in (`events: { store: }`): the route's calls out go under keys derived from it, so a provider that keeps keys acts once for a repeat with the same key.",
            },
        );
        parameter.set_some("required", key_required);
        let mut schema = Value::object();
        schema.set("type", "string");
        schema.set("minLength", 1u32);
        schema.set("maxLength", jadpo_std::http::IDEMPOTENCY_KEY_MAX);
        parameter.set("schema", schema);
        parameters.push(parameter);
        out.set(
            "x-jadpo-idempotency",
            idempotency_extension(key_required, facts.keys),
        );
    }
    out.set("x-jadpo-changes", writes);
    if route.immutable {
        out.set("x-jadpo-cache", "immutable");
    }
    out.set_some("parameters", parameters);

    let mut responses = Value::object();
    let success = route.status.code().to_string();
    match (&route.output, &route.settle) {
        // Raw bytes for a body (area 7, "Sending raw bytes"), which no
        // schema describes; `sends:` never goes with `settle:`.
        (Some(output), _) if route.sends.is_some() => {
            if let Some(sends) = &route.sends {
                let name = wire.render(&type_ref(lookup, output), &mut BTreeSet::new());
                responses.set(&success, sends_response(name, sends, route.immutable));
            }
        }
        // A route that waits for its work answers `answer:`'s result
        // either way, and 202 when the work hadn't settled in time (area
        // 7, "Waiting for follow-on work").
        (Some(output), Some(settle)) => {
            let schema = constrained(wire, &type_ref(lookup, output), refs);
            responses.set(
                &success,
                response(
                    "Success, once the work it set off has settled.",
                    Some(schema.clone()),
                ),
            );
            responses.set(
                "202",
                response(
                    &format!(
                        "Accepted: the work it set off hadn't settled within {}; the body is what it has done so far, and the work carries on.",
                        jadpo_std::Dur {
                            millis: i128::from(settle.within_ms)
                        }
                    ),
                    Some(schema),
                ),
            );
        }
        // A model's answer, as server-sent events (area 7, "Streaming a
        // model's answer"; chunk 5.5v6).
        (Some(output), None) if super::streams(output) => {
            responses.set(&success, stream_response());
        }
        (Some(output), None) => {
            let mut answer = response(
                "Success.",
                Some(constrained(wire, &type_ref(lookup, output), refs)),
            );
            if route.immutable {
                answer.set("headers", kept_headers(Value::object()));
            }
            responses.set(&success, answer);
        }
        (None, _) => responses.set(&success, response("Success, with no content.", None)),
    }
    // Declared failures, under their statuses.
    let mut by_status: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for failure in &route.fails {
        let Some(key) = declaration_key(lookup, failure) else {
            continue;
        };
        let Some(Detail::Type {
            failure: Some(detail),
            ..
        }) = wire.node(&key).map(|node| &node.detail)
        else {
            continue;
        };
        let Some(status) = detail.status else {
            continue;
        };
        let name = wire.name(&key);
        let mut details = Value::object();
        details.set("type", "object");
        let mut properties = Value::object();
        let mut required = Vec::new();
        for field in wire.fields(&key) {
            if let Detail::Field {
                section: Some(Section::Client),
                ..
            } = &field.detail
            {
                let field_name = field.name.rsplit('.').next().unwrap_or(&field.name);
                properties.set(field_name, constrained(wire, &field_type(field), refs));
                required.push(Value::from(field_name));
            }
        }
        let details = (!required.is_empty()).then(|| {
            details.set("properties", properties);
            details.set("required", required);
            details
        });
        let mut schema = envelope(
            &detail.code,
            detail.message.as_deref().unwrap_or(&detail.code),
            details,
        );
        let mut marked = Value::object();
        marked.set("code", detail.code.as_str());
        marked.set_some("kind", detail.kind.as_deref());
        schema.set("x-jadpo-failure", marked);
        failure_schemas.insert(name.clone(), schema);
        by_status
            .entry(status.to_string())
            .or_default()
            .push((detail.code.clone(), name));
    }
    // Signing in (area 8).
    if route.authentication.needs_caller() {
        use jadpo_std::AuthenticationMethod as M;
        let users = methods.iter().any(|method| {
            matches!(
                method,
                M::BrowserSession | M::ApiToken | M::ExternalToken | M::OauthToken
            )
        });
        let services = methods.contains(&M::ServiceKey)
            || (facts.oauth_services && methods.contains(&M::OauthToken));
        for (status, name, code, description, when) in SIGN_IN {
            let answers = match when {
                When::Always => true,
                When::CookieWrite => writes && methods.contains(&M::BrowserSession),
                When::External => methods.contains(&M::ExternalToken),
                When::Users => users,
                When::Services => services,
                When::OtherKind => match route.caller {
                    Some(PrincipalKind::User) => services,
                    Some(PrincipalKind::Service) => users,
                    None => false,
                },
            };
            if !answers {
                continue;
            }
            failure_schemas.insert(name.to_string(), envelope(code, description, None));
            by_status
                .entry(status.to_string())
                .or_default()
                .push((code.to_string(), name.to_string()));
        }
    }
    // Policy (area 9): a create, a change to a record the action loaded,
    // or an action listed under `actions:` can be refused.
    if facts.refuses {
        failure_schemas.insert(
            "PolicyRefused".to_string(),
            envelope(
                "not_permitted",
                "Policy doesn't let the caller do this.",
                None,
            ),
        );
        by_status
            .entry("403".to_string())
            .or_default()
            .push(("not_permitted".to_string(), "PolicyRefused".to_string()));
    }
    // A request a person didn't confirm with their passkey (area 8).
    if route.confirm {
        failure_schemas.insert(
            CONFIRMATION_REQUIRED.to_string(),
            envelope(
                jadpo_std::http::CONFIRMATION_REQUIRED,
                CONFIRMATION_REQUIRED_WHEN,
                None,
            ),
        );
        by_status.entry("403".to_string()).or_default().push((
            jadpo_std::http::CONFIRMATION_REQUIRED.to_string(),
            CONFIRMATION_REQUIRED.to_string(),
        ));
    }
    // A request whose challenge token didn't pass (area 16).
    if route.bot_check {
        failure_schemas.insert(
            BOT_CHECK_FAILED.to_string(),
            envelope(jadpo_std::bot_check::FAILED, BOT_CHECK_FAILED_WHEN, None),
        );
        by_status.entry("403".to_string()).or_default().push((
            jadpo_std::bot_check::FAILED.to_string(),
            BOT_CHECK_FAILED.to_string(),
        ));
    }
    // A store that can't answer, or a change found as the action commits
    // more times than the budget allows.
    if facts.store {
        by_status
            .entry("503".to_string())
            .or_default()
            .push(("unavailable".to_string(), "Unavailable".to_string()));
    }
    if writes && facts.keys != Keys::Nothing {
        by_status
            .entry("409".to_string())
            .or_default()
            .push(("conflict".to_string(), "IdempotencyKeyInFlight".to_string()));
        by_status.entry("422".to_string()).or_default().push((
            "idempotency_key_reused".to_string(),
            "IdempotencyKeyReused".to_string(),
        ));
    }
    for (status, mut failures) in by_status {
        failures.sort();
        let mut schemas: Vec<Value> = failures.iter().map(|(_, name)| reference(name)).collect();
        if status == "422" {
            schemas.insert(0, reference("InvalidInput"));
        }
        let codes: Vec<String> = failures
            .iter()
            .map(|(code, _)| format!("`{code}`"))
            .collect();
        let schema = if schemas.len() == 1 {
            schemas.remove(0)
        } else {
            let mut any = Value::object();
            any.set("oneOf", schemas);
            any
        };
        responses.set(
            &status,
            response(
                &format!("Fails with {}.", crate::and_list(&codes)),
                Some(schema),
            ),
        );
    }
    // Any request can be unreadable or too large, and a query string or
    // body a route doesn't read is unknown input.
    responses.set("400", shared_response("InvalidRequest"));
    responses.set("412", shared_response("PreconditionFailed"));
    responses.set("413", shared_response("RequestTooLarge"));
    if responses.get("422").is_none() {
        responses.set("422", shared_response("InvalidInput"));
    }
    responses.set("429", shared_response("RateLimited"));
    responses.set("500", shared_response("InternalFault"));
    responses.set("504", shared_response("DeadlineExceeded"));
    out.set("responses", responses);
    out
}

/// A `WEBSOCKET` route's operation (area 7, "OpenAPI, the record and the
/// client"): a `GET` answering 101, with what each message is and its
/// reply in `x-jadpo-websocket`'s `input` and `output`, and the channel it
/// hears, `heard`, its wire name and message type, as its `channel`, since
/// OpenAPI 3.1 has no field for a socket's messages. Its responses are the
/// upgrade's: a message's own failures come back as frames on the open
/// socket.
fn socket_operation(
    wire: &Wire<'_>,
    lookup: &Lookup<'_>,
    (route, heard): (&RouteModel, Option<(String, String)>),
    methods: &[jadpo_std::AuthenticationMethod],
    refs: &mut BTreeSet<Key>,
    failure_schemas: &mut BTreeMap<String, Value>,
) -> Value {
    let mut out = Value::object();
    let id: Vec<String> = std::iter::once(route.word().to_ascii_lowercase())
        .chain(route.segments.iter().map(|segment| match segment {
            Segment::Fixed(text) => text.replace('-', "_"),
            Segment::Param { name, .. } => format!("by_{name}"),
        }))
        .collect();
    out.set("operationId", id.join("_"));
    out.set_some("description", route.doc.as_deref());
    let mut parameters = Vec::new();
    for (name, ty) in route.params() {
        let mut parameter = Value::object();
        parameter.set("name", name);
        parameter.set("in", "path");
        parameter.set("required", true);
        parameter.set("schema", constrained(wire, &type_ref(lookup, ty), refs));
        parameters.push(parameter);
    }
    out.set_some("parameters", parameters);
    out.set("x-jadpo-changes", true);
    let mut socket = Value::object();
    if let Some(key) = route
        .input
        .as_ref()
        .and_then(|input| declaration_key(lookup, input))
    {
        socket.set("input", reference(&wire.name(&key)));
        refs.insert(key);
    }
    // `Unit`'s reply has no `data`, so it has no schema.
    if let Some(output) = &route.output {
        socket.set("output", constrained(wire, &type_ref(lookup, output), refs));
    }
    // Each channel message is `{"type": <wire name>, "id", "data"}`.
    let hears = heard.is_some();
    if let Some((wire_name, message)) = heard {
        let mut channel = Value::object();
        channel.set("type", wire_name);
        if let Some(key) = declaration_key(lookup, &message) {
            channel.set("data", reference(&wire.name(&key)));
            refs.insert(key);
        }
        socket.set("channel", channel);
    }
    out.set("x-jadpo-websocket", socket);

    let mut responses = Value::object();
    responses.set(
        "101",
        response(
            if route.listens() {
                "Switching Protocols: the socket is open, and its client only listens: it sends no message but `{\"type\": \"ping\"}`, and one holding `data` is answered with `{\"type\": \"failure\", \"id\", \"error\"}`, `invalid_request`. Each message of its channel comes as `{\"type\", \"id\", \"data\"}`, `type` and `data` what `x-jadpo-websocket` gives as its `channel`."
            } else if hears {
                "Switching Protocols: the socket is open. Each message from the client is one JSON text frame `{\"id\", \"data\"}`, `data` what `x-jadpo-websocket` gives as its `input`; each is answered with `{\"type\": \"reply\", \"id\", \"data\"}`, `data` its reply, or `{\"type\": \"failure\", \"id\", \"error\"}`. Each message of its channel comes as `{\"type\", \"id\", \"data\"}`, `type` and `data` what `x-jadpo-websocket` gives as its `channel`."
            } else {
                "Switching Protocols: the socket is open. Each message from the client is one JSON text frame `{\"id\", \"data\"}`, `data` what `x-jadpo-websocket` gives as its `input`; each is answered with `{\"type\": \"reply\", \"id\", \"data\"}`, `data` its reply, or `{\"type\": \"failure\", \"id\", \"error\"}`."
            },
            None,
        ),
    );
    let mut by_status: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    if route.authentication.needs_caller() {
        use jadpo_std::AuthenticationMethod as M;
        let users = methods.iter().any(|method| {
            matches!(
                method,
                M::BrowserSession | M::ApiToken | M::ExternalToken | M::OauthToken
            )
        });
        let services = methods.contains(&M::ServiceKey) || methods.contains(&M::OauthToken);
        for (status, name, code, description, when) in SIGN_IN {
            let answers = match when {
                When::Always => true,
                // A browser opens a socket with its session's cookie, and
                // its `Origin` is checked as a write's is.
                When::CookieWrite => methods.contains(&M::BrowserSession),
                When::External => methods.contains(&M::ExternalToken),
                When::Users => users,
                When::Services => services,
                When::OtherKind => match route.caller {
                    Some(PrincipalKind::User) => services,
                    Some(PrincipalKind::Service) => users,
                    None => false,
                },
            };
            if !answers {
                continue;
            }
            failure_schemas.insert(name.to_string(), envelope(code, description, None));
            by_status
                .entry(status.to_string())
                .or_default()
                .push((code.to_string(), name.to_string()));
        }
    }
    // A caller who may not hear its channel is refused the socket.
    if hears {
        failure_schemas.insert(
            CHANNEL_NOT_PERMITTED.to_string(),
            envelope(
                "not_permitted",
                "The caller may not hear the channel the socket subscribes to.",
                None,
            ),
        );
        by_status.entry("403".to_string()).or_default().push((
            "not_permitted".to_string(),
            CHANNEL_NOT_PERMITTED.to_string(),
        ));
    }
    for (status, mut failures) in by_status {
        failures.sort();
        let mut schemas: Vec<Value> = failures.iter().map(|(_, name)| reference(name)).collect();
        let codes: Vec<String> = failures
            .iter()
            .map(|(code, _)| format!("`{code}`"))
            .collect();
        let schema = if schemas.len() == 1 {
            schemas.remove(0)
        } else {
            let mut any = Value::object();
            any.set("oneOf", schemas);
            any
        };
        responses.set(
            &status,
            response(
                &format!("Fails with {}.", crate::and_list(&codes)),
                Some(schema),
            ),
        );
    }
    failure_schemas.insert(
        UPGRADE_REQUIRED.to_string(),
        envelope(
            jadpo_std::http::UPGRADE_REQUIRED,
            UPGRADE_REQUIRED_WHEN,
            None,
        ),
    );
    responses.set("400", shared_response("InvalidRequest"));
    responses.set(
        "426",
        response(UPGRADE_REQUIRED_WHEN, Some(reference(UPGRADE_REQUIRED))),
    );
    responses.set("429", shared_response("RateLimited"));
    responses.set("500", shared_response("InternalFault"));
    responses.set(
        "503",
        response(
            "The server holds as many sockets as it can, or a store signing in needs can't be reached; try again after `Retry-After`.",
            Some(reference("Unavailable")),
        ),
    );
    out.set("responses", responses);
    out
}

/// The schema name of a socket's refusal of a plain `GET` (area 7,
/// "Opening the socket").
const UPGRADE_REQUIRED: &str = "UpgradeRequired";

/// The schema name of a socket's refusal of a caller who may not hear its
/// channel (area 9, "Who may subscribe to a channel").
const CHANNEL_NOT_PERMITTED: &str = "ChannelNotPermitted";

/// When a `WEBSOCKET` route answers `upgrade_required`.
const UPGRADE_REQUIRED_WHEN: &str = "A `GET` that doesn't ask to upgrade to a WebSocket, as RFC 6455 says: this path opens a socket.";

/// A field's or placeholder's schema with `x-jadpo-constraints`: its type
/// and rules as the API record writes them (`Text { min_length: 1,
/// max_length: 200 }`, `List<TodoView>`, `Money?`), which say exactly
/// what JSON Schema can only approximate (area 7, chunk 7.2).
fn constrained(wire: &Wire<'_>, ty: &jadpo_graph::TypeRef, refs: &mut BTreeSet<Key>) -> Value {
    let mut schema = wire.schema(ty, refs);
    schema.set("x-jadpo-constraints", wire.render(ty, refs));
    schema
}

/// The schema of the object or enum `key` names, as its component in a
/// document: what `ai.generate` asks a model to answer in too (area 21,
/// "Typed output"; chunk 5.5v3).
pub fn component_schema(wire: &Wire<'_>, key: &Key, refs: &mut BTreeSet<Key>) -> Value {
    match super::wire::issued_of(key) {
        Some(issued) => super::wire::issued_schema(issued),
        None => type_schema(wire, key, refs),
    }
}

/// An object's or enum's schema.
fn type_schema(wire: &Wire<'_>, key: &Key, refs: &mut BTreeSet<Key>) -> Value {
    let Some(node) = wire.node(key) else {
        return Value::object();
    };
    let mut out = Value::object();
    // OpenAPI can't say most rules across an object's fields, so the
    // description lists them as written (area 2, "Rules across fields").
    let mut rules: Vec<(u32, String)> = wire
        .graph
        .find(key)
        .into_iter()
        .flat_map(|id| wire.graph.children(id))
        .filter_map(|child| {
            let child = wire.graph.node(child);
            match &child.detail {
                Detail::Rule { order, condition } => Some((
                    *order,
                    format!(
                        "`{}`: `{condition}`",
                        child.name.rsplit('.').next().unwrap_or(&child.name)
                    ),
                )),
                _ => None,
            }
        })
        .collect();
    rules.sort();
    let rules: Vec<String> = rules.into_iter().map(|(_, rule)| rule).collect();
    let description = match (node.doc.as_deref(), rules.is_empty()) {
        (doc, true) => doc.map(str::to_string),
        (None, false) => Some(format!("Rules across its fields: {}.", rules.join("; "))),
        (Some(doc), false) => Some(format!(
            "{doc}\n\nRules across its fields: {}.",
            rules.join("; ")
        )),
    };
    out.set_some("description", description.as_deref());
    match &node.detail {
        Detail::Type {
            base: Base::Enum, ..
        } => {
            let variants = wire.variants(key);
            if variants.iter().all(|(_, fields)| fields.is_empty()) {
                out.set("type", "string");
                out.set(
                    "enum",
                    variants
                        .into_iter()
                        .map(|(name, _)| Value::from(name))
                        .collect::<Vec<_>>(),
                );
            } else {
                // A variant without fields is sent as its name, one with
                // fields as an object tagged with it.
                let options: Vec<Value> = variants
                    .into_iter()
                    .map(|(name, fields)| {
                        if fields.is_empty() {
                            let mut plain = Value::object();
                            plain.set("type", "string");
                            plain.set("const", name.as_str());
                            return plain;
                        }
                        let mut tag = Value::object();
                        tag.set("const", name.as_str());
                        let mut properties = Value::object();
                        properties.set("tag", tag);
                        let mut required = vec![Value::from("tag")];
                        for field in fields {
                            if let Detail::Field { .. } = &field.detail {
                                let field_name =
                                    field.name.rsplit('.').next().unwrap_or(&field.name);
                                properties
                                    .set(field_name, constrained(wire, &field_type(field), refs));
                                required.push(Value::from(field_name));
                            }
                        }
                        let mut option = Value::object();
                        option.set("type", "object");
                        option.set("properties", properties);
                        option.set("required", required);
                        option.set("additionalProperties", false);
                        option
                    })
                    .collect();
                out.set("oneOf", options);
            }
        }
        detail => {
            let input = matches!(
                detail,
                Detail::Type {
                    base: Base::Input,
                    ..
                }
            );
            out.set("type", "object");
            let mut properties = Value::object();
            let mut required = Vec::new();
            for field in wire.fields(key) {
                let Detail::Field {
                    optional,
                    default,
                    header,
                    ..
                } = &field.detail
                else {
                    continue;
                };
                if header.is_some() {
                    continue;
                }
                let field_name = field.name.rsplit('.').next().unwrap_or(&field.name);
                let mut schema = constrained(wire, &field_type(field), refs);
                if let Some(default) = default {
                    schema.set(
                        "description",
                        format!("Defaults to {}.", default.render(&|key| wire.name(key))),
                    );
                }
                properties.set(field_name, schema);
                if !(input && (*optional || default.is_some())) {
                    required.push(Value::from(field_name));
                }
            }
            out.set("properties", properties);
            out.set_some("required", required);
            out.set("additionalProperties", false);
        }
    }
    out
}

/// What titles the documents: the application's name, its folder's until
/// `app.jadpo` gives one (area 7, "OpenAPI").
pub fn title(db: &dyn Db, project: Project) -> String {
    let name = project.name(db);
    if name.is_empty() {
        "Jadpo application".to_string()
    } else {
        name.clone()
    }
}

/// One API's document, and its text as `jadpo check` writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub api: String,
    pub document: Value,
    pub text: String,
}

/// [`documents`] under the project's own [`title`], each with its text:
/// kept, since every plan holds them (chunk 9.5b).
#[salsa::tracked(returns(ref))]
pub fn written(db: &dyn Db, project: Project) -> Vec<Written> {
    documents(db, project, &title(db, project))
        .into_iter()
        .map(|(api, document)| Written {
            api,
            text: document.to_document(),
            document,
        })
        .collect()
}

/// Every API's document, by API name, each at the version its record
/// gives, titled `title`.
pub fn documents(db: &dyn Db, project: Project, title: &str) -> Vec<(String, Value)> {
    super::record::record_texts(db, project)
        .iter()
        .filter_map(|(api, text)| {
            let version = super::record::openapi_version(text);
            Some((api.clone(), document(db, project, api, title, &version)?))
        })
        .collect()
}
