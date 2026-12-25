//! `jadpo routes` (area 7, "Route URL shown"): every route with its full method
//! and path, what it runs, its authentication and where it is written,
//! grouped by API, and what each route is limited to (area 16, "Rate
//! limits"), written or generated. Authentication is `required` for a route that needs a
//! signed-in caller, `none` for one anyone may call and `fresh` for one
//! that reads the caller's record now (area 8).
//!
//! The screen is one block per API, its name and prefix in bold, then a
//! row per route in the order a URL is read; the footer counts them. A
//! route the runtime answers itself, the key exchange a revocation delay
//! and service keys bring (area 8), is listed in each API that accepts
//! service keys, running `generated exchange`, written `generated`; so are
//! the routes passkeys bring (`generated passkey sign-in` and the rest), in
//! the first API that accepts browser sessions, and each API's own OpenAPI
//! document (`generated openapi`, area 7), and its flags while a flag has
//! `client: true` (`generated flags`, area 16). Each connection's webhooks are
//! listed in the `webhooks` API, running `generated webhook` with
//! `signature` as their authentication (chunk 7.7), the API shown at
//! `/webhooks` when the app declares none. A route a person confirms with
//! a passkey has its `…/confirmation` listed beside it, running `generated
//! confirmation` (area 8, "Confirm one request with a passkey"). Each store
//! of files' upload and download addresses are in a `files` block of their
//! own (area 16, "Uploading" and "Downloading").

use std::path::PathBuf;

use jadpo_check::routes::limit::{self, Shown};
use jadpo_check::routes::{Apis, Groups, api_table, groups};
use jadpo_term::{Block, Fact, Json, Outcome, Screen};

use crate::fmt::project_not_found;
use crate::migrate::blocked;
use crate::run::{Call, Reply};

/// The block `jadpo routes` lists a store of files' own addresses in.
const FILES: &str = jadpo_std::files::DOWNLOADS;

