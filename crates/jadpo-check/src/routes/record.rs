//! The public API record (areas 7 and 18): each API's committed, readable
//! record, `api/<api>.jadpo_record`, of its routes, the fields they take
//! and send, and the failure codes they can answer with, in the record
//! format (`record api 1`). `jadpo check` fails while a record disagrees
//! with the routes (`record.out_of_date`, [`crate::records`]) and `jadpo
//! api update` rewrites it, so every change to the API is a diff of one
//! file.
//!
//! An entry `api <name>` says how clients sign in to it (one
//! `authentication` fact per method, chunk 4.9) and whether its writes
//! must send an `Idempotency-Key` (`idempotency required`); a route for
//! one kind of caller says which (`caller user`), and a route a person
//! confirms with a passkey says so (`confirm passkey`), beside the
//! `…/confirmation` the runtime answers for it (`generated confirmation`).
//! A route, or an API in its `api` entry, whose rate limits are turned
//! off says so (`rate_limit none`, area 16), the change a person accepts.
//!
//! The record is the wire contract, so a field shows what a client sends
//! or reads (`Text { max_length: 200 }`), not the name of the type behind
//! it; objects and enums have an entry of their own. Everything is sorted
//! (routes by path, then method; types, fields and variants by born name;
//! failures by code), so reordering source changes nothing. It holds no
//! version: the OpenAPI document's version is a hash of the record
//! ([`openapi_version`]). A breaking change also needs a person's
//! acceptance (area 18), which comes after the first build.

use std::collections::{BTreeMap, BTreeSet};

use jadpo_db::record::{self as format, Entry};
use jadpo_db::{Db, Project};
use jadpo_graph::{Base, Detail, Key, Kind, Section};

use super::generated::Generating;
use super::wire::Wire;
use super::{GroupModel, RouteModel, Segment, groups, routes_clean};
use crate::graph::{declaration_key, type_ref};
use crate::lookups::Lookup;

/// The folder records live in.
pub const FOLDER: &str = "api";

/// The line under a route, or an API's `api` entry, whose rate limits are
/// off.
pub const RATE_LIMIT_NONE: &str = "rate_limit none";

/// An API's record file: `api/main.jadpo_record`.
pub fn path(api: &str) -> String {
    format!("{FOLDER}/{api}{}", format::EXTENSION)
}

/// What an API's record header says it is generated from.
pub fn from(api: &str) -> String {
    format!("the routes of API {api}")
}

/// The OpenAPI document's version for a record: the first 12 hex digits
/// of the SHA-256 of its text, computed at build and never stored, so two
/// branches changing the API never conflict on a counter.
pub fn openapi_version(text: &str) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(format::normalise(text).as_bytes());
    digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()[..12]
        .to_string()
}

