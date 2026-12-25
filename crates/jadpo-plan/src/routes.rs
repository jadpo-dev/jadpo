//! The route table (area 7; docs/compiler-runtime.md §2.6): each checked
//! route as `jadpo-std`'s plain data, with a JSON codec for every type that
//! crosses the boundary, read from the checker's route models and the
//! graph's type plans, so the runtime's HTTP component routes, decodes and
//! answers a request the same way for either executor.

use std::collections::HashMap;

use jadpo_check::routes::wire::{int_as_number, merge};
use jadpo_check::routes::{self, ArgRoot};
use jadpo_db::{Db, Project};
use jadpo_graph::{Base, Detail, Key, Kind, Section, TypeRef};
use jadpo_std::http::{
    ApiPlan, Arg, Codec, CodecId, FailureCodec, InputPlan, RoutePlan, RouteTable, Run, Segment,
    SettlePlan, VariantCodec,
};

use crate::queries::QueryPlan;
use crate::types::{Types, last};

/// A callable's number in the plan, by its key, when the plan keeps it.
type Numbered<'a> = &'a dyn Fn(&Key) -> Option<u32>;

/// Each API's MCP server while it serves tools (area 7, "Actions as tools
/// for agents"; chunk V9): its endpoint and its metadata, which the
/// runtime answers, and for each tool a route no request's path finds,
/// which runs its action as a route would, its arguments the route's
/// input.
fn mcp(
    db: &dyn Db,
    project: Project,
    codecs: &mut Codecs<'_>,
    out: &mut RouteTable,
    (callable, queries): (Numbered<'_>, &[QueryPlan]),
    serving: &dyn Fn(&str) -> bool,
) {
    let lookup = jadpo_check::lookups::Lookup::new(db, project);
    let name = jadpo_check::routes::openapi::title(db, project);
    for api_name in jadpo_check::tools::serving_apis(db, project) {
        if !serving(&api_name) {
            continue;
        }
        let Some(api) = out.apis.iter().position(|api| api.name == api_name) else {
            continue;
        };
        let prefix = out.apis[api].prefix.clone();
        let sets = jadpo_check::tools::served_by(db, project, &api_name);
        let docs: Vec<String> = sets.iter().filter_map(|set| set.doc.clone()).collect();
        let at = u32::try_from(out.mcp.len()).unwrap_or(u32::MAX);
        let mut plan = jadpo_std::http::McpPlan {
            api: api as u32,
            endpoint: jadpo_check::routes::mcp_endpoint(&prefix),
            name: name.clone(),
            instructions: (!docs.is_empty()).then(|| docs.join("\n\n")),
            tools: Vec::new(),
            listed: jadpo_check::tools::listing(db, project, &api_name),
        };
        let generated =
            |method: jadpo_std::HttpMethod, segments: Vec<String>, run: Run| RoutePlan {
                key: format!("route {} /{}", method.word(), segments.join("/")),
                method,
                segments: segments.into_iter().map(Segment::Fixed).collect(),
                api: api as u32,
                input: None,
                output: None,
                status: jadpo_std::SuccessStatus::Ok,
                deadline_ms: jadpo_std::http::DEFAULT_DEADLINE_MS,
                run,
                settle: None,
                stream: false,
                sends: None,
                links: false,
                immutable: false,
                socket: false,
                opened: None,
                closed: None,
                cache: None,
                keys: None,
                args: Vec::new(),
                authentication: jadpo_std::http::Authentication::Public,
                caller: None,
                confirm: false,
                bot_check: false,
                // Counted by address unless it signs in, when the endpoint
                // counts it for the pair of client and person.
                rate_limit: None,
                file: "generated".to_string(),
                line: 0,
            };
        out.routes.push(generated(
            jadpo_std::HttpMethod::Post,
            plan.endpoint.clone(),
            Run::Mcp(at),
        ));
        out.routes.push(generated(
            jadpo_std::HttpMethod::Get,
            jadpo_check::routes::mcp_metadata(&prefix),
            Run::McpMetadata(at),
        ));
        for set in &sets {
            for tool in &set.tools {
                let run = if tool.query {
                    let Some(query) = queries
                        .iter()
                        .find(|query| query.name == tool.written || query.name == tool.name)
                    else {
                        continue;
                    };
                    Run::Query(Box::new(query.read.clone()))
                } else {
                    let Some(key) = jadpo_check::graph::declaration_key(&lookup, &tool.written)
                    else {
                        continue;
                    };
                    let Some(id) = callable(&key) else {
                        continue;
                    };
                    Run::Action(id)
                };
                let fields: Vec<(String, TypeRef, bool)> = jadpo_check::tools::arguments(tool)
                    .into_iter()
                    .map(|(name, ty, optional)| {
                        (
                            name.to_string(),
                            jadpo_check::graph::type_ref(&lookup, ty),
                            optional,
                        )
                    })
                    .collect();
                let input = codecs.arguments(&format!("{} arguments", tool.name), &fields);
                let output = tool
                    .result
                    .as_ref()
                    .map(|ty| codecs.codec(&jadpo_check::graph::type_ref(&lookup, ty)));
                let args = tool
                    .params
                    .iter()
                    .map(|param| match param.caller {
                        Some(_) => Arg {
                            root: jadpo_std::http::ArgRoot::Caller,
                            path: Vec::new(),
                        },
                        None => Arg {
                            root: jadpo_std::http::ArgRoot::Input,
                            path: vec![param.name.clone()],
                        },
                    })
                    .collect();
                let mut segments = plan.endpoint.clone();
                segments.push(tool.name.clone());
                // What a route running the action is held to, a tool's
                // call is too, so one that reaches it is refused: `jadpo
                // check` never serves such a tool (`tools.action_confirmed`).
                let (confirm, bot_check) = jadpo_check::tools::guarded(db, project, tool);
                let route = u32::try_from(out.routes.len()).unwrap_or(u32::MAX);
                out.routes.push(RoutePlan {
                    key: format!("tool {api_name} {}", tool.name),
                    method: jadpo_std::HttpMethod::Post,
                    segments: segments.into_iter().map(Segment::Fixed).collect(),
                    api: api as u32,
                    input: Some(InputPlan {
                        codec: input,
                        query: false,
                        headers: Vec::new(),
                    }),
                    output,
                    status: jadpo_std::SuccessStatus::Ok,
                    deadline_ms: jadpo_std::http::DEFAULT_DEADLINE_MS,
                    run,
                    settle: None,
                    stream: false,
                    sends: None,
                    links: tool
                        .result
                        .as_ref()
                        .is_some_and(|ty| jadpo_check::types::holds_file(&lookup, ty)),
                    immutable: false,
                    socket: false,
                    opened: None,
                    closed: None,
                    cache: None,
                    keys: None,
                    args,
                    authentication: jadpo_std::http::Authentication::Required,
                    caller: Some(jadpo_std::http::PrincipalKind::User),
                    confirm,
                    bot_check,
                    rate_limit: jadpo_check::tools::tool_limit(db, project, set, tool),
                    file: set.path.clone(),
                    line: 0,
                });
                plan.tools.push(jadpo_std::http::ToolPlan {
                    name: tool.name.clone(),
                    route,
                });
            }
        }
        out.mcp.push(plan);
    }
}

/// How far a type's chain is followed; only a defect gets this far.
const DEPTH: usize = 256;

/// The codecs `json.read` and `json.write` run with (area 19, "Data
/// formats"): the wire's codec for each of `types`, in the order the
/// calls' sites number them, built as the route table's are.
pub(crate) fn json_table(
    db: &dyn Db,
    project: Project,
    types: &mut Types,
    read_or_written: &[TypeRef],
) -> jadpo_std::http::JsonTable {
    let mut codecs =
        Codecs::new(types).supporting(jadpo_check::locales::locales(db, project).plan.clone());
    let ids = read_or_written.iter().map(|ty| codecs.codec(ty)).collect();
    jadpo_std::http::JsonTable {
        codecs: codecs.into_codecs(),
        types: ids,
        events: Vec::new(),
    }
}

/// The codecs a route table holds for each of `types`, with the
/// validators and shapes they use, made by the plan's one builder over a
/// graph with no declarations (chunk 5.5w3), so the standard library's
/// types and the built-in ones are the only ones known: what the per-type
/// harness sends every standard type through, so it is held to the codecs
/// a program gets rather than a copy of them.
pub fn standard_codecs(types: &[TypeRef]) -> StandardCodecs {
    let mut plans = Types::new(
        std::sync::Arc::new(jadpo_graph::Graph::default()),
        HashMap::new(),
    );
    let mut codecs = Codecs::new(&mut plans);
    let ids = types.iter().map(|ty| codecs.codec(ty)).collect();
    let codecs = codecs.into_codecs();
    let (validators, shapes, _) = plans.take_tables();
    StandardCodecs {
        codecs,
        validators,
        shapes,
        ids,
    }
}

/// What [`standard_codecs`] makes: the codecs, numbered, the validators
/// and shapes they name, and each type's codec in the order asked.
#[derive(Clone, Debug)]
pub struct StandardCodecs {
    pub codecs: Vec<Codec>,
    pub validators: Vec<jadpo_std::types::ValidatorPlan>,
    pub shapes: Vec<jadpo_std::types::ShapePlan>,
    pub ids: Vec<CodecId>,
}

/// Each `WEBSOCKET` route's `subscribe:` (area 7, "What a WebSocket route
/// holds"; chunk WS2): its channel, by domain and name, and where its key
/// comes from, a placeholder by its place in the path or the caller.
pub(crate) fn subscribed(db: &dyn Db, project: Project) -> Vec<jadpo_std::channel::Subscription> {
    let channels = jadpo_check::channels::analysis(db, project);
    let mut out = Vec::new();
    for (_, route) in routes::groups(db, project).routes() {
        let Some(subscribe) = &route.subscribe else {
            continue;
        };
        let Some(channel) = channels.get(&subscribe.channel) else {
            continue;
        };
        let params: Vec<&str> = route
            .segments
            .iter()
            .filter_map(|segment| match segment {
                routes::Segment::Param { name, .. } => Some(name.as_str()),
                routes::Segment::Fixed(_) => None,
            })
            .collect();
        let key = subscribe.key.as_ref().map(|arg| Arg {
            root: match &arg.root {
                ArgRoot::Param(name) => jadpo_std::http::ArgRoot::Param(
                    params.iter().position(|p| p == name).unwrap_or(0) as u32,
                ),
                _ => jadpo_std::http::ArgRoot::Caller,
            },
            path: arg.path.clone(),
        });
        out.push(jadpo_std::channel::Subscription {
            route: route.key.as_str().to_string(),
            channel: channel.born.clone(),
            key,
        });
    }
    out
}

/// The route table of a project whose routes checked cleanly; with
/// `pruning`, a deployable's, holding only the APIs it serves and their
/// routes, numbered as if no other API were declared (chunk 8.1o3).
pub(crate) fn table(
    db: &dyn Db,
    project: Project,
    types: &mut Types,
    callable: &dyn Fn(&Key) -> Option<u32>,
    queries: &[QueryPlan],
    pruning: Option<&crate::deployable::Pruning<'_>>,
) -> RouteTable {
    let serving = |api: &str| pruning.is_none_or(|pruning| pruning.keep.serves(api));
    let tables = crate::caches::Tables::of(db, project);
    // A query a kept route answers with, by name, noted when it isn't kept.
    let query_named = |name: &str| {
        let found = queries.iter().find(|query| query.name == name);
        if found.is_none()
            && let Some(pruning) = pruning
        {
            pruning.unkept(format!("the query `{name}`"));
        }
        found
    };
    let groups = routes::groups(db, project);
    let apis = routes::api_table(db, project);
    // Jadpo's own magic-link and data requests are checked for bots once
    // `bot_check:` names a connection (area 16, "Bot protection"; chunk C5).
    let checking = jadpo_check::bot_check::settings(db, project)
        .connection
        .is_some();
    let identity = jadpo_check::identity::identity(db, project);
    let lookup = jadpo_check::lookups::Lookup::new(db, project);
    let mut codecs = Codecs::new(types)
        .supporting(jadpo_check::locales::locales(db, project).plan.clone())
        .sending_links();
    let mut out = RouteTable {
        apis: apis
            .apis
            .iter()
            .map(|api| ApiPlan {
                name: api.name.clone(),
                prefix: api.prefix.clone(),
                idempotency: api.idempotency,
                methods: jadpo_check::routes::apis::accepted_methods(db, project, &api.name),
                origins: api.origins.clone(),
            })
            .collect(),
        ..RouteTable::default()
    };
    let graph = std::sync::Arc::clone(jadpo_check::graph::graph(db, project));
    let databases = jadpo_check::data::connections(db, project).databases();
    let mut stores: Vec<String> = jadpo_check::data::data_model(db, project)
        .entities
        .iter()
        .filter_map(|entity| entity.store.clone())
        .filter(|store| databases.contains(store))
        .collect();
    stores.sort();
    stores.dedup();
    out.stores = stores;
    let mut integrations: Vec<String> = jadpo_check::connections::package_connections(db, project)
        .connections
        .iter()
        .map(|connection| connection.name.clone())
        .collect();
    // Each device's socket, listed as `connected` or `reconnecting`
    // (area 11, "The WebSocket driver"; chunk WS4).
    integrations.extend(
        jadpo_check::websocket::socket_connections(db, project)
            .list
            .iter()
            .map(|socket| socket.name.clone()),
    );
    // The fabric, as `held`, `standby` or `no_fabric` with its devices
    // (area 11, "Where it runs"; chunk MT1).
    integrations.extend(
        jadpo_check::matter::matter_connections(db, project)
            .list
            .iter()
            .map(|matter| matter.name.clone()),
    );
    // And each MQTT broker's session (area 11, "The MQTT driver"; chunk
    // WS5).
    integrations.extend(
        jadpo_check::mqtt::broker_connections(db, project)
            .list
            .iter()
            .map(|broker| broker.name.clone()),
    );
    integrations.sort();
    integrations.dedup();
    out.integrations = integrations;
    for (group, route) in groups.routes() {
        if !serving(&group.api) {
            continue;
        }
        let Some(api) = out.apis.iter().position(|api| api.name == group.api) else {
            continue;
        };
        let mut params = Vec::new();
        let segments = route
            .segments
            .iter()
            .map(|segment| match segment {
                routes::Segment::Fixed(text) => Segment::Fixed(text.clone()),
                routes::Segment::Param { name, ty } => {
                    params.push(name.clone());
                    let ty = jadpo_check::graph::type_ref(&lookup, ty);
                    Segment::Param {
                        name: name.clone(),
                        codec: codecs.codec(&ty),
                    }
                }
            })
            .collect();
        let input = route.input.as_ref().and_then(|input| {
            let key = jadpo_check::graph::declaration_key(&lookup, input)?;
            let headers = graph
                .find(&key)
                .map(|id| {
                    graph
                        .fields(id)
                        .into_iter()
                        .filter_map(|field| match &graph.node(field).detail {
                            Detail::Field {
                                header: Some(header),
                                ..
                            } => Some((
                                last(&graph.node(field).name).to_string(),
                                header.to_ascii_lowercase(),
                            )),
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(InputPlan {
                codec: codecs.codec(&TypeRef::Node(key)),
                query: route.method.reads_query() && !route.socket,
                headers,
            })
        });
        // A model's answer sent as it comes has no codec: its pieces are
        // text (area 7, "Streaming a model's answer"; chunk 5.5v6).
        let stream = route
            .output
            .as_ref()
            .is_some_and(jadpo_check::routes::streams);
        let output = route
            .output
            .as_ref()
            .filter(|_| !stream)
            .map(|ty| codecs.codec(&jadpo_check::graph::type_ref(&lookup, ty)));
        // Where a display read of a query with `cache:` keeps its answers
        // (area 5, "Caches"; chunk Q9).
        let mut cache = None;
        let (run, keys) = if let Some(route_run) = &route.run
            && let Some(op) = route_run.generated
        {
            (
                Run::Listing {
                    keys: op.on_service(),
                    browser: op == jadpo_std::http::SessionOp::BrowserSessions,
                },
                None,
            )
        } else if let Some(route_run) = route.run.as_ref().filter(|run| run.query) {
            let Some(query) = query_named(&route_run.name) else {
                continue;
            };
            cache = crate::caches::route_cache(db, project, &tables, query);
            (Run::Query(Box::new(query.read.clone())), None)
        } else if let Some(route_run) = &route.run {
            let Some(key) = jadpo_check::graph::declaration_key(&lookup, &route_run.name) else {
                continue;
            };
            let Some(id) = callable(&key) else {
                continue;
            };
            // Its keys go in the store it writes (area 5, "System tables"),
            // or, writing none, beside the events it emits (area 12, chunk
            // 6.1b) or the record of the changing calls it makes (chunk
            // 7.9a); an action that does none of these keeps none, since
            // running it again changes nothing.
            let keys = jadpo_check::routes::keys_store(db, project, &key);
            (Run::Action(id), keys)
        } else {
            // A socket the client only listens on runs nothing for a
            // message (chunk WS2b).
            (Run::Listens, None)
        };
        let lowered = |args: &[jadpo_check::routes::Arg]| -> Vec<Arg> {
            args.iter()
                .map(|arg| Arg {
                    root: match &arg.root {
                        ArgRoot::Input => jadpo_std::http::ArgRoot::Input,
                        ArgRoot::Param(name) => jadpo_std::http::ArgRoot::Param(
                            params.iter().position(|p| p == name).unwrap_or(0) as u32,
                        ),
                        ArgRoot::Caller => jadpo_std::http::ArgRoot::Caller,
                        ArgRoot::Flag(name) => jadpo_std::http::ArgRoot::Flag(
                            crate::flags::number(db, project, name).unwrap_or(0),
                        ),
                        // `result` is read only by `settle:`'s `answer:`.
                        ArgRoot::Result => jadpo_std::http::ArgRoot::Input,
                        ArgRoot::SocketId => jadpo_std::http::ArgRoot::SocketId,
                        ArgRoot::Close => jadpo_std::http::ArgRoot::Close,
                    },
                    path: arg.path.clone(),
                })
                .collect()
        };
        let args = route
            .run
            .as_ref()
            .map(|run| lowered(&run.args))
            .unwrap_or_default();
        // A socket's `opened:` and `closed:` (area 7, "WebSockets").
        let hook = |run: &Option<jadpo_check::routes::Run>| {
            let run = run.as_ref()?;
            let key = jadpo_check::graph::declaration_key(&lookup, &run.name)?;
            Some(jadpo_std::http::SocketHook {
                callable: callable(&key)?,
                args: lowered(&run.args),
            })
        };
        let (opened, closed) = (hook(&route.opened), hook(&route.closed));
        // What it waits for, and the query it answers with (area 7,
        // "Waiting for follow-on work"; chunk 6.3).
        let settle = match &route.settle {
            Some(settle) => {
                let Some(query) = query_named(&settle.answer.name) else {
                    continue;
                };
                Some(SettlePlan {
                    answer: Box::new(query.read.clone()),
                    args: settle
                        .answer
                        .args
                        .iter()
                        .map(|arg| arg.path.clone())
                        .collect(),
                    codecs: settle
                        .params
                        .iter()
                        .map(|ty| codecs.codec(&jadpo_check::graph::type_ref(&lookup, ty)))
                        .collect(),
                    within_ms: settle.within_ms,
                })
            }
            None => None,
        };
        for failure in &route.fails {
            let Some(key) = jadpo_check::graph::declaration_key(&lookup, failure) else {
                continue;
            };
            if out.failure(key.as_str()).is_some() {
                continue;
            }
            let client = graph
                .find(&key)
                .map(|id| {
                    graph
                        .fields(id)
                        .into_iter()
                        .filter(|field| {
                            matches!(
                                graph.node(*field).detail,
                                Detail::Field {
                                    section: Some(Section::Client),
                                    ..
                                }
                            )
                        })
                        .map(|field| {
                            let node = graph.node(field);
                            (
                                last(&node.name).to_string(),
                                codecs.codec(&TypeRef::Field(node.key.clone())),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            out.failures.push(FailureCodec {
                key: key.as_str().to_string(),
                client,
            });
        }
        let line = graph
            .get(&route.key)
            .and_then(|node| node.place.as_ref())
            .map_or(1, |place| place.lines.0);
        // Its placeholders that hold personal data, which a recording of a
        // failing request keeps only as a keyed hash (chunk E1b).
        let personal: Vec<u32> = route
            .segments
            .iter()
            .filter_map(|segment| match segment {
                routes::Segment::Param { ty, .. } => Some(ty),
                routes::Segment::Fixed(_) => None,
            })
            .enumerate()
            .filter(|(_, ty)| {
                !jadpo_check::ai_personal::standard_personal(
                    jadpo_check::types::type_table(db, project),
                    ty,
                )
                .is_empty()
            })
            .map(|(at, _)| u32::try_from(at).unwrap_or(u32::MAX))
            .collect();
        if !personal.is_empty() {
            let number = u32::try_from(out.routes.len()).unwrap_or(u32::MAX);
            out.personal.params.insert(number, personal);
        }
        out.routes.push(RoutePlan {
            key: route.key.as_str().to_string(),
            method: route.method,
            segments,
            api: api as u32,
            input,
            output,
            status: route.status,
            deadline_ms: route.deadline_ms,
            run,
            settle,
            stream,
            sends: route.sends.clone(),
            immutable: route.immutable,
            socket: route.socket,
            opened,
            closed,
            cache,
            links: route
                .output
                .as_ref()
                .is_some_and(|ty| jadpo_check::types::holds_file(&lookup, ty)),
            keys,
            args,
            authentication: route.authentication,
            caller: route.caller,
            confirm: route.confirm,
            bot_check: route.bot_check,
            rate_limit: routes::limit_of(apis, group, route),
            file: group.path.clone(),
            line,
        });
    }
    // Each confirmed route's `<path>/confirmation` (area 8, "Confirm one
    // request with a passkey"), in its API, asked with its method: the
    // runtime reads the request as the route itself would and answers with
    // the options.
    let confirmed: Vec<(usize, RoutePlan)> = out
        .routes
        .iter()
        .enumerate()
        .filter(|(_, route)| route.confirm)
        .map(|(at, route)| (at, route.clone()))
        .collect();
    for (at, route) in confirmed {
        let mut segments = route.segments.clone();
        segments.push(Segment::Fixed(
            jadpo_std::http::CONFIRMATION_SEGMENT.to_string(),
        ));
        let method = jadpo_std::http::confirmation_method(route.method);
        out.routes.push(RoutePlan {
            key: format!(
                "route {} {}",
                method.word(),
                jadpo_std::http::path_text(&segments)
            ),
            method,
            segments,
            api: route.api,
            input: None,
            output: None,
            status: jadpo_std::SuccessStatus::Ok,
            deadline_ms: jadpo_std::http::DEFAULT_DEADLINE_MS,
            run: Run::Confirmation(at as u32),
            settle: None,
            stream: false,
            sends: None,
            links: false,
            immutable: false,
            socket: false,
            opened: None,
            closed: None,
            cache: None,
            keys: None,
            args: Vec::new(),
            authentication: route.authentication,
            caller: Some(jadpo_std::http::PrincipalKind::User),
            confirm: false,
            bot_check: false,
            rate_limit: None,
            file: "generated".to_string(),
            line: 0,
        });
    }
    // The exchange the runtime answers (area 8, "Ways to sign in"): in
    // the first API that accepts service keys, which the token it gives
    // signs in to, as every API that accepts them is.
    let exchange_api = out.apis.iter().position(|api| {
        api.methods
            .contains(&jadpo_std::AuthenticationMethod::ServiceKey)
    });
    if identity.exchanges()
        && let Some(api) = exchange_api
        && serving(&out.apis[api].name)
    {
        out.routes.push(RoutePlan {
            key: format!("route POST /{}", jadpo_std::http::EXCHANGE_PATH.join("/")),
            method: jadpo_std::HttpMethod::Post,
            segments: jadpo_std::http::EXCHANGE_PATH
                .iter()
                .map(|text| Segment::Fixed(text.to_string()))
                .collect(),
            api: api as u32,
            input: None,
            output: None,
            status: jadpo_std::SuccessStatus::Ok,
            deadline_ms: jadpo_std::http::DEFAULT_DEADLINE_MS,
            run: Run::Exchange,
            settle: None,
            stream: false,
            sends: None,
            links: false,
            immutable: false,
            socket: false,
            opened: None,
            closed: None,
            cache: None,
            keys: None,
            args: Vec::new(),
            authentication: jadpo_std::http::Authentication::Required,
            caller: Some(jadpo_std::http::PrincipalKind::Service),
            confirm: false,
            bot_check: false,
            rate_limit: None,
            file: "generated".to_string(),
            line: 0,
        });
    }
    // The passkey routes the runtime answers (area 8, "Passkeys"): in the
    // first API that accepts browser sessions, whose cookie they read and
    // start.
    let passkey_api = out.apis.iter().position(|api| {
        api.methods
            .contains(&jadpo_std::AuthenticationMethod::BrowserSession)
    });
    if let Some(passkey) = identity.passkeys()
        && let Some(api) = passkey_api
        && serving(&out.apis[api].name)
    {
        let id = codecs.codec(&TypeRef::Builtin(jadpo_std::Builtin::Uuid));
        for step in jadpo_std::http::PasskeyStep::ALL {
            let segments = step.segments(&passkey.path);
            out.routes.push(RoutePlan {
                key: format!("route {} /{}", step.method().word(), segments.join("/")),
                method: step.method(),
                segments: segments
                    .into_iter()
                    .map(|text| {
                        if text == jadpo_std::http::PASSKEY_ID {
                            Segment::Param {
                                name: "passkey_id".to_string(),
                                codec: id,
                            }
                        } else {
                            Segment::Fixed(text)
                        }
                    })
                    .collect(),
                api: api as u32,
                input: None,
                output: None,
                status: step.status(),
                deadline_ms: jadpo_std::http::DEFAULT_DEADLINE_MS,
                run: Run::Passkey(step),
                settle: None,
                stream: false,
                sends: None,
                links: false,
                immutable: false,
                socket: false,
                opened: None,
                closed: None,
                cache: None,
                keys: None,
                args: Vec::new(),
                authentication: step.authentication(),
                caller: (step.authentication().needs_caller())
                    .then_some(jadpo_std::http::PrincipalKind::User),
                confirm: false,
                bot_check: false,
                rate_limit: None,
                file: "generated".to_string(),
                line: 0,
            });
        }
    }
    // Each sign-in provider's two routes the runtime answers (area 8,
    // "Providers"; chunk A7b), in the same API, whose session they start.
    if let Some(api) = passkey_api
        && serving(&out.apis[api].name)
    {
        for (at, provider) in identity.providers.iter().enumerate() {
            for step in jadpo_std::http::ProviderStep::ALL {
                let segments = step.segments(&provider.name);
                out.routes.push(RoutePlan {
                    key: format!("route {} /{}", step.method().word(), segments.join("/")),
                    method: step.method(),
                    segments: segments.into_iter().map(Segment::Fixed).collect(),
                    api: api as u32,
                    input: None,
                    output: None,
                    status: step.status(),
                    deadline_ms: jadpo_std::http::DEFAULT_DEADLINE_MS,
                    run: Run::Provider(at as u32, step),
                    settle: None,
                    stream: false,
                    sends: None,
                    links: false,
                    immutable: false,
                    socket: false,
                    opened: None,
                    closed: None,
                    cache: None,
                    keys: None,
                    args: Vec::new(),
                    authentication: step.authentication(),
                    caller: None,
                    confirm: false,
                    bot_check: false,
                    rate_limit: None,
                    file: "generated".to_string(),
                    line: 0,
                });
            }
        }
    }
    // An OAuth provider's endpoints the runtime answers (area 8, "Acting
    // as an OAuth provider"), in the same API, at the origin its consent
    // page is served from.
    if identity.oauth().is_some()
        && let Some(api) = passkey_api
        && serving(&out.apis[api].name)
    {
        for step in
            jadpo_std::oauth::OAuthStep::served(jadpo_check::tools::serves_tools(db, project))
        {
            let segments = step.segments();
            // A client registering itself is counted against its address,
            // ten a minute (area 8, "Clients that register themselves").
            let rate_limit = (step == jadpo_std::oauth::OAuthStep::Register).then(|| {
                jadpo_std::http::RouteLimit::Own(jadpo_std::http::RouteRateLimit {
                    limit: jadpo_std::oauth::REGISTER_LIMIT,
                    by: jadpo_std::RateLimitKey::Ip,
                    counted: format!("route POST {}", step.path()),
                })
            });
            out.routes.push(RoutePlan {
                key: format!("route {} {}", step.method().word(), step.path()),
                method: step.method(),
                segments: segments.into_iter().map(Segment::Fixed).collect(),
                api: api as u32,
                input: None,
                output: None,
                status: step.status(),
                deadline_ms: jadpo_std::http::DEFAULT_DEADLINE_MS,
                run: Run::OAuth(step),
                settle: None,
                stream: false,
                sends: None,
                links: false,
                immutable: false,
                socket: false,
                opened: None,
                closed: None,
                cache: None,
                keys: None,
                args: Vec::new(),
                authentication: step.authentication(),
                caller: None,
                confirm: false,
                bot_check: false,
                rate_limit,
                file: "generated".to_string(),
                line: 0,
            });
        }
    }
    // Each grant's three routes the runtime answers (area 11,
    // "Connecting"; chunk K12), in the same API, at the origin the provider
    // sends the person back to.
    if let Some(api) = passkey_api
        && serving(&out.apis[api].name)
    {
        let grants = &jadpo_check::grants::grants(db, project).connections;
        for (at, connection) in grants.iter().enumerate() {
            for step in jadpo_std::http::GrantStep::ALL {
                let segments = step.segments(&connection.name);
                out.routes.push(RoutePlan {
                    key: format!("route {} /{}", step.method().word(), segments.join("/")),
                    method: step.method(),
                    segments: segments.into_iter().map(Segment::Fixed).collect(),
                    api: api as u32,
                    input: None,
                    output: None,
                    status: step.status(),
                    deadline_ms: jadpo_std::http::DEFAULT_DEADLINE_MS,
                    run: Run::Grant(at as u32, step),
                    settle: None,
                    stream: false,
                    sends: None,
                    links: false,
                    immutable: false,
                    socket: false,
                    opened: None,
                    closed: None,
                    cache: None,
                    keys: None,
                    args: Vec::new(),
                    authentication: step.authentication(),
                    caller: (step.authentication().needs_caller())
                        .then_some(jadpo_std::http::PrincipalKind::User),
                    confirm: false,
                    bot_check: false,
                    rate_limit: None,
                    file: "generated".to_string(),
                    line: 0,
                });
            }
        }
    }
    // The magic-link routes the runtime answers (area 8, "Magic links"),
    // in the same API; the redemption only with API tokens.
    if let Some(magic) = identity.magic_link_routes()
        && let Some(api) = passkey_api
        && serving(&out.apis[api].name)
    {
        let api_tokens = identity.built(jadpo_std::AuthenticationMethod::ApiToken);
        for step in jadpo_std::http::MagicLinkStep::ALL {
            if step == jadpo_std::http::MagicLinkStep::Redeem && !api_tokens {
                continue;
            }
            let segments = step.segments(&magic.path);
            out.routes.push(RoutePlan {
                key: format!("route {} /{}", step.method().word(), segments.join("/")),
                method: step.method(),
                segments: segments.into_iter().map(Segment::Fixed).collect(),
                api: api as u32,
                input: None,
                output: None,
                status: step.status(),
                deadline_ms: jadpo_std::http::DEFAULT_DEADLINE_MS,
                run: Run::MagicLink(step),
                settle: None,
                stream: false,
                sends: None,
                links: false,
                immutable: false,
                socket: false,
                opened: None,
                closed: None,
                cache: None,
                keys: None,
                args: Vec::new(),
                authentication: step.authentication(),
                caller: None,
                confirm: false,
                bot_check: checking && step == jadpo_std::http::MagicLinkStep::Request,
                rate_limit: None,
                file: "generated".to_string(),
                line: 0,
            });
        }
    }
    // The data-request routes the runtime answers (area 15, "Data
    // requests"), in the same API.
    let privacy = jadpo_check::privacy::privacy(db, project);
    if privacy.routes()
        && let Some(api) = passkey_api
        && serving(&out.apis[api].name)
    {
        for step in jadpo_std::http::PrivacyStep::ALL {
            if step.self_service() && privacy.self_service.is_none() {
                continue;
            }
            let segments = step.segments(&privacy.path);
            out.routes.push(RoutePlan {
                key: format!("route {} /{}", step.method().word(), segments.join("/")),
                method: step.method(),
                segments: segments.into_iter().map(Segment::Fixed).collect(),
                api: api as u32,
                input: None,
                output: None,
                status: step.status(),
                deadline_ms: jadpo_std::http::DEFAULT_DEADLINE_MS,
                run: Run::Privacy(step),
                settle: None,
                stream: false,
                sends: None,
                links: false,
                immutable: false,
                socket: false,
                opened: None,
                closed: None,
                cache: None,
                keys: None,
                args: Vec::new(),
                authentication: step.authentication(),
                caller: (step.authentication().needs_caller())
                    .then_some(jadpo_std::http::PrincipalKind::User),
                confirm: false,
                bot_check: checking && step == jadpo_std::http::PrivacyStep::Request,
                rate_limit: None,
                file: "generated".to_string(),
                line: 0,
            });
        }
    }
    // A bulk email's unsubscribe (area 16, "Bulk mail"; chunk L2e), in the
    // first API that accepts browser sessions, whose origin its links
    // name; its key's setting is numbered once the table is made.
    if let Some(bulk) = &jadpo_check::emails::settings(db, project).bulk
        && let Some(store) = &bulk.store
        && let Some(api) = passkey_api
        && serving(&out.apis[api].name)
    {
        let segments: Vec<String> = jadpo_std::email::UNSUBSCRIBE_PATH
            .iter()
            .map(|text| text.to_string())
            .collect();
        out.routes.push(RoutePlan {
            key: format!("route POST /{}", segments.join("/")),
            method: jadpo_std::HttpMethod::Post,
            segments: segments.into_iter().map(Segment::Fixed).collect(),
            api: api as u32,
            input: None,
            output: None,
            status: jadpo_std::SuccessStatus::NoContent,
            deadline_ms: jadpo_std::http::DEFAULT_DEADLINE_MS,
            run: Run::Unsubscribe {
                store: store.clone(),
                key: None,
            },
            settle: None,
            stream: false,
            sends: None,
            links: false,
            immutable: false,
            socket: false,
            opened: None,
            closed: None,
            cache: None,
            keys: None,
            args: Vec::new(),
            authentication: jadpo_std::http::Authentication::Public,
            caller: None,
            confirm: false,
            bot_check: false,
            rate_limit: None,
            file: "generated".to_string(),
            line: 0,
        });
    }
    // Each API's own OpenAPI document (area 7, "OpenAPI"), as `jadpo
    // check` writes it to `build/openapi/<api>.json`.
    let served = jadpo_check::routes::served::served(db, project);
    if !served.is_empty() {
        let title = jadpo_check::routes::openapi::title(db, project);
        let documents = jadpo_check::routes::openapi::documents(db, project, &title);
        for served in served {
            if !serving(&served.api) {
                continue;
            }
            let Some(api) = out.apis.iter().position(|api| api.name == served.api) else {
                continue;
            };
            let Some((_, document)) = documents.iter().find(|(name, _)| *name == served.api) else {
                continue;
            };
            out.routes.push(RoutePlan {
                key: format!("route GET {}", served.path()),
                method: jadpo_std::HttpMethod::Get,
                segments: served
                    .segments
                    .iter()
                    .cloned()
                    .map(Segment::Fixed)
                    .collect(),
                api: api as u32,
                input: None,
                output: None,
                status: jadpo_std::SuccessStatus::Ok,
                deadline_ms: jadpo_std::http::DEFAULT_DEADLINE_MS,
                run: Run::OpenApi(document.to_document()),
                settle: None,
                stream: false,
                sends: None,
                links: false,
                immutable: false,
                socket: false,
                opened: None,
                closed: None,
                cache: None,
                keys: None,
                args: Vec::new(),
                authentication: served.authentication,
                caller: None,
                confirm: false,
                bot_check: false,
                rate_limit: None,
                file: "generated".to_string(),
                line: 0,
            });
        }
    }
    // Each API's `GET <prefix>/flags` while a flag has `client: true`
    // (area 16, "Flags in browsers and apps"; chunk B10), answering each
    // such flag by its number in the flags plan, in name order.
    let client: Vec<u32> = jadpo_check::flags::flags(db, project)
        .flags
        .iter()
        .enumerate()
        .filter(|(_, flag)| flag.client)
        .filter_map(|(at, _)| u32::try_from(at).ok())
        .collect();
    for served in jadpo_check::routes::served::flags_served(db, project) {
        if !serving(&served.api) {
            continue;
        }
        let Some(api) = out.apis.iter().position(|api| api.name == served.api) else {
            continue;
        };
        out.routes.push(RoutePlan {
            key: format!("route GET {}", served.path()),
            method: jadpo_std::HttpMethod::Get,
            segments: served
                .segments
                .iter()
                .cloned()
                .map(Segment::Fixed)
                .collect(),
            api: api as u32,
            input: None,
            output: None,
            status: jadpo_std::SuccessStatus::Ok,
            deadline_ms: jadpo_std::http::DEFAULT_DEADLINE_MS,
            // Its tenants' members are found by the plan once the table is
            // made (chunk B17).
            run: Run::Flags {
                numbers: client.clone(),
                member: None,
            },
            settle: None,
            stream: false,
            sends: None,
            links: false,
            immutable: false,
            socket: false,
            opened: None,
            closed: None,
            cache: None,
            keys: None,
            args: Vec::new(),
            authentication: served.authentication,
            caller: None,
            confirm: false,
            bot_check: false,
            rate_limit: None,
            file: "generated".to_string(),
            line: 0,
        });
    }
    mcp(
        db,
        project,
        &mut codecs,
        &mut out,
        (callable, queries),
        &serving,
    );
    out.codecs = codecs.codecs;
    // A deployable's routes in the APIs it serves, numbered among those.
    if pruning.is_some() {
        let places: Vec<Option<u32>> = {
            let mut next = 0u32;
            out.apis
                .iter()
                .map(|api| {
                    serving(&api.name).then(|| {
                        next += 1;
                        next - 1
                    })
                })
                .collect()
        };
        for route in &mut out.routes {
            route.api = places
                .get(route.api as usize)
                .copied()
                .flatten()
                .unwrap_or(u32::MAX);
        }
        out.apis.retain(|api| serving(&api.name));
    }
    out
}

/// Numbers the codecs of the types the routes use, once each.
pub(crate) struct Codecs<'t> {
    types: &'t mut Types,
    codecs: Vec<Codec>,
    ids: HashMap<(TypeRef, FilesAs, bool), CodecId>,
    /// The locales the application supports, when it declares them: a
    /// `Locale` on the wire is one of these or an invalid value (area 10,
    /// "Locales").
    locales: Option<jadpo_std::LocalePlan>,
    /// How a `File` is written in the type whose codec is being made.
    files: FilesAs,
    /// Whether the type whose codec is being made is stored, so each type,
    /// field and variant in it is written by the name it was born with
    /// (area 5, "What a rename keeps").
    born: bool,
}

/// The wrapper [`with_born_names`] asks for a stored type's codec by.
const BORN_NAMES: &str = "born names";

/// `ty`, written and read with each field and variant inside it by the
/// name it was born with, as an entity's column stores it (area 5, "What a
/// rename keeps").
pub(crate) fn with_born_names(ty: TypeRef) -> TypeRef {
    TypeRef::Std(BORN_NAMES.to_string(), vec![ty])
}

/// How a codec writes a `File` (chunk B14): as the record the runtime
/// keeps, as its signed link, what a route sends and a person's export
/// holds, or as its bytes, what an operation's `input:` and a webhook's
/// `reply:` send. A type is made once for each way it is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FilesAs {
    Kept,
    Links,
    Bytes,
    /// As an audited entity's history keeps one: its id, name, size and
    /// digest (chunk B16).
    Audited,
}

/// `ty`, written with each `File` it holds as its signed link, when it
/// holds one: what [`Codecs::codec`] makes the link's codec for.
pub(crate) fn files_as_links(ty: TypeRef) -> TypeRef {
    TypeRef::Std(jadpo_std::files::FILES_AS_LINKS.to_string(), vec![ty])
}

/// `ty`, written with each `File` it holds as its bytes in Base64.
pub(crate) fn files_as_bytes(ty: TypeRef) -> TypeRef {
    TypeRef::Std(jadpo_std::files::FILES_AS_BYTES.to_string(), vec![ty])
}

/// `ty`, written with each `File` it holds as an audited entity's history
/// keeps it, its id, name, size and digest (area 16, "Files in a history";
/// chunk B16).
pub(crate) fn files_as_audited(ty: TypeRef) -> TypeRef {
    TypeRef::Std(jadpo_std::files::FILES_AS_AUDITED.to_string(), vec![ty])
}

/// What a type is made of, for its codec.
enum Made {
    Scalar,
    Object(Key),
    Enum(Key),
    StdEnum(String),
    List(TypeRef),
    /// A `Vector` (area 19, chunk 5.5s2): a list of single-precision
    /// floats, each a JSON number.
    Floats,
    Set(TypeRef),
    Map(TypeRef, TypeRef),
    Page(TypeRef),
    /// `IssuedToken` or `IssuedKey` (area 8), or `DecodeProblem` (area
    /// 19).
    Issued(&'static str),
    /// A batch type (area 12, chunk 6.4): a run kept in an entity field or
    /// saved with another run.
    Batch(&'static str),
    /// A standard object type, `InstantRange` (area 19): its fields from
    /// its data entry.
    StdObject(&'static jadpo_std::StandardType),
    /// `Range<T>` (area 19): its two ends, each a `T` or `null`.
    Range(TypeRef),
    /// `Feature<G, P>` (area 20): its geometry's and its properties'
    /// types.
    Feature(TypeRef, TypeRef),
    /// `FeatureCollection<G, P>` (area 20): its type arguments.
    FeatureCollection(Vec<TypeRef>),
    /// A `FileContents`, or a `File` sent as its bytes (chunk B14),
    /// Base64 as `Bytes` is.
    Bytes,
    /// A provider package's `AnyObject` field (areas 2 and 11, "Types"):
    /// any of the app's object types.
    AnyObject,
    Unknown,
}

impl<'t> Codecs<'t> {
    /// No codec numbered yet, over `types`.
    pub(crate) fn new(types: &'t mut Types) -> Codecs<'t> {
        Codecs {
            types,
            codecs: Vec::new(),
            ids: HashMap::new(),
            locales: None,
            files: FilesAs::Kept,
            born: false,
        }
    }

    /// Writes a `File` as its signed link, as a route sends one.
    pub(crate) fn sending_links(mut self) -> Codecs<'t> {
        self.files = FilesAs::Links;
        self
    }

    /// Reads a `Locale` as one of `locales` only.
    pub(crate) fn supporting(mut self, locales: Option<jadpo_std::LocalePlan>) -> Codecs<'t> {
        self.locales = locales;
        self
    }

    /// An `Int` codec's twin that writes a JSON number.
    fn as_number(&mut self, id: CodecId) -> CodecId {
        if let Some(Codec::Nullable(inner)) = self.codecs.get(id.0 as usize).cloned() {
            let inner = self.as_number(inner);
            let number = CodecId(self.codecs.len() as u32);
            self.codecs.push(Codec::Nullable(inner));
            return number;
        }
        let Some(Codec::Scalar {
            builtin, validator, ..
        }) = self.codecs.get(id.0 as usize).cloned()
        else {
            return id;
        };
        let number = CodecId(self.codecs.len() as u32);
        self.codecs.push(Codec::Scalar {
            builtin,
            validator,
            int_as_number: true,
        });
        number
    }

    /// The codec of a tool's arguments (area 7, "Actions as tools for
    /// agents"): an object called `name` with a field for each of
    /// `fields`, by its name and type, `none` when one that may be left out
    /// is.
    pub(crate) fn arguments(&mut self, name: &str, fields: &[(String, TypeRef, bool)]) -> CodecId {
        let shape = self.types.arguments_shape(name, fields);
        let fields = fields.iter().map(|(_, ty, _)| self.codec(ty)).collect();
        let id = CodecId(self.codecs.len() as u32);
        self.codecs.push(Codec::Object {
            shape,
            fields,
            validator: None,
        });
        id
    }

    /// Every codec numbered, by number.
    pub(crate) fn into_codecs(self) -> Vec<Codec> {
        self.codecs
    }

    pub(crate) fn codec(&mut self, ty: &TypeRef) -> CodecId {
        // A type asked for with its files written another way: its own
        // codec, made that way.
        if let TypeRef::Std(name, args) = ty
            && let [inner] = args.as_slice()
            && let Some(files) = match name.as_str() {
                jadpo_std::files::FILES_AS_LINKS => Some(FilesAs::Links),
                jadpo_std::files::FILES_AS_BYTES => Some(FilesAs::Bytes),
                jadpo_std::files::FILES_AS_AUDITED => Some(FilesAs::Audited),
                _ => None,
            }
        {
            let before = std::mem::replace(&mut self.files, files);
            let id = self.codec(inner);
            self.files = before;
            return id;
        }
        if let TypeRef::Std(name, args) = ty
            && let [inner] = args.as_slice()
            && name == BORN_NAMES
        {
            let before = std::mem::replace(&mut self.born, true);
            let id = self.codec(inner);
            self.born = before;
            return id;
        }
        let at = (ty.clone(), self.files, self.born);
        if let Some(id) = self.ids.get(&at) {
            return *id;
        }
        // Reserved first, so a type that holds itself (through a list)
        // refers to its own number.
        let id = CodecId(self.codecs.len() as u32);
        self.codecs.push(Codec::Nullable(id));
        self.ids.insert(at, id);
        let codec = if self.types.is_nullable(ty) && !matches!(ty, TypeRef::Field(_)) {
            match ty {
                TypeRef::Nullable(inner) => Codec::Nullable(self.codec(inner)),
                _ => self.made(ty),
            }
        } else if self.types.is_nullable(ty) {
            // A field declared `T?`: its own codec without the `?`.
            let inner = self.made(ty);
            let inner_id = CodecId(self.codecs.len() as u32);
            self.codecs.push(inner);
            Codec::Nullable(inner_id)
        } else {
            self.made(ty)
        };
        if let Some(slot) = self.codecs.get_mut(id.0 as usize) {
            *slot = codec;
        }
        id
    }

    /// The codec of field `key`: its type's, and for a provider package's
    /// field that says how it is sent (area 11, "Decoding"; chunk 7.2c2),
    /// that type's wrapped in how the provider sends it.
    fn field_codec(&mut self, key: &Key) -> CodecId {
        let ty = TypeRef::Field(key.clone());
        let contract = self.codec(&ty);
        let Some(coding) = self.types.field_coding(key).cloned() else {
            return contract;
        };
        let coding = match coding {
            jadpo_graph::FieldCoding::Encoding { name, unit } => {
                use jadpo_std::Builtin;
                use jadpo_std::provider::{WireEncoding, WireHeld};
                let Some(encoding) = WireEncoding::from_name(&name) else {
                    return contract;
                };
                // What the field holds where the encoding alone doesn't
                // say how it is read (chunk WR1): a quantity's unit, the
                // one currency an amount of money is in, or a `Bool`.
                let chain = self.types.chain(&ty);
                let currency = || {
                    let (_, rules) = chain.as_ref()?;
                    merge(rules)
                        .currency
                        .and_then(jadpo_std::money::code)
                        .map(str::to_string)
                };
                let held = match (encoding, chain.as_ref().map(|(builtin, _)| *builtin)) {
                    (WireEncoding::MinorUnits, _)
                    | (WireEncoding::Number | WireEncoding::Text, Some(Builtin::Money)) => {
                        WireHeld::Money {
                            currency: currency().unwrap_or_default(),
                        }
                    }
                    (WireEncoding::Number | WireEncoding::Text, Some(Builtin::Bool)) => {
                        WireHeld::Bool
                    }
                    (WireEncoding::Number | WireEncoding::Text, Some(Builtin::Quantity(kind))) => {
                        match unit {
                            Some(unit) => WireHeld::Quantity { kind, unit },
                            None => return contract,
                        }
                    }
                    _ => WireHeld::Own,
                };
                jadpo_std::http::WireCoding::Encoding { encoding, held }
            }
            jadpo_graph::FieldCoding::Parts { standard, parts } => {
                jadpo_std::http::WireCoding::Parts { standard, parts }
            }
            jadpo_graph::FieldCoding::Functions {
                decode,
                encode,
                wire,
            } => jadpo_std::http::WireCoding::Functions {
                decode: decode.as_str().to_string(),
                encode: encode.as_str().to_string(),
                wire: self.codec(&wire),
            },
        };
        let id = CodecId(self.codecs.len() as u32);
        self.codecs.push(Codec::Wired { contract, coding });
        id
    }

    /// The shape of the object or variant `key`, its fields' JSON members
    /// their born names when the codec being made is a stored one's.
    fn shape_of(&mut self, key: &Key) -> Option<jadpo_std::types::ShapeId> {
        if self.born {
            self.types.born_shape_id(key)
        } else {
            self.types.shape_id(key)
        }
    }

    /// The codec of `ty` as if it weren't nullable.
    fn made(&mut self, ty: &TypeRef) -> Codec {
        match self.what(ty) {
            Made::Scalar => {
                let (builtin, rules) = self
                    .types
                    .chain(ty)
                    .unwrap_or((jadpo_std::Builtin::Text, Vec::new()));
                Codec::Scalar {
                    builtin,
                    validator: self.types.validator_id(ty),
                    int_as_number: int_as_number(&merge(&rules)),
                }
            }
            Made::Object(key) => {
                let Some(shape) = self.shape_of(&key) else {
                    return self.made_unknown();
                };
                let keys: Vec<String> = self
                    .types
                    .shape(shape)
                    .map(|plan| plan.fields.iter().map(|f| f.key.clone()).collect())
                    .unwrap_or_default();
                let fields = keys
                    .into_iter()
                    .map(|key| self.field_codec(&Key::from_text(key)))
                    .collect();
                // Its rules across its fields, checked once they are read
                // (area 2, "Rules across fields").
                let object = TypeRef::Node(key);
                let validator = (!self.types.across(&object).is_empty())
                    .then(|| self.types.validator_id(&object));
                Codec::Object {
                    shape,
                    fields,
                    validator,
                }
            }
            Made::Enum(key) => {
                let ty_name = self.types.name(&key).to_string();
                // A provider package's variant is sent as its `wire_name:`
                // where it gives one (area 11, chunk 7.2c).
                type Found = (String, u32, Key, bool, Option<String>);
                let variants: Vec<Found> = {
                    let g = self.types.graph();
                    let Some(id) = g.find(&key) else {
                        return Codec::Enum {
                            ty: ty_name,
                            variants: Vec::new(),
                        };
                    };
                    let mut found: Vec<Found> = g
                        .children(id)
                        .filter_map(|child| {
                            let node = g.node(child);
                            match &node.detail {
                                Detail::Variant {
                                    order,
                                    payload,
                                    wire_name,
                                } => Some((
                                    last(&node.name).to_string(),
                                    *order,
                                    node.key.clone(),
                                    *payload,
                                    wire_name.clone(),
                                )),
                                _ => None,
                            }
                        })
                        .collect();
                    found.sort_by_key(|(_, order, ..)| *order);
                    found
                };
                let variants = variants
                    .into_iter()
                    .map(|(name, ordinal, key, payload, wire_name)| {
                        let fields = if payload {
                            self.shape_of(&key).map(|shape| {
                                let keys: Vec<String> = self
                                    .types
                                    .shape(shape)
                                    .map(|plan| plan.fields.iter().map(|f| f.key.clone()).collect())
                                    .unwrap_or_default();
                                let codecs = keys
                                    .into_iter()
                                    .map(|key| self.field_codec(&Key::from_text(key)))
                                    .collect();
                                (shape, codecs)
                            })
                        } else {
                            None
                        };
                        // Stored, by the name it was born with (area 5).
                        let born = key.name().rsplit('.').next().unwrap_or(&name);
                        let wire = match wire_name {
                            Some(wire) => wire,
                            None if self.born => born.to_string(),
                            None => name.clone(),
                        };
                        VariantCodec {
                            wire,
                            name,
                            ordinal,
                            fields,
                        }
                    })
                    .collect();
                Codec::Enum {
                    ty: ty_name,
                    variants,
                }
            }
            // `Geometry`, sent as the GeoJSON geometry it holds (chunk
            // 5.5s).
            Made::StdEnum(name)
                if jadpo_std::standard_type(&name)
                    .is_some_and(|entry| entry.json == jadpo_std::standard::Json::GeoJson) =>
            {
                Codec::Standard { ty: name }
            }
            Made::StdEnum(name) => {
                let spelling = jadpo_std::config::Spelling::of(&name);
                let mut own: Vec<&str> = jadpo_std::enums()
                    .into_iter()
                    .find(|(written, _)| *written == name)
                    .map(|(_, variants)| variants)
                    .unwrap_or_default();
                // A sign-in provider's `SignInMethod`, after the
                // language's own (chunk A7b).
                let providers = self.types.sign_in_providers().to_vec();
                if name == jadpo_std::SignInMethod::NAME {
                    own.extend(providers.iter().map(String::as_str));
                }
                let listed: Vec<(usize, &str)> = own
                    .into_iter()
                    .enumerate()
                    .filter(|(ordinal, _)| {
                        name != jadpo_std::LOCALE
                            || self.locales.as_ref().is_none_or(|plan| {
                                u32::try_from(*ordinal).is_ok_and(|at| plan.supports(at))
                            })
                    })
                    .collect();
                // A choice's variants carry their parts (chunk 5.5i3).
                let variants = listed
                    .into_iter()
                    .map(|(ordinal, variant)| VariantCodec {
                        name: variant.to_string(),
                        wire: spelling.spelling(variant),
                        ordinal: ordinal as u32,
                        fields: self.choice_fields(&name, variant),
                    })
                    .collect();
                Codec::Enum { variants, ty: name }
            }
            Made::List(item) => Codec::List {
                item: self.codec(&item),
                validator: self.types.validator_id(ty),
            },
            Made::Floats => {
                let item = CodecId(self.codecs.len() as u32);
                self.codecs.push(Codec::Float);
                Codec::List {
                    item,
                    validator: self.types.validator_id(ty),
                }
            }
            Made::Set(item) => Codec::Set {
                item: self.codec(&item),
                validator: self.types.validator_id(ty),
            },
            Made::Map(key, value) => Codec::Map {
                key: self.codec(&key),
                value: self.codec(&value),
                validator: self.types.validator_id(ty),
            },
            Made::Page(item) => Codec::Page {
                item: self.codec(&item),
            },
            Made::Issued(name) => {
                let shape = self.types.issued_shape(name);
                let fields = jadpo_std::http::builtin_object_fields(name)
                    .unwrap_or_default()
                    .iter()
                    .map(|(field, builtin)| {
                        self.codec(&crate::types::issued_type(name, field, *builtin))
                    })
                    .collect();
                Codec::Object {
                    shape,
                    fields,
                    validator: None,
                }
            }
            // Each of the app's object types, by the name its records
            // carry, as it goes to a provider: a `File` it holds is sent as
            // its bytes, as one the package's input declares is (chunk
            // B14).
            Made::AnyObject => {
                let before = std::mem::replace(&mut self.files, FilesAs::Bytes);
                let objects = self
                    .types
                    .app_objects()
                    .into_iter()
                    .map(|(name, key)| (name, self.codec(&TypeRef::Node(key))))
                    .collect();
                self.files = before;
                Codec::AnyObject { objects }
            }
            Made::Bytes => {
                let bytes = TypeRef::Builtin(jadpo_std::Builtin::Bytes);
                Codec::Scalar {
                    builtin: jadpo_std::Builtin::Bytes,
                    validator: self.types.validator_id(&bytes),
                    int_as_number: false,
                }
            }
            Made::Batch(name) => {
                let shape = self.types.batch_shape(name);
                let fields = jadpo_std::batch::kept_fields(name)
                    .unwrap_or_default()
                    .iter()
                    .map(|(field, part)| {
                        let id = self.codec(&crate::types::batch_part(*part));
                        // A link's size goes out as a JSON number: no file
                        // comes near the size where one loses precision.
                        if ((name == jadpo_std::files::FILE_LINK
                            || name == jadpo_std::files::AUDITED_FILE)
                            && *field == "size")
                            || (name == jadpo_std::files::UPLOAD_SLOT
                                && matches!(*field, "max_size" | "part_size"))
                        {
                            self.as_number(id)
                        } else {
                            id
                        }
                    })
                    .collect();
                Codec::Object {
                    shape,
                    fields,
                    validator: None,
                }
            }
            Made::StdObject(entry) => {
                let jadpo_std::standard::Holds::Object(fields) = entry.holds else {
                    return self.made_unknown();
                };
                // Sent as its canonical text (area 19, "Time and calendar
                // additions"), or as an object of its fields.
                // A geometry is sent as GeoJSON (chunk 5.5s).
                if matches!(
                    entry.json,
                    jadpo_std::standard::Json::Text | jadpo_std::standard::Json::GeoJson
                ) {
                    return Codec::Standard {
                        ty: entry.name.to_string(),
                    };
                }
                let shape = self.types.standard_shape(entry.name, fields);
                let fields = fields
                    .iter()
                    .map(|(field, part)| {
                        self.codec(&crate::types::part_type(entry.name, field, *part))
                    })
                    .collect();
                // A type built on it with rules of its own, a rate type's
                // currencies, checks the whole value once read (chunk
                // 5.5h4), as its rules across its parts do (chunk 5.5t2).
                let plan = self.types.validator_plan(ty);
                let validator = (!plan.across.is_empty()
                    || !plan.rules.iter().all(jadpo_std::Rules::is_empty))
                .then(|| self.types.validator_id(ty));
                Codec::Object {
                    shape,
                    fields,
                    validator,
                }
            }
            // Its start not after its end, by the rule every range keeps
            // (chunk 5.5t2).
            Made::Range(item) => {
                let shape = self.types.range_shape();
                let end = self.codec(&TypeRef::Nullable(Box::new(item)));
                let range = TypeRef::Std(jadpo_std::RANGE.to_string(), Vec::new());
                Codec::Object {
                    shape,
                    fields: vec![end, end],
                    validator: Some(self.types.validator_id(&range)),
                }
            }
            // A GeoJSON feature and a collection of them (area 20, chunk
            // 5.5u6), through their arguments' codecs.
            Made::Feature(geometry, properties) => Codec::Feature {
                geometry: self.codec(&geometry),
                properties: self.codec(&properties),
            },
            Made::FeatureCollection(args) => {
                let feature = TypeRef::Std(jadpo_std::standard::geo::FEATURE.to_string(), args);
                Codec::FeatureCollection {
                    feature: self.codec(&feature),
                }
            }
            Made::Unknown => self.made_unknown(),
        }
    }

    /// A standard choice's variant's shape and its fields' codecs, from its
    /// entry's parts (chunk 5.5i3); `None` for a variant with no data.
    fn choice_fields(
        &mut self,
        choice: &str,
        variant: &str,
    ) -> Option<(jadpo_std::types::ShapeId, Vec<CodecId>)> {
        let fields = jadpo_std::standard::choice_variant(choice, variant)?;
        let shape = self
            .types
            .shape_id(&Key::new(Kind::Variant, &format!("{choice}.{variant}")))?;
        let host = format!("{choice}.{variant}");
        let codecs = fields
            .iter()
            .map(|(field, part)| self.codec(&crate::types::part_type(&host, field, *part)))
            .collect();
        Some((shape, codecs))
    }

    /// A type the boundary can't carry, which the checker rules out: `Unit`.
    fn made_unknown(&mut self) -> Codec {
        Codec::Scalar {
            builtin: jadpo_std::Builtin::Unit,
            validator: self
                .types
                .validator_id(&TypeRef::Builtin(jadpo_std::Builtin::Unit)),
            int_as_number: false,
        }
    }

    fn what(&self, ty: &TypeRef) -> Made {
        if self.types.chain(ty).is_some() {
            return Made::Scalar;
        }
        let graph = self.types.graph();
        let mut current = ty.clone();
        for _ in 0..DEPTH {
            match current {
                TypeRef::Nullable(inner) => current = *inner,
                TypeRef::Field(key) => match graph.get(&key).map(|node| &node.detail) {
                    Some(Detail::Field { ty, .. }) => current = ty.clone(),
                    _ => return Made::Unknown,
                },
                TypeRef::Node(key) => match graph.get(&key) {
                    Some(node) => match &node.detail {
                        Detail::Type {
                            base: Base::Refines(parent),
                            ..
                        } => current = parent.clone(),
                        Detail::Type {
                            base: Base::Enum, ..
                        } => return Made::Enum(key),
                        _ if matches!(node.kind, Kind::Type | Kind::Entity) => {
                            return Made::Object(key);
                        }
                        _ => return Made::Unknown,
                    },
                    None => return Made::Unknown,
                },
                TypeRef::List(inner) => return Made::List(*inner),
                TypeRef::Set(inner) => return Made::Set(*inner),
                TypeRef::Map(key, value) => return Made::Map(*key, *value),
                TypeRef::Std(name, mut args) if name == "Page" && args.len() == 1 => {
                    return Made::Page(args.remove(0));
                }
                TypeRef::Std(name, mut args) if name == jadpo_std::RANGE && args.len() == 1 => {
                    return Made::Range(args.remove(0));
                }
                TypeRef::Std(name, mut args)
                    if name == jadpo_std::standard::geo::FEATURE && args.len() == 2 =>
                {
                    let properties = args.remove(1);
                    return Made::Feature(args.remove(0), properties);
                }
                TypeRef::Std(name, args)
                    if name == jadpo_std::standard::geo::FEATURE_COLLECTION && args.len() == 2 =>
                {
                    return Made::FeatureCollection(args);
                }
                TypeRef::Std(name, args)
                    if args.is_empty() && name == jadpo_std::provider::ANY_OBJECT =>
                {
                    return Made::AnyObject;
                }
                TypeRef::Std(name, args) if args.is_empty() => {
                    if let Some(entry) = jadpo_std::standard_type(&name) {
                        // A named collection is sent as JSON's own (chunk
                        // 5.5o2): an array of its items, an object of its
                        // entries.
                        let part = |field: &str, part| crate::types::part_type(&name, field, part);
                        match entry.holds {
                            jadpo_std::standard::Holds::Object(_) => {
                                return Made::StdObject(entry);
                            }
                            jadpo_std::standard::Holds::List(jadpo_std::Part::Float) => {
                                return Made::Floats;
                            }
                            jadpo_std::standard::Holds::List(item) => {
                                return Made::List(part("item", item));
                            }
                            jadpo_std::standard::Holds::Map(key, value) => {
                                return Made::Map(part("key", key), part("value", value));
                            }
                            _ => {}
                        }
                    }
                    // A file's bytes, Base64 as `Bytes` is, wherever one
                    // is kept or sent: an event's field among them.
                    if name == jadpo_std::files::FILE_CONTENTS {
                        return Made::Bytes;
                    }
                    if let Some(batch) = jadpo_std::batch::OBJECTS
                        .into_iter()
                        .chain([
                            jadpo_std::files::FILE,
                            jadpo_std::files::FILE_LINK,
                            jadpo_std::files::UPLOAD_SLOT,
                        ])
                        .find(|object| *object == name)
                    {
                        // In what a route sends, a `File` is its signed
                        // link (area 16, "Downloading"), and in what goes
                        // to a provider, its bytes (chunk B14).
                        if batch == jadpo_std::files::FILE {
                            match self.files {
                                FilesAs::Links => {
                                    return Made::Batch(jadpo_std::files::FILE_LINK);
                                }
                                FilesAs::Bytes => return Made::Bytes,
                                FilesAs::Audited => {
                                    return Made::Batch(jadpo_std::files::AUDITED_FILE);
                                }
                                FilesAs::Kept => {}
                            }
                        }
                        return Made::Batch(batch);
                    }
                    return match routes::wire::issued_name(&name) {
                        Some(issued) => Made::Issued(issued),
                        None => Made::StdEnum(name),
                    };
                }
                _ => return Made::Unknown,
            }
        }
        Made::Unknown
    }
}