pub fn routes(call: &Call) -> Reply {
    let cwd = call.cwd.clone().unwrap_or_else(|| PathBuf::from("."));
    let Some(root) = jadpo_db::find_root(&cwd) else {
        return project_not_found("routes");
    };
    let loaded = jadpo_db::load(&root);
    let (db, project) = (&loaded.db, loaded.project);
    if !jadpo_check::routes::routes_clean(db, project) {
        let problems = jadpo_check::check(db, project)
            .into_iter()
            .filter(|d| d.rule.area == 7)
            .collect::<Vec<_>>();
        if !problems.is_empty() {
            return blocked(&loaded, &cwd, problems, "routes stopped");
        }
    }
    let apis = api_table(db, project);
    let groups: &Groups = groups(db, project);
    let graph = jadpo_check::graph::graph(db, project);
    let mut lines = listing(apis, groups, graph);
    // The passkey routes, in the first API that accepts browser sessions
    // (area 8, "Passkeys").
    if let Some(passkey) = jadpo_check::identity::identity(db, project).passkeys() {
        let api = apis.apis.iter().find(|api| {
            jadpo_check::routes::apis::accepted_methods(db, project, &api.name)
                .contains(&jadpo_std::AuthenticationMethod::BrowserSession)
        });
        if let Some(api) = api {
            for step in jadpo_std::http::PasskeyStep::ALL {
                let path: String = step
                    .segments(&passkey.path)
                    .iter()
                    .map(|text| format!("/{text}"))
                    .collect();
                lines.push(Line {
                    api: api.name.clone(),
                    method: step.method().word().to_string(),
                    path,
                    runs: format!("generated {}", step.label()),
                    authentication: match step.authentication() {
                        jadpo_std::http::Authentication::Public => "none",
                        jadpo_std::http::Authentication::Fresh => "fresh",
                        jadpo_std::http::Authentication::Required => "required",
                    },
                    limit: limit::generated(step.authentication(), Vec::new()),
                    file: String::new(),
                    line: 0,
                    place: "generated".to_string(),
                });
            }
            lines.sort_by(|a, b| (&a.api, &a.path, &a.method).cmp(&(&b.api, &b.path, &b.method)));
        }
    }
    // The magic-link routes, in the same API (area 8, "Magic links").
    if let Some(magic) = jadpo_check::identity::identity(db, project).magic_link_routes()
        && let Some(api) = jadpo_check::routes::served::sign_in_api(db, project)
    {
        let api_tokens = jadpo_check::identity::identity(db, project)
            .built(jadpo_std::AuthenticationMethod::ApiToken);
        for step in jadpo_std::http::MagicLinkStep::ALL {
            if step == jadpo_std::http::MagicLinkStep::Redeem && !api_tokens {
                continue;
            }
            let path: String = step
                .segments(&magic.path)
                .iter()
                .map(|text| format!("/{text}"))
                .collect();
            lines.push(Line {
                api: api.clone(),
                method: step.method().word().to_string(),
                path,
                runs: format!("generated {}", step.label()),
                authentication: "none",
                limit: limit::magic_link(step, magic),
                file: String::new(),
                line: 0,
                place: "generated".to_string(),
            });
        }
        lines.sort_by(|a, b| (&a.api, &a.path, &a.method).cmp(&(&b.api, &b.path, &b.method)));
    }
    // The data-request routes, in the same API (area 15, "Data requests").
    let privacy = jadpo_check::privacy::privacy(db, project);
    if privacy.routes()
        && let Some(api) = jadpo_check::routes::served::sign_in_api(db, project)
    {
        for step in jadpo_std::http::PrivacyStep::ALL {
            if step.self_service() && privacy.self_service.is_none() {
                continue;
            }
            let path: String = step
                .segments(&privacy.path)
                .iter()
                .map(|text| format!("/{text}"))
                .collect();
            lines.push(Line {
                api: api.clone(),
                method: step.method().word().to_string(),
                path,
                runs: format!("generated {}", step.label()),
                authentication: if step.authentication().needs_caller() {
                    "fresh"
                } else {
                    "none"
                },
                limit: limit::privacy(step),
                file: String::new(),
                line: 0,
                place: "generated".to_string(),
            });
        }
        lines.sort_by(|a, b| (&a.api, &a.path, &a.method).cmp(&(&b.api, &b.path, &b.method)));
    }
    // A bulk email's unsubscribe, in the first API that accepts browser
    // sessions (area 16, "Bulk mail"; chunk L2e).
    if let Some(api) = jadpo_check::routes::served::unsubscribe_api(db, project) {
        lines.push(Line {
            api,
            method: "POST".to_string(),
            path: format!("/{}", jadpo_std::email::UNSUBSCRIBE_PATH.join("/")),
            runs: "generated unsubscribe".to_string(),
            authentication: "none",
            limit: limit::generated(jadpo_std::http::Authentication::Public, Vec::new()),
            file: String::new(),
            line: 0,
            place: "generated".to_string(),
        });
        lines.sort_by(|a, b| (&a.api, &a.path, &a.method).cmp(&(&b.api, &b.path, &b.method)));
    }
    // Each sign-in provider's routes, in the same API (area 8,
    // "Providers"; chunk A7b).
    if let Some(api) = jadpo_check::routes::served::sign_in_api(db, project) {
        for provider in &jadpo_check::identity::identity(db, project).providers {
            for step in jadpo_std::http::ProviderStep::ALL {
                let path: String = step
                    .segments(&provider.name)
                    .iter()
                    .map(|text| format!("/{text}"))
                    .collect();
                lines.push(Line {
                    api: api.clone(),
                    method: step.method().word().to_string(),
                    path,
                    runs: format!("generated {}", step.label()),
                    authentication: "none",
                    limit: limit::generated(step.authentication(), Vec::new()),
                    file: String::new(),
                    line: 0,
                    place: "generated".to_string(),
                });
            }
        }
        lines.sort_by(|a, b| (&a.api, &a.path, &a.method).cmp(&(&b.api, &b.path, &b.method)));
    }
    // An OAuth provider's endpoints, in the same API (area 8, "Acting as
    // an OAuth provider").
    if jadpo_check::identity::identity(db, project)
        .oauth()
        .is_some()
        && let Some(api) = jadpo_check::routes::served::sign_in_api(db, project)
    {
        let register = jadpo_check::tools::serves_tools(db, project);
        for step in jadpo_std::oauth::OAuthStep::served(register) {
            let shown = if step == jadpo_std::oauth::OAuthStep::Register {
                limit::Limit {
                    limit: jadpo_std::oauth::REGISTER_LIMIT,
                    by: jadpo_std::RateLimitKey::Ip,
                }
                .into()
            } else {
                limit::generated(step.authentication(), Vec::new())
            };
            lines.push(Line {
                api: api.clone(),
                method: step.method().word().to_string(),
                path: step.path(),
                runs: format!("generated {}", step.label()),
                authentication: "none",
                limit: shown,
                file: String::new(),
                line: 0,
                place: "generated".to_string(),
            });
        }
        lines.sort_by(|a, b| (&a.api, &a.path, &a.method).cmp(&(&b.api, &b.path, &b.method)));
    }
    // Each API's MCP endpoint and its metadata while it serves tools
    // (area 7, "Actions as tools for agents").
    let apis_declared = jadpo_check::routes::apis::api_table(db, project);
    for api in jadpo_check::tools::serving_apis(db, project) {
        let Some(declared) = apis_declared.get(&api) else {
            continue;
        };
        let joined = |segments: Vec<String>| -> String {
            segments.iter().map(|text| format!("/{text}")).collect()
        };
        for (method, path, runs, authentication) in [
            (
                "POST",
                joined(jadpo_check::routes::mcp_endpoint(&declared.prefix)),
                "generated MCP endpoint",
                jadpo_std::http::Authentication::Required,
            ),
            (
                "GET",
                joined(jadpo_check::routes::mcp_metadata(&declared.prefix)),
                "generated MCP metadata",
                jadpo_std::http::Authentication::Public,
            ),
        ] {
            lines.push(Line {
                api: api.clone(),
                method: method.to_string(),
                path,
                runs: runs.to_string(),
                authentication: if authentication.needs_caller() {
                    "required"
                } else {
                    "none"
                },
                limit: limit::generated(authentication, Vec::new()),
                file: String::new(),
                line: 0,
                place: "generated".to_string(),
            });
        }
        lines.sort_by(|a, b| (&a.api, &a.path, &a.method).cmp(&(&b.api, &b.path, &b.method)));
    }
    // Each grant's routes, in the same API (area 11, "Connecting"; chunk
    // K12).
    if let Some(api) = jadpo_check::routes::served::grants_api(db, project) {
        let grants = &jadpo_check::grants::grants(db, project).connections;
        for connection in grants {
            for step in jadpo_std::http::GrantStep::ALL {
                let path: String = step
                    .segments(&connection.name)
                    .iter()
                    .map(|text| format!("/{text}"))
                    .collect();
                lines.push(Line {
                    api: api.clone(),
                    method: step.method().word().to_string(),
                    path,
                    runs: format!("generated {}", step.label()),
                    authentication: if step.authentication().needs_caller() {
                        "required"
                    } else {
                        "none"
                    },
                    limit: limit::generated(step.authentication(), Vec::new()),
                    file: String::new(),
                    line: 0,
                    place: "generated".to_string(),
                });
            }
        }
        if !grants.is_empty() {
            lines.sort_by(|a, b| (&a.api, &a.path, &a.method).cmp(&(&b.api, &b.path, &b.method)));
        }
    }
    if jadpo_check::identity::identity(db, project).exchanges() {
        for api in &apis.apis {
            let methods = jadpo_check::routes::apis::accepted_methods(db, project, &api.name);
            if methods.contains(&jadpo_std::AuthenticationMethod::ServiceKey) {
                lines.push(Line {
                    api: api.name.clone(),
                    method: "POST".to_string(),
                    path: format!("/{}", jadpo_std::http::EXCHANGE_PATH.join("/")),
                    runs: "generated exchange".to_string(),
                    authentication: "required",
                    limit: limit::generated(jadpo_std::http::Authentication::Required, Vec::new()),
                    file: String::new(),
                    line: 0,
                    place: "generated".to_string(),
                });
            }
        }
        lines.sort_by(|a, b| (&a.api, &a.path, &a.method).cmp(&(&b.api, &b.path, &b.method)));
    }
    // Each API's own OpenAPI document (area 7, "OpenAPI").
    let served = jadpo_check::routes::served::served(db, project);
    if !served.is_empty() {
        for served in served {
            lines.push(Line {
                api: served.api.clone(),
                method: "GET".to_string(),
                path: served.path(),
                runs: "generated openapi".to_string(),
                authentication: if served.authentication.needs_caller() {
                    "required"
                } else {
                    "none"
                },
                limit: limit::generated(served.authentication, Vec::new()),
                file: String::new(),
                line: 0,
                place: "generated".to_string(),
            });
        }
        lines.sort_by(|a, b| (&a.api, &a.path, &a.method).cmp(&(&b.api, &b.path, &b.method)));
    }
    // Each API's flags while a flag has `client: true` (area 16; chunk
    // B10).
    let flags = jadpo_check::routes::served::flags_served(db, project);
    if !flags.is_empty() {
        for served in flags {
            lines.push(Line {
                api: served.api.clone(),
                method: "GET".to_string(),
                path: served.path(),
                runs: "generated flags".to_string(),
                authentication: if served.authentication.needs_caller() {
                    "required"
                } else {
                    "none"
                },
                limit: limit::generated(served.authentication, Vec::new()),
                file: String::new(),
                line: 0,
                place: "generated".to_string(),
            });
        }
        lines.sort_by(|a, b| (&a.api, &a.path, &a.method).cmp(&(&b.api, &b.path, &b.method)));
    }
    // Each connection's webhooks (area 11, "Receiving from outside"; chunk
    // 7.7), in the `webhooks` API, which is listed at `/webhooks` when the
    // app declares none.
    let webhooks = &jadpo_check::webhooks::webhooks(db, project).routes;
    for route in webhooks {
        lines.push(Line {
            api: route.api.clone(),
            method: "POST".to_string(),
            path: route.path(),
            runs: "generated webhook".to_string(),
            authentication: "signature",
            limit: limit::generated(jadpo_std::http::Authentication::Public, Vec::new()),
            file: String::new(),
            line: 0,
            place: "generated".to_string(),
        });
    }
    // Each store of files' own addresses (area 16, "Uploading" and
    // "Downloading"): the runtime answers them ahead of every API.
    let stores = jadpo_check::data::connections(db, project).files();
    for store in &stores {
        for address in jadpo_std::files::FileAddress::ALL {
            lines.push(Line {
                api: FILES.to_string(),
                method: address.method().word().to_string(),
                path: address.path(store),
                runs: format!("generated {}", address.label()),
                authentication: "signature",
                limit: limit::generated(jadpo_std::http::Authentication::Public, Vec::new()),
                file: String::new(),
                line: 0,
                place: "generated".to_string(),
            });
        }
    }
    lines.sort_by(|a, b| (&a.api, &a.path, &a.method).cmp(&(&b.api, &b.path, &b.method)));
    let mut blocks: Vec<(String, String)> = apis
        .apis
        .iter()
        .map(|api| (api.name.clone(), api.path()))
        .collect();
    if !webhooks.is_empty() && apis.get(jadpo_check::webhooks::DEFAULT_PREFIX).is_none() {
        blocks.push((
            jadpo_check::webhooks::DEFAULT_PREFIX.to_string(),
            format!("/{}", jadpo_check::webhooks::DEFAULT_PREFIX),
        ));
        blocks.sort();
    }
    if !stores.is_empty() && apis.get(FILES).is_none() {
        blocks.push((FILES.to_string(), format!("/{FILES}")));
        blocks.sort();
    }
    let mut screen = Screen::new();
    let mut data = Vec::new();
    let mut count = 0usize;
    for (api, path) in &blocks {
        let rows: Vec<&Line> = lines.iter().filter(|line| line.api == *api).collect();
        if rows.is_empty() {
            continue;
        }
        let widths = [
            rows.iter().map(|r| r.method.len()).max().unwrap_or(0),
            rows.iter().map(|r| r.path.len()).max().unwrap_or(0),
            rows.iter().map(|r| r.runs.len()).max().unwrap_or(0),
            rows.iter()
                .map(|r| r.authentication.len())
                .max()
                .unwrap_or(0),
            rows.iter()
                .map(|r| limit::words(&r.limit).len())
                .max()
                .unwrap_or(0),
        ];
        let shown = rows
            .iter()
            .map(|r| {
                format!(
                    "{:w0$}  {:w1$}  {:w2$}  {:w3$}  {:w4$}  {}",
                    r.method,
                    r.path,
                    r.runs,
                    r.authentication,
                    limit::words(&r.limit),
                    r.place,
                    w0 = widths[0],
                    w1 = widths[1],
                    w2 = widths[2],
                    w3 = widths[3],
                    w4 = widths[4],
                )
            })
            .collect();
        screen.push(Block::Section {
            heading: format!("{api}  {path}"),
            lines: shown,
        });
        count += rows.len();
        for r in rows {
            data.push(Json::object([
                ("api", Json::from(r.api.as_str())),
                ("method", Json::from(r.method.as_str())),
                ("path", Json::from(r.path.as_str())),
                ("runs", Json::from(r.runs.as_str())),
                ("authentication", Json::from(r.authentication)),
                ("rate_limit", limit_json(&r.limit)),
                ("file", Json::from(r.file.as_str())),
                ("line", Json::from(r.line as usize)),
                ("generated", Json::from(r.file.is_empty())),
            ]));
        }
    }
    let apis_shown = blocks
        .iter()
        .filter(|(api, _)| lines.iter().any(|line| line.api == *api))
        .count();
    screen.push(Block::summary(
        Outcome::Success,
        if count == 1 {
            "1 route".to_string()
        } else {
            format!("{count} routes")
        },
        [Fact::plain(if apis_shown == 1 {
            "1 API".to_string()
        } else {
            format!("{apis_shown} APIs")
        })],
    ));
    Reply::screen(screen, Json::object([("routes", Json::array(data))]))
}