/// Each API's record, by API name, for every API that has routes. Empty
/// unless every route reads cleanly.
#[salsa::tracked(returns(ref))]
pub fn record_texts(db: &dyn Db, project: Project) -> BTreeMap<String, String> {
    if !routes_clean(db, project) {
        return BTreeMap::new();
    }
    let graph = crate::graph::graph(db, project);
    let lookup = Lookup::new(db, project);
    let groups = groups(db, project);
    let mut by_api: BTreeMap<String, Vec<(&GroupModel, &RouteModel)>> = BTreeMap::new();
    for (group, route) in groups.routes() {
        by_api
            .entry(group.api.clone())
            .or_default()
            .push((group, route));
    }
    let wire = Wire {
        graph,
        locales: crate::locales::locales(db, project).plan.as_ref(),
    };
    let apis = super::api_table(db, project);
    // What the runtime answers itself in each API: the APIs with none of
    // their own routes but sign-in's or the webhooks get a record too.
    let mut generating = super::generated::generating(db, project);
    for api in generating.keys() {
        by_api.entry(api.clone()).or_default();
    }
    by_api
        .into_iter()
        .map(|(api, routes)| {
            // How clients sign in: switching a bearer-only API to cookies
            // changes what a browser's requests carry (area 8).
            let methods = super::apis::accepted_methods(db, project, &api);
            let generated: Vec<Generated> = generating
                .remove(&api)
                .unwrap_or_default()
                .iter()
                .flat_map(|what| match what {
                    Generating::Exchange => vec![exchange_entry()],
                    Generating::Passkey(path) => passkey_entries(path),
                    Generating::MagicLink { path, api_tokens } => {
                        magic_link_entries(path, *api_tokens)
                    }
                    Generating::Privacy { path, self_service } => {
                        privacy_entries(path, *self_service)
                    }
                    Generating::Provider(name) => provider_entries(name),
                    Generating::Grant(name) => grant_entries(name),
                    Generating::OAuth { register } => oauth_entries(*register),
                    Generating::Mcp(prefix) => mcp_entries(prefix),
                    Generating::Unsubscribe => vec![unsubscribe_entry()],
                    Generating::OpenApi(served) => vec![openapi_entry(served)],
                    Generating::Flags(served) => vec![flags_entry(db, project, served)],
                    Generating::Webhook(webhook) => vec![webhook_entry(webhook)],
                    Generating::Confirmation(route) => {
                        vec![confirmation_entry(&wire, &lookup, route)]
                    }
                })
                .collect();
            let mut head = Entry::new(format!("api {api}"));
            let mut names: Vec<&str> = methods.iter().map(|method| method.name()).collect();
            names.sort_unstable();
            for name in names {
                head.push(format!("authentication {name}"));
            }
            // Requiring a key changes what every write must send.
            if apis
                .get(&api)
                .is_some_and(|api| api.idempotency == jadpo_std::Idempotency::Required)
            {
                head.push("idempotency required");
            }
            // Its routes that write no limit of their own are limited by
            // nothing (area 16, "Turning a limit off").
            if apis.get(&api).and_then(|api| api.rate_limit) == Some(super::limit::Written::Off) {
                head.push(RATE_LIMIT_NONE);
            }
            let mut entries = Vec::new();
            if !head.members.is_empty() {
                entries.push(head);
            }
            let channels = crate::channels::analysis(db, project);
            entries.extend(write(&wire, &lookup, (routes, channels), generated));
            let text = format::write(&format::API, &from(&api), &entries);
            (api, text)
        })
        .collect()
}

fn method_order(route: &RouteModel) -> usize {
    // A socket's after the methods at its path, which no `GET` shares.
    if route.socket {
        return jadpo_std::HttpMethod::ALL.len();
    }
    jadpo_std::HttpMethod::ALL
        .iter()
        .position(|m| *m == route.method)
        .unwrap_or(0)
}

/// A route the runtime answers itself, as its API's record lists it:
/// where it sorts among the routes, its entry, and the entries of what it
/// answers with.
struct Generated {
    at: (String, usize),
    entry: Entry,
    sections: Vec<(String, Entry)>,
}

fn order_of(method: jadpo_std::HttpMethod) -> usize {
    jadpo_std::HttpMethod::ALL
        .iter()
        .position(|m| *m == method)
        .unwrap_or(0)
}

/// The generated `POST /auth/exchange` (area 8, "Ways to sign in"), as
/// its record lists it: the runtime's, for services.
/// A bulk email's one-click unsubscribe (area 16, "Bulk mail"; chunk
/// L2e), as the record lists it: anyone may post it, its token in the
/// query or the body.
fn unsubscribe_entry() -> Generated {
    let path = format!("/{}", jadpo_std::email::UNSUBSCRIBE_PATH.join("/"));
    Generated {
        entry: Entry::new(format!("POST {path}"))
            .with("generated unsubscribe")
            .with("authentication none")
            .with(format!(
                "input {} (body)",
                jadpo_std::email::EMAIL_UNSUBSCRIBE
            ))
            .with("status 204"),
        at: (path, order_of(jadpo_std::HttpMethod::Post)),
        sections: Vec::new(),
    }
}

fn exchange_entry() -> Generated {
    let path = format!("/{}", jadpo_std::http::EXCHANGE_PATH.join("/"));
    let token = jadpo_std::http::EXCHANGED_TOKEN;
    Generated {
        entry: Entry::new(format!("POST {path}"))
            .with("generated exchange")
            .with("caller service")
            .with(format!("output {token}"))
            .with("status 200"),
        at: (path, order_of(jadpo_std::HttpMethod::Post)),
        sections: vec![(
            token.to_string(),
            Entry::new(format!("output {token}"))
                .with("expires_at: Instant")
                .with("token: ServiceToken"),
        )],
    }
}

/// A route's path with each placeholder's wire type:
/// `/todos/{todo_id: Uuid}`.
fn typed_path(
    wire: &Wire<'_>,
    lookup: &Lookup<'_>,
    segments: &[Segment],
    refs: &mut BTreeSet<Key>,
) -> String {
    let path: String = segments
        .iter()
        .map(|segment| match segment {
            Segment::Fixed(text) => format!("/{text}"),
            Segment::Param { name, ty } => {
                format!("/{{{name}: {}}}", wire.render(&type_ref(lookup, ty), refs))
            }
        })
        .collect();
    if path.is_empty() {
        "/".to_string()
    } else {
        path
    }
}

/// Where a route's input comes from, as its record says it.
fn input_line(route: &RouteModel, input: &str) -> String {
    // A socket's messages, each its `data` (area 7, "WebSockets").
    if route.socket {
        return format!("input {input}");
    }
    let source = if route.method.reads_query() {
        "query"
    } else {
        "body"
    };
    format!("input {input} ({source})")
}

/// The generated `<path>/confirmation` of a route with `confirm:
/// Confirmation.passkey` (area 8, "Confirm one request with a passkey"),
/// as the record lists it: the runtime's, asked with the route's method,
/// reading its input and answering with WebAuthn's request options.
fn confirmation_entry(wire: &Wire<'_>, lookup: &Lookup<'_>, route: &RouteModel) -> Generated {
    let segments = route
        .confirmation_segments()
        .unwrap_or_else(|| route.segments.clone());
    let shown = typed_path(wire, lookup, &segments, &mut BTreeSet::new());
    let method = jadpo_std::http::confirmation_method(route.method);
    let mut entry = Entry::new(format!("{} {shown}", method.word()))
        .with("generated confirmation")
        .with("caller user");
    if let Some(input) = &route.input {
        entry.push(input_line(route, input));
    }
    entry.push(format!(
        "output {}",
        jadpo_std::http::PASSKEY_REQUEST_OPTIONS
    ));
    entry.push("status 200");
    Generated {
        at: (super::generated::confirmation_path(route), order_of(method)),
        entry,
        sections: Vec::new(),
    }
}

/// The generated `GET <prefix>/openapi.json` (area 7, "OpenAPI"), as the
/// record lists it: the runtime's, answering with the API's document.
fn openapi_entry(served: &super::served::Served) -> Generated {
    let path = served.path();
    let mut entry = Entry::new(format!("GET {path}")).with("generated openapi");
    if !served.authentication.needs_caller() {
        entry.push("authentication none");
    }
    entry.push("status 200");
    Generated {
        at: (path, order_of(jadpo_std::HttpMethod::Get)),
        entry,
        sections: Vec::new(),
    }
}

/// The generated `GET <prefix>/flags` (area 16, "Flags in browsers and
/// apps"; chunk B10), as the record lists it: the runtime's, answering
/// with each `client: true` flag by name and type, so turning one on or
/// off for clients is a change to the API.
fn flags_entry(db: &dyn Db, project: Project, served: &super::served::Served) -> Generated {
    let path = served.path();
    let mut entry = Entry::new(format!("GET {path}")).with("generated flags");
    if !served.authentication.needs_caller() {
        entry.push("authentication none");
    }
    entry.push("status 200");
    let flags = crate::flags::flags(db, project);
    let client: Vec<&crate::flags::Flag> = flags.flags.iter().filter(|flag| flag.client).collect();
    // A tenant's flags are asked for with `?tenant=` (chunk B17).
    if client.iter().any(|flag| flag.by_tenant) {
        entry.push("query tenant: Uuid");
    }
    for flag in client {
        if flag.by_tenant {
            entry.push(format!("flag {}: {} by tenant", flag.name, flag.ty));
        } else {
            entry.push(format!("flag {}: {}", flag.name, flag.ty));
        }
    }
    Generated {
        at: (path, order_of(jadpo_std::HttpMethod::Get)),
        entry,
        sections: Vec::new(),
    }
}

/// A connection's generated webhook (area 11, "Receiving from outside";
/// chunk 7.7), as the record lists it: the runtime's, its body the
/// provider's, checked by its signature, answered with no content.
fn webhook_entry(webhook: &crate::webhooks::WebhookModel) -> Generated {
    let path = webhook.path();
    Generated {
        entry: Entry::new(format!("POST {path}"))
            .with("generated webhook")
            .with(format!("connection {}", webhook.connection))
            .with("authentication signature")
            .with("status 204"),
        at: (path, order_of(jadpo_std::HttpMethod::Post)),
        sections: Vec::new(),
    }
}