/// `limit`, for `--json`, as OpenAPI's `x-jadpo-rate-limit` writes it:
/// `"none"` for a route whose limits are off.
fn limit_json(shown: &Shown) -> Json {
    let Some(own) = shown.limit else {
        return Json::from(limit::NONE);
    };
    let mut fields = vec![
        ("requests", Json::from(own.limit.requests as usize)),
        ("within", Json::from(limit::within(own.limit))),
        ("by", Json::from(own.by.name())),
    ];
    if !shown.also.is_empty() {
        let also = shown.also.iter().map(|also| {
            let mut fields = vec![
                ("requests", Json::from(also.limit.requests as usize)),
                ("within", Json::from(limit::within(also.limit))),
                ("by", Json::from("email")),
            ];
            if let Some(counts) = also.counts {
                fields.push(("counts", Json::from(counts)));
            }
            Json::object(fields)
        });
        fields.push(("also", Json::Array(also.collect())));
    }
    Json::object(fields)
}

struct Line {
    api: String,
    method: String,
    path: String,
    runs: String,
    authentication: &'static str,
    /// What it is limited to: its own or its API's limit if it writes
    /// one, and the defaults otherwise.
    limit: Shown,
    file: String,
    line: u32,
    place: String,
}

fn listing(apis: &Apis, groups: &Groups, graph: &jadpo_graph::Graph) -> Vec<Line> {
    let mut out: Vec<Line> = groups
        .routes()
        .map(|(group, route)| {
            let line = graph
                .get(&route.key)
                .and_then(|node| node.place.as_ref())
                .map_or(0, |place| place.lines.0);
            Line {
                api: group.api.clone(),
                method: route.word().to_string(),
                path: route.path(),
                runs: match (&route.run, &route.subscribe) {
                    (Some(run), _) => format!(
                        "{} {}",
                        if run.query { "query" } else { "action" },
                        run.name
                    ),
                    // A socket the client only listens on (chunk WS2b).
                    (None, Some(subscribe)) => format!("channel {}", subscribe.channel),
                    (None, None) => String::new(),
                },
                authentication: match route.authentication {
                    jadpo_std::http::Authentication::Required => "required",
                    jadpo_std::http::Authentication::Public => "none",
                    jadpo_std::http::Authentication::Fresh => "fresh",
                },
                limit: limit::shown(apis, group, route),
                file: group.path.clone(),
                line,
                place: format!("{}:{line}", group.path),
            }
        })
        .collect();
    // Each confirmed route's options, which the runtime answers (area 8).
    for (group, route) in groups.routes().filter(|(_, route)| route.confirm) {
        out.push(Line {
            api: group.api.clone(),
            method: jadpo_std::http::confirmation_method(route.method)
                .word()
                .to_string(),
            path: jadpo_check::routes::generated::confirmation_path(route),
            runs: "generated confirmation".to_string(),
            authentication: match route.authentication {
                jadpo_std::http::Authentication::Fresh => "fresh",
                _ => "required",
            },
            limit: limit::generated(route.authentication, Vec::new()),
            file: String::new(),
            line: 0,
            place: "generated".to_string(),
        });
    }
    out.sort_by(|a, b| (&a.api, &a.path, &a.method).cmp(&(&b.api, &b.path, &b.method)));
    out
}