/// The routes `passkey:` generates under `path` (area 8, "Passkeys"), as
/// the record lists them: the runtime's, each body and answer fixed.
fn passkey_entries(path: &[String]) -> Vec<Generated> {
    use jadpo_std::http::{PASSKEY_ID, PASSKEY_VIEW, PasskeyStep};
    PasskeyStep::ALL
        .into_iter()
        .map(|step| {
            let shown: String = step
                .segments(path)
                .iter()
                .map(|text| {
                    if text == PASSKEY_ID {
                        "/{passkey_id: Uuid}".to_string()
                    } else {
                        format!("/{text}")
                    }
                })
                .collect();
            let sorted: String = step
                .segments(path)
                .iter()
                .map(|text| format!("/{text}"))
                .collect();
            let mut entry =
                Entry::new(format!("{} {shown}", step.method().word())).with("generated passkey");
            if step.authentication().needs_caller() {
                entry.push("caller user");
            } else {
                entry.push("authentication none");
            }
            let input = match step {
                PasskeyStep::SignIn => Some("PasskeyAnswer"),
                PasskeyStep::Register => Some("PasskeyRegistration"),
                PasskeyStep::Rename => Some("PasskeyName"),
                _ => None,
            };
            if let Some(input) = input {
                entry.push(format!("input {input} (body)"));
            }
            if let Some(output) = step.output() {
                entry.push(format!("output {output}"));
            }
            entry.push(format!("status {}", step.status().code()));
            let mut sections = Vec::new();
            if step
                .output()
                .is_some_and(|output| output.contains(PASSKEY_VIEW))
            {
                sections.push((
                    PASSKEY_VIEW.to_string(),
                    Entry::new(format!("output {PASSKEY_VIEW}"))
                        .with("id: Uuid")
                        .with("last_used_at: Instant?")
                        .with("name: Text")
                        .with("registered_at: Instant"),
                ));
            }
            Generated {
                at: (sorted, order_of(step.method())),
                entry,
                sections,
            }
        })
        .collect()
}

/// The routes `magic_link:` generates under `path` (area 8, "Magic
/// links"), as the record lists them: the runtime's, anyone may call each,
/// each body and answer fixed. The redemption comes with `api_token:`.
fn magic_link_entries(path: &[String], api_tokens: bool) -> Vec<Generated> {
    use jadpo_std::http::{MAGIC_LINK_CONFIRMED, MAGIC_LINK_TOKEN, MagicLinkStep};
    MagicLinkStep::ALL
        .into_iter()
        .filter(|step| api_tokens || *step != MagicLinkStep::Redeem)
        .map(|step| {
            let shown: String = step
                .segments(path)
                .iter()
                .map(|text| format!("/{text}"))
                .collect();
            let mut entry = Entry::new(format!("{} {shown}", step.method().word()))
                .with("generated magic link")
                .with("authentication none")
                .with(format!("input {} (body)", step.input()));
            if let Some(output) = step.output() {
                entry.push(format!("output {output}"));
            }
            entry.push(format!("status {}", step.status().code()));
            let sections = match step {
                MagicLinkStep::Confirm => vec![(
                    MAGIC_LINK_CONFIRMED.to_string(),
                    Entry::new(format!("output {MAGIC_LINK_CONFIRMED}")).with("return_to: Text"),
                )],
                MagicLinkStep::Redeem => vec![(
                    MAGIC_LINK_TOKEN.to_string(),
                    Entry::new(format!("output {MAGIC_LINK_TOKEN}")).with("token: ApiToken"),
                )],
                MagicLinkStep::Request => Vec::new(),
            };
            Generated {
                at: (shown, order_of(step.method())),
                entry,
                sections,
            }
        })
        .collect()
}

/// The data-request routes `privacy:` generates under `path` (area 15,
/// "Data requests"), as the record lists them.
fn privacy_entries(path: &[String], self_service: bool) -> Vec<Generated> {
    use jadpo_std::http::{PRIVACY_REQUEST_ACCEPTED, PrivacyStep};
    PrivacyStep::ALL
        .into_iter()
        .filter(|step| self_service || !step.self_service())
        .map(|step| {
            let shown: String = step
                .segments(path)
                .iter()
                .map(|text| format!("/{text}"))
                .collect();
            let mut entry = Entry::new(format!("{} {shown}", step.method().word()))
                .with(format!("generated {}", step.label()))
                .with(if step.authentication().needs_caller() {
                    "authentication fresh"
                } else {
                    "authentication none"
                });
            if let Some(input) = step.input() {
                entry.push(format!("input {input} (body)"));
            }
            if let Some(output) = step.output() {
                entry.push(format!("output {output}"));
            }
            entry.push(format!("status {}", step.status().code()));
            let sections = step
                .output()
                .map(|_| {
                    vec![(
                        PRIVACY_REQUEST_ACCEPTED.to_string(),
                        Entry::new(format!("output {PRIVACY_REQUEST_ACCEPTED}"))
                            .with("request_id: Uuid")
                            .with("kind: PrivacyRequestKind")
                            .with("deadline: Instant"),
                    )]
                })
                .unwrap_or_default();
            Generated {
                at: (shown, order_of(step.method())),
                entry,
                sections,
            }
        })
        .collect()
}

/// A sign-in provider's two routes (area 8, "Providers"; chunk A7b), as
/// the record lists them: the runtime's, anyone may call each, the
/// start's body and answer fixed, the callback a redirect.
fn provider_entries(name: &str) -> Vec<Generated> {
    use jadpo_std::http::{PROVIDER_ADDRESS, PROVIDER_START, ProviderStep};
    ProviderStep::ALL
        .into_iter()
        .map(|step| {
            let shown: String = step
                .segments(name)
                .iter()
                .map(|text| format!("/{text}"))
                .collect();
            let mut entry = Entry::new(format!("{} {shown}", step.method().word()))
                .with("generated provider sign-in")
                .with("authentication none");
            let sections = match step {
                ProviderStep::Start => {
                    entry.push(format!("input {PROVIDER_START} (body)"));
                    entry.push(format!("output {PROVIDER_ADDRESS}"));
                    vec![
                        (
                            PROVIDER_START.to_string(),
                            Entry::new(format!("input {PROVIDER_START}"))
                                .with("return_to: Text optional"),
                        ),
                        (
                            PROVIDER_ADDRESS.to_string(),
                            Entry::new(format!("output {PROVIDER_ADDRESS}")).with("address: Url"),
                        ),
                    ]
                }
                ProviderStep::Callback => {
                    entry.push("redirect return_to");
                    Vec::new()
                }
            };
            entry.push(format!("status {}", step.code()));
            Generated {
                at: (shown, order_of(step.method())),
                entry,
                sections,
            }
        })
        .collect()
}

/// An OAuth provider's six routes (area 8, "Acting as an OAuth
/// provider"), and its registration endpoint while the app serves tools,
/// as the record lists them: the runtime's, anyone may call each; the
/// authorization a redirect to the consent page, the token and revocation
/// endpoints form-encoded, the registration JSON, the key set and the two
/// discovery documents fixed.
fn oauth_entries(register: bool) -> Vec<Generated> {
    use jadpo_std::oauth::OAuthStep;
    OAuthStep::served(register)
        .into_iter()
        .map(|step| {
            let shown = step.path();
            let mut entry = Entry::new(format!("{} {shown}", step.method().word()))
                .with("generated oauth provider")
                .with("authentication none");
            match step {
                OAuthStep::Authorize => entry.push("redirect consent"),
                OAuthStep::Token | OAuthStep::Revoke => entry.push("input form"),
                OAuthStep::Register => entry.push("input json"),
                OAuthStep::Jwks | OAuthStep::OpenIdConfiguration | OAuthStep::ServerMetadata => {}
            }
            entry.push(format!("status {}", step.code()));
            Generated {
                at: (shown, order_of(step.method())),
                entry,
                sections: Vec::new(),
            }
        })
        .collect()
}

/// An API's MCP endpoint and its protected-resource metadata (area 7,
/// "Actions as tools for agents"), as the record lists them: the
/// runtime's; the endpoint takes an MCP access token and JSON-RPC, the
/// metadata is fixed and anyone may read it.
fn mcp_entries(prefix: &[String]) -> Vec<Generated> {
    let joined = |segments: Vec<String>| -> String {
        segments.iter().map(|text| format!("/{text}")).collect()
    };
    let endpoint = joined(super::mcp_endpoint(prefix));
    let metadata = joined(super::mcp_metadata(prefix));
    vec![
        Generated {
            at: (endpoint.clone(), order_of(jadpo_std::HttpMethod::Post)),
            entry: Entry::new(format!("POST {endpoint}"))
                .with("generated mcp endpoint")
                .with("authentication oauth_token")
                .with("input json-rpc")
                .with("status 200"),
            sections: Vec::new(),
        },
        Generated {
            at: (metadata.clone(), order_of(jadpo_std::HttpMethod::Get)),
            entry: Entry::new(format!("GET {metadata}"))
                .with("generated mcp metadata")
                .with("authentication none")
                .with("status 200"),
            sections: Vec::new(),
        },
    ]
}

/// A connection's five grant routes (area 11, "Connecting" and "Whether
/// an owner is connected"; chunks K12 and K12c), as the record lists them:
/// the runtime's, the start, the disconnection and the status for a
/// signed-in user, each taking the owner's `id`, and the completion, for
/// one, taking the code the callback gave; the start answers with the
/// provider's consent address, the callback is a redirect, the completion
/// and the disconnection answer with nothing and the status with the
/// grant's scopes and when it connected.
fn grant_entries(name: &str) -> Vec<Generated> {
    use jadpo_std::http::{GRANT_ADDRESS, GRANT_COMPLETION, GRANT_OWNER, GRANT_STATUS, GrantStep};
    GrantStep::ALL
        .into_iter()
        .map(|step| {
            let shown: String = step
                .segments(name)
                .iter()
                .map(|text| format!("/{text}"))
                .collect();
            let mut entry = Entry::new(format!("{} {shown}", step.method().word()))
                .with(format!("generated {}", step.label()));
            let owner = || {
                (
                    GRANT_OWNER.to_string(),
                    Entry::new(format!("input {GRANT_OWNER}")).with("owner: Uuid"),
                )
            };
            let sections = match step {
                GrantStep::Start => {
                    entry.push("caller user");
                    entry.push(format!("input {GRANT_OWNER} (body)"));
                    entry.push(format!("output {GRANT_ADDRESS}"));
                    vec![
                        owner(),
                        (
                            GRANT_ADDRESS.to_string(),
                            Entry::new(format!("output {GRANT_ADDRESS}")).with("address: Url"),
                        ),
                    ]
                }
                GrantStep::Callback => {
                    entry.push("authentication none");
                    entry.push("redirect return_to");
                    Vec::new()
                }
                GrantStep::Complete => {
                    entry.push("caller user");
                    entry.push(format!("input {GRANT_COMPLETION} (body)"));
                    vec![(
                        GRANT_COMPLETION.to_string(),
                        Entry::new(format!("input {GRANT_COMPLETION}")).with("completion: Text"),
                    )]
                }
                GrantStep::Disconnect => {
                    entry.push("caller user");
                    entry.push(format!("input {GRANT_OWNER} (body)"));
                    vec![owner()]
                }
                GrantStep::Status => {
                    entry.push("caller user");
                    entry.push(format!("input {GRANT_OWNER} (query)"));
                    entry.push(format!("output {GRANT_STATUS}"));
                    vec![
                        owner(),
                        (
                            GRANT_STATUS.to_string(),
                            Entry::new(format!("output {GRANT_STATUS}"))
                                .with("connected: Bool")
                                .with("connected_at: Instant?")
                                .with("scopes: List<Text>"),
                        ),
                    ]
                }
            };
            entry.push(format!("status {}", step.code()));
            Generated {
                at: (shown, order_of(step.method())),
                entry,
                sections,
            }
        })
        .collect()
}

/// What a declaration sorts by in the record: its born name without its
/// domain (`Todo` for a type renamed to `Task`; `Address` for
/// `billing.Address`), then its name now.
pub(crate) fn born_order(wire: &Wire<'_>, key: &Key) -> (String, String) {
    let born = key.name().rsplit('.').next().unwrap_or(key.name());
    (born.to_string(), wire.name(key))
}

/// A field's line: its name, the type a client sends or reads, and how it
/// is sent (`header "X-Request-Tag"`, `default 20`, `optional`).
pub(crate) fn field_line(
    wire: &Wire<'_>,
    field: &jadpo_graph::Node,
    refs: &mut BTreeSet<Key>,
) -> Option<String> {
    let Detail::Field {
        optional,
        default,
        header,
        ..
    } = &field.detail
    else {
        return None;
    };
    let name = field.name.rsplit('.').next().unwrap_or(&field.name);
    let mut line = format!(
        "{name}: {}",
        wire.render(&super::wire::field_type(field), refs)
    );
    if let Some(header) = header {
        line.push_str(&format!(" header {}", format::quote(header)));
    }
    if let Some(default) = default {
        line.push_str(&format!(
            " default {}",
            default.render(&|key| wire.name(key))
        ));
    } else if *optional {
        line.push_str(" optional");
    }
    Some(line)
}

/// The fields of `fields`, sorted by born name.
pub(crate) fn sorted_fields<'g>(
    wire: &Wire<'g>,
    mut fields: Vec<&'g jadpo_graph::Node>,
) -> Vec<&'g jadpo_graph::Node> {
    fields.sort_by_cached_key(|field| born_order(wire, &field.key));
    fields
}

fn write(
    wire: &Wire<'_>,
    lookup: &Lookup<'_>,
    (mut routes, channels): (Vec<(&GroupModel, &RouteModel)>, &crate::channels::Channels),
    mut generated: Vec<Generated>,
) -> Vec<Entry> {
    routes.sort_by_key(|(_, route)| (route.path(), method_order(route)));
    generated.sort_by(|a, b| a.at.cmp(&b.at));
    let mut refs: BTreeSet<Key> = BTreeSet::new();
    let mut failures: BTreeSet<Key> = BTreeSet::new();
    let mut out: Vec<Entry> = Vec::new();
    let mut generated_sections: Vec<(String, Entry)> = generated
        .iter()
        .flat_map(|generated| generated.sections.clone())
        .collect();
    let mut due = generated.into_iter().peekable();
    for (_, route) in &routes {
        while let Some(next) = due.next_if(|next| (route.path(), method_order(route)) > next.at) {
            out.push(next.entry);
        }
        let path = typed_path(wire, lookup, &route.segments, &mut refs);
        let mut entry = Entry::new(format!("{} {path}", route.word()));
        // A route anyone may call says so: opening one is a change a
        // reviewer must see (area 8).
        if !route.authentication.needs_caller() {
            entry.push("authentication none");
        }
        // A route for one kind of caller refuses the other.
        if let Some(kind) = route.caller {
            entry.push(format!("caller {}", kind.name()));
        }
        // A route a person confirms with a passkey (area 8): dropping it
        // lets a stolen session through, which a reviewer must see.
        if route.confirm {
            entry.push(format!(
                "confirm {}",
                jadpo_std::Confirmation::Passkey.name()
            ));
        }
        // A route whose limits are off (area 16, "Turning a limit off"):
        // a caller may send as many requests as they like.
        if route.rate_limit == Some(super::limit::Written::Off) {
            entry.push(RATE_LIMIT_NONE);
        }
        if let Some(input) = &route.input {
            if let Some(key) = declaration_key(lookup, input) {
                refs.insert(key);
            }
            entry.push(input_line(route, input));
        }
        // A socket's messages each way (area 7, "OpenAPI, the record and
        // the client"): what each message is, and its reply, `Unit` for
        // one with no `data`; a socket answers its upgrade with 101, never
        // a status of its own.
        if route.socket {
            // A socket the client only listens on replies to nothing
            // (chunk WS2b).
            if !route.listens() {
                let output = route.output.as_ref().map_or_else(
                    || "Unit".to_string(),
                    |output| wire.render(&type_ref(lookup, output), &mut refs),
                );
                entry.push(format!("output {output}"));
            }
            // The channel it hears: its message's type, and the `type`
            // each message carries (chunk WS2).
            if let Some(facts) = route
                .subscribe
                .as_ref()
                .and_then(|subscribe| channels.get(&subscribe.channel))
                && let Some(message) = &facts.message
            {
                if let Some(key) = declaration_key(lookup, message) {
                    refs.insert(key);
                }
                entry.push(format!("channel {message} ({})", facts.wire_name));
            }
        } else if let Some(output) = &route.output {
            // A model's answer, streamed (area 7; chunk 5.5v6).
            if super::streams(output) {
                entry.push(format!(
                    "output {} (server-sent events)",
                    jadpo_std::ai::AI_STREAM
                ));
            } else {
                entry.push(format!(
                    "output {}",
                    wire.render(&type_ref(lookup, output), &mut refs)
                ));
            }
        }
        // Raw bytes for a body (area 7, "Sending raw bytes"): another media
        // type breaks whoever reads it, which a reviewer must see.
        if let Some(sends) = &route.sends {
            entry.push(format!("sends {}", sends.media_type));
        }
        if !route.socket {
            entry.push(format!("status {}", route.status.code()));
        }
        // An answer any cache may keep (area 7, "Answers that never change").
        if route.immutable {
            entry.push("cache immutable");
        }
        // A route that waits for its work answers 202 when it hadn't
        // settled in time (area 7, "Waiting for follow-on work").
        if let Some(settle) = &route.settle {
            entry.push(format!(
                "settle within {}",
                jadpo_std::Dur {
                    millis: i128::from(settle.within_ms)
                }
            ));
        }
        let mut codes: Vec<String> = Vec::new();
        for failure in &route.fails {
            let Some(key) = declaration_key(lookup, failure) else {
                continue;
            };
            if let Some(Detail::Type {
                failure: Some(detail),
                ..
            }) = wire.node(&key).map(|node| &node.detail)
            {
                codes.push(detail.code.clone());
                failures.insert(key);
            }
        }
        codes.sort();
        codes.dedup();
        for code in codes {
            entry.push(format!("fails {code}"));
        }
        out.push(entry);
    }
    out.extend(due.map(|rest| rest.entry));
    // Failures' client fields name types too.
    let mut failure_entries: Vec<(String, Entry)> = Vec::new();
    for key in &failures {
        let Some(Detail::Type {
            failure: Some(detail),
            ..
        }) = wire.node(key).map(|node| &node.detail)
        else {
            continue;
        };
        let mut entry = Entry::new(format!("failure {}", detail.code));
        if let Some(status) = detail.status {
            entry.push(format!("status {status}"));
        }
        if let Some(message) = &detail.message {
            entry.push(format!("message {}", format::quote(message)));
        }
        for field in sorted_fields(wire, wire.fields(key)) {
            if let Detail::Field {
                ty,
                section: Some(Section::Client),
                ..
            } = &field.detail
            {
                let name = field.name.rsplit('.').next().unwrap_or(&field.name);
                entry.push(format!("{name}: {}", wire.render(ty, &mut refs)));
            }
        }
        failure_entries.push((detail.code.clone(), entry));
    }
    failure_entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut sections = type_entries(wire, refs);
    generated_sections.dedup();
    for (name, entry) in generated_sections {
        sections.insert((name.clone(), name), entry);
    }
    out.extend(sections.into_values());
    out.extend(failure_entries.into_iter().map(|(_, entry)| entry));
    out
}

/// The entry of each type `refs` names, and of each type their fields
/// name in turn, until none is new: objects, inputs, outputs and entities
/// with their fields, enums with their variants, each by born name. The
/// API record and the event record (chunk 6.1c) both end with these.
pub(crate) fn type_entries(
    wire: &Wire<'_>,
    mut refs: BTreeSet<Key>,
) -> BTreeMap<(String, String), Entry> {
    let mut done: BTreeSet<Key> = BTreeSet::new();
    let mut sections: BTreeMap<(String, String), Entry> = BTreeMap::new();
    while let Some(key) = refs.iter().find(|key| !done.contains(*key)).cloned() {
        done.insert(key.clone());
        let name = wire.name(&key);
        if let Some(issued) = super::wire::issued_of(&key) {
            sections.insert((name.clone(), name), super::wire::issued_entry(issued));
            continue;
        }
        let Some(node) = wire.node(&key) else {
            continue;
        };
        let order = born_order(wire, &key);
        match &node.detail {
            Detail::Type {
                base: Base::Enum, ..
            } => {
                let mut entry = Entry::new(format!("enum {name}"));
                let mut variants = wire.variants(&key);
                variants.sort_by(|a, b| a.0.cmp(&b.0));
                for (variant, fields) in variants {
                    entry.push(format!("variant {variant}"));
                    for field in sorted_fields(wire, fields) {
                        if let Detail::Field { .. } = &field.detail {
                            let field_name = field.name.rsplit('.').next().unwrap_or(&field.name);
                            entry.push_nested(format!(
                                "{field_name}: {}",
                                wire.render(&super::wire::field_type(field), &mut refs)
                            ));
                        }
                    }
                }
                sections.insert(order, entry);
            }
            detail => {
                let word = match detail {
                    Detail::Type {
                        base: Base::Input, ..
                    } => "input",
                    Detail::Type {
                        base: Base::Output, ..
                    } => "output",
                    _ if node.kind == Kind::Entity => "entity",
                    _ => "object",
                };
                let mut entry = Entry::new(format!("{word} {name}"));
                for field in sorted_fields(wire, wire.fields(&key)) {
                    if let Some(line) = field_line(wire, field, &mut refs) {
                        entry.push(line);
                    }
                }
                sections.insert(order, entry);
            }
        }
    }
    sections
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_openapi_version_is_the_start_of_the_records_sha256() {
        // SHA-256 of nothing is e3b0c44298fc1c14…; line endings don't count.
        assert_eq!(super::openapi_version(""), "e3b0c44298fc");
        assert_eq!(
            super::openapi_version("record api 1\r\n"),
            super::openapi_version("record api 1\n")
        );
    }
}
