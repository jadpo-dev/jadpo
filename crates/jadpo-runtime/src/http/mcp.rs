//! An API's MCP server (area 7, "Actions as tools for agents"; chunk V9):
//! the tools a `tools` declaration lists, served over MCP's Streamable
//! HTTP transport at `<prefix>/mcp`.
//!
//! - **Revisions**: 2026-07-28, each request carrying its version, held
//!   to the `MCP-Protocol-Version`, `Mcp-Method` and `Mcp-Name` headers,
//!   with `server/discover`; and the `initialize` revisions before it for
//!   older clients. No session is kept: each request stands alone, one
//!   JSON object answering it, never a stream.
//! - **Signing in**: only an OAuth access token issued for this endpoint,
//!   `jadpo_mcp_` and 64 hexadecimal digits, whose row names the endpoint
//!   and the client it was given to; anything else is `401` with the
//!   `WWW-Authenticate` challenge naming the endpoint's metadata (RFC
//!   9728), which [`metadata`] serves.
//! - **A call** runs its tool's route, which no request's path finds, as
//!   the person the token signed in, so policy, validation and failures
//!   are a route's; counted for the pair of client and person against the
//!   tool's limit, and written to the log as `mcp.tool_called`, never
//!   with its arguments.

use jadpo_std::http::{CALLER_LIMIT, McpPlan};
use serde_json::{Map, Value as Json, json};

use super::{App, Request, Response};
use crate::Ctx;
use crate::Executor;

/// The revision each request carries its version in, newest first, then
/// the `initialize` revisions.
const MODERN: &str = "2026-07-28";
const SUPPORTED: [&str; 4] = [MODERN, "2025-11-25", "2025-06-18", "2025-03-26"];
/// What a request without `MCP-Protocol-Version` speaks (Streamable HTTP,
/// "Protocol Version Header").
const UNSTATED: &str = "2025-03-26";
/// Where a modern request's `_meta` carries its version.
const VERSION_META: &str = "io.modelcontextprotocol/protocolVersion";
const SERVER_INFO_META: &str = "io.modelcontextprotocol/serverInfo";

/// JSON-RPC's and MCP's error codes.
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const HEADER_MISMATCH: i64 = -32020;
const UNSUPPORTED_VERSION: i64 = -32022;

/// The address a token for `mcp` is asked for with (RFC 8707), and the
/// metadata's `resource`: the issuer's origin with the endpoint's path.
pub(crate) fn resource(issuer: &str, mcp: &McpPlan) -> String {
    let origin = super::signed::origin_of(issuer).unwrap_or_else(|| issuer.to_string());
    let mut out = origin;
    for segment in &mcp.endpoint {
        out.push('/');
        out.push_str(segment);
    }
    out
}

/// Where `mcp`'s metadata is served, at the issuer's origin.
fn metadata_address(issuer: &str, mcp: &McpPlan) -> String {
    let origin = super::signed::origin_of(issuer).unwrap_or_else(|| issuer.to_string());
    let mut out = origin;
    for segment in jadpo_std::http::PROTECTED_RESOURCE_PATH {
        out.push('/');
        out.push_str(segment);
    }
    for segment in &mcp.endpoint {
        out.push('/');
        out.push_str(segment);
    }
    out
}

/// The issuer tokens come from: what the metadata names, and the origin
/// the endpoint's address is made from.
fn issuer(ctx: &mut Ctx<'_>) -> Option<String> {
    ctx.started().auth().oauth_issuer().map(str::to_string)
}

/// `GET /.well-known/oauth-protected-resource<prefix>/mcp` (RFC 9728):
/// the endpoint, the issuer that signs agents in, and every scope a token
/// may carry.
pub(crate) fn metadata(app: &App<'_>, ctx: &mut Ctx<'_>, request_id: &str, at: u32) -> Response {
    let (Some(mcp), Some(issuer)) = (app.table.mcp.get(at as usize), issuer(ctx)) else {
        return super::runtime_failure(
            super::identity::AUTHENTICATION_MISCONFIGURED,
            request_id,
            None,
        );
    };
    let scopes: Vec<&str> = app
        .table
        .identity
        .as_ref()
        .and_then(|identity| identity.oauth.as_ref())
        .map(|oauth| {
            oauth
                .scopes
                .iter()
                .map(|scope| scope.token.as_str())
                .collect()
        })
        .unwrap_or_default();
    let document = json!({
        "resource": resource(&issuer, mcp),
        "authorization_servers": [issuer],
        "scopes_supported": scopes,
        "bearer_methods_supported": ["header"],
        "resource_name": mcp.name,
    });
    json_response(200, &document, "public, max-age=300")
}

/// A JSON-RPC request as it came.
struct Call {
    id: Option<Json>,
    method: String,
    params: Map<String, Json>,
}

/// `POST <prefix>/mcp`: one JSON-RPC message, answered.
pub(crate) async fn answer(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    at: u32,
) -> Response {
    let Some(mcp) = app.table.mcp.get(at as usize) else {
        return super::runtime_failure(super::ROUTE_NOT_FOUND, request_id, None);
    };
    let Some(issuer) = issuer(ctx) else {
        return super::runtime_failure(
            super::identity::AUTHENTICATION_MISCONFIGURED,
            request_id,
            None,
        );
    };
    // A page in a browser may not reach the endpoint from another site
    // (Streamable HTTP, "Security Warning").
    if let Some(origin) = request.header("origin")
        && !allowed_origin(app, ctx, mcp, &issuer, origin)
    {
        return super::runtime_failure(ORIGIN_REFUSED, request_id, None);
    }
    // Who is calling, before anything is read: a token for this endpoint.
    let address = resource(&issuer, mcp);
    let token = request
        .header("authorization")
        .and_then(|header| {
            let (scheme, token) = header.trim().split_once(' ')?;
            scheme.eq_ignore_ascii_case("bearer").then(|| token.trim())
        })
        .map(str::to_string);
    let Some(token) = token else {
        return challenge(app, &issuer, mcp, request_id, None);
    };
    let Some(route) = mcp
        .tools
        .first()
        .and_then(|tool| app.table.routes.get(tool.route as usize))
    else {
        return challenge(app, &issuer, mcp, request_id, Some("invalid_token"));
    };
    let signed_in =
        crate::boxed(|| super::identity::mcp_caller(app, ctx, route, &token, &address)).await;
    let (mut caller, client) = match signed_in {
        Ok(found) => found,
        Err(refused) => {
            if refused.failure.0 == 401 {
                return challenge(app, &issuer, mcp, request_id, Some("invalid_token"));
            }
            return super::identity::refusal(app.table, &refused, request_id);
        }
    };
    // Counted for the pair of client and person, apart from the person's
    // own requests (area 7, "Actions as tools for agents").
    let user = caller
        .key
        .strip_prefix("user ")
        .unwrap_or(&caller.key)
        .to_string();
    caller.key = format!(
        "{} client {}",
        caller.key,
        super::magic_links::format_uuid(&client)
    );
    let call = match parse(&request.body) {
        Ok(call) => call,
        Err(response) => return counted(ctx, &caller.key, request_id, *response).await,
    };
    // A notification, or a client's answer, is taken and needs none.
    let Some(id) = call.id.clone() else {
        return counted(ctx, &caller.key, request_id, accepted()).await;
    };
    let version = match request.header("mcp-protocol-version") {
        Some(version) => version.trim().to_string(),
        None => UNSTATED.to_string(),
    };
    if !SUPPORTED.contains(&version.as_str()) && call.method != "initialize" {
        let error = rpc_error(
            &id,
            UNSUPPORTED_VERSION,
            "Unsupported protocol version",
            Some(json!({ "supported": SUPPORTED, "requested": version })),
        );
        return counted(
            ctx,
            &caller.key,
            request_id,
            json_response(400, &error, "no-store"),
        )
        .await;
    }
    let modern = version == MODERN;
    if modern && let Some(mismatch) = mismatch(request, &call, &version) {
        let error = rpc_error(&id, HEADER_MISMATCH, mismatch, None);
        return counted(
            ctx,
            &caller.key,
            request_id,
            json_response(400, &error, "no-store"),
        )
        .await;
    }
    let result = match call.method.as_str() {
        "initialize" => initialize(mcp, &call),
        "server/discover" => discover(mcp),
        "ping" => Json::Object(Map::new()),
        "tools/list" => {
            let tools: Json = serde_json::from_str(&mcp.listed).unwrap_or(json!([]));
            json!({ "tools": tools })
        }
        "tools/call" => {
            let Some(name) = call.params.get("name").and_then(Json::as_str) else {
                let error = rpc_error(&id, INVALID_PARAMS, "`name` is required", None);
                return counted(
                    ctx,
                    &caller.key,
                    request_id,
                    json_response(200, &error, "no-store"),
                )
                .await;
            };
            let Some(tool) = mcp.tools.iter().find(|tool| tool.name == name) else {
                let error = rpc_error(&id, INVALID_PARAMS, &format!("Unknown tool: {name}"), None);
                return counted(
                    ctx,
                    &caller.key,
                    request_id,
                    json_response(200, &error, "no-store"),
                )
                .await;
            };
            let arguments = match call.params.get("arguments") {
                None | Some(Json::Null) => Json::Object(Map::new()),
                Some(Json::Object(arguments)) => Json::Object(arguments.clone()),
                Some(_) => {
                    let error =
                        rpc_error(&id, INVALID_PARAMS, "`arguments` must be an object", None);
                    return counted(
                        ctx,
                        &caller.key,
                        request_id,
                        json_response(200, &error, "no-store"),
                    )
                    .await;
                }
            };
            let api = app
                .table
                .apis
                .get(mcp.api as usize)
                .map_or("", |api| api.name.as_str());
            let (result, mut ran) = crate::boxed(|| {
                call_tool(
                    app,
                    executor,
                    ctx,
                    request,
                    request_id,
                    (tool.route, caller.clone()),
                    arguments,
                )
            })
            .await;
            let outcome = ran.code.clone().unwrap_or_else(|| "ok".to_string());
            crate::logging::tool_called(ctx, (&user, &client), (api, name), &outcome);
            let mut response =
                json_response(200, &rpc_result(&id, with_era(result, modern)), "no-store");
            response.deferred = std::mem::take(&mut ran.deferred);
            response.calls = std::mem::take(&mut ran.calls);
            response.steps = std::mem::take(&mut ran.steps);
            response.fault = ran.fault.take();
            response.code = ran.code.take();
            response.counted = true;
            return response;
        }
        _ => {
            let error = rpc_error(&id, METHOD_NOT_FOUND, "Method not found", None);
            return counted(
                ctx,
                &caller.key,
                request_id,
                json_response(404, &error, "no-store"),
            )
            .await;
        }
    };
    let response = json_response(200, &rpc_result(&id, with_era(result, modern)), "no-store");
    counted(ctx, &caller.key, request_id, response).await
}

/// A request from a browser on a site other than the issuer's, the
/// browser session's, or one the API's `allowed_origins:` lists.
const ORIGIN_REFUSED: (u16, &str, &str) = (
    403,
    "origin_not_allowed",
    "Requests from this origin aren't accepted.",
);

fn allowed_origin(
    app: &App<'_>,
    ctx: &mut Ctx<'_>,
    mcp: &McpPlan,
    issuer: &str,
    origin: &str,
) -> bool {
    let origin = origin.trim();
    let started = ctx.started();
    let own = [
        super::signed::origin_of(issuer),
        started.auth().origin().and_then(super::signed::origin_of),
    ];
    let _ = app;
    own.iter().flatten().any(|own| own == origin)
        || started
            .origins()
            .of_api(mcp.api)
            .iter()
            .any(|listed| listed == origin)
}

/// `401`, with the challenge that sends an agent to the endpoint's
/// metadata and names every scope it may ask for (MCP, "Authorization").
fn challenge(
    app: &App<'_>,
    issuer: &str,
    mcp: &McpPlan,
    request_id: &str,
    error: Option<&str>,
) -> Response {
    let failure = if error.is_some() {
        super::identity::INVALID_CREDENTIALS
    } else {
        super::identity::AUTHENTICATION_REQUIRED
    };
    let mut response = super::runtime_failure(failure, request_id, None);
    let scopes: Vec<&str> = app
        .table
        .identity
        .as_ref()
        .and_then(|identity| identity.oauth.as_ref())
        .map(|oauth| {
            oauth
                .scopes
                .iter()
                .map(|scope| scope.token.as_str())
                .collect()
        })
        .unwrap_or_default();
    let mut header = format!(
        "Bearer resource_metadata=\"{}\"",
        metadata_address(issuer, mcp)
    );
    if !scopes.is_empty() {
        header.push_str(&format!(", scope=\"{}\"", scopes.join(" ")));
    }
    if let Some(error) = error {
        header.push_str(&format!(", error=\"{error}\""));
    }
    response
        .headers
        .push(("www-authenticate".to_string(), header));
    // A credential that came and was refused counts against its address,
    // as a route's does.
    response.counted = false;
    response
}

/// `response`, once the request has been counted for the pair of client
/// and person against the default limit: the 429 in its place when that
/// is used up.
async fn counted(ctx: &Ctx<'_>, key: &str, request_id: &str, response: Response) -> Response {
    let mut response = match super::counted(ctx, key, CALLER_LIMIT, request_id).await {
        Some(limited) => limited,
        None => response,
    };
    response.counted = true;
    response
}

/// The message in `body`: one JSON-RPC request or notification.
fn parse(body: &[u8]) -> Result<Call, Box<Response>> {
    let Ok(value) = serde_json::from_slice::<Json>(body) else {
        let error = rpc_error(&Json::Null, PARSE_ERROR, "Parse error", None);
        return Err(Box::new(json_response(400, &error, "no-store")));
    };
    let Json::Object(mut message) = value else {
        let error = rpc_error(
            &Json::Null,
            INVALID_REQUEST,
            "Each request is one JSON-RPC message",
            None,
        );
        return Err(Box::new(json_response(400, &error, "no-store")));
    };
    let id = message.remove("id").filter(|id| !id.is_null());
    let method = match message.remove("method") {
        Some(Json::String(method)) => method,
        // A client's answer to a request of the server's, which sends none.
        None if id.is_some()
            && (message.contains_key("result") || message.contains_key("error")) =>
        {
            return Ok(Call {
                id: None,
                method: String::new(),
                params: Map::new(),
            });
        }
        _ => {
            let error = rpc_error(
                id.as_ref().unwrap_or(&Json::Null),
                INVALID_REQUEST,
                "`method` is required",
                None,
            );
            return Err(Box::new(json_response(400, &error, "no-store")));
        }
    };
    if message.get("jsonrpc").and_then(Json::as_str) != Some("2.0") {
        let error = rpc_error(
            id.as_ref().unwrap_or(&Json::Null),
            INVALID_REQUEST,
            "`jsonrpc` must be \"2.0\"",
            None,
        );
        return Err(Box::new(json_response(400, &error, "no-store")));
    }
    let params = match message.remove("params") {
        None | Some(Json::Null) => Map::new(),
        Some(Json::Object(params)) => params,
        Some(_) => {
            let error = rpc_error(
                id.as_ref().unwrap_or(&Json::Null),
                INVALID_PARAMS,
                "`params` must be an object",
                None,
            );
            return Err(Box::new(json_response(200, &error, "no-store")));
        }
    };
    Ok(Call { id, method, params })
}

/// What a modern request's headers say that its body doesn't (Streamable
/// HTTP, "Request Headers"): its version, method or tool.
fn mismatch(request: &Request, call: &Call, version: &str) -> Option<&'static str> {
    let stated = call
        .params
        .get("_meta")
        .and_then(|meta| meta.get(VERSION_META))
        .and_then(Json::as_str);
    if stated != Some(version) {
        return Some("MCP-Protocol-Version doesn't match the request's protocol version");
    }
    if request.header("mcp-method").map(str::trim) != Some(call.method.as_str()) {
        return Some("Mcp-Method doesn't match the request's method");
    }
    if call.method == "tools/call" {
        let named = call.params.get("name").and_then(Json::as_str);
        let header = request
            .header("mcp-name")
            .map(|name| decoded_name(name.trim()));
        if header.as_deref() != named {
            return Some("Mcp-Name doesn't match the tool called");
        }
    }
    None
}

/// An `Mcp-Name` header's value: as sent, or decoded from its
/// `=?base64?…?=` form.
fn decoded_name(value: &str) -> String {
    value
        .strip_prefix("=?base64?")
        .and_then(|rest| rest.strip_suffix("?="))
        .and_then(jadpo_value::encoding::from_base64)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_else(|| value.to_string())
}

/// `initialize`, for a client of a revision before 2026-07-28: the
/// revision it asked for when served, else the newest such.
fn initialize(mcp: &McpPlan, call: &Call) -> Json {
    let asked = call.params.get("protocolVersion").and_then(Json::as_str);
    let version = asked
        .filter(|asked| *asked != MODERN && SUPPORTED.contains(asked))
        .unwrap_or(SUPPORTED[1]);
    let mut result = json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": mcp.name, "version": env!("CARGO_PKG_VERSION") },
    });
    if let (Some(instructions), Json::Object(fields)) = (&mcp.instructions, &mut result) {
        fields.insert(
            "instructions".to_string(),
            Json::from(instructions.as_str()),
        );
    }
    result
}

/// `server/discover`: the revisions served, what the server offers, and
/// what it is for.
fn discover(mcp: &McpPlan) -> Json {
    let mut result = json!({
        "supportedVersions": SUPPORTED,
        "capabilities": { "tools": {} },
        "_meta": {
            SERVER_INFO_META: { "name": mcp.name, "version": env!("CARGO_PKG_VERSION") },
        },
    });
    if let (Some(instructions), Json::Object(fields)) = (&mcp.instructions, &mut result) {
        fields.insert(
            "instructions".to_string(),
            Json::from(instructions.as_str()),
        );
    }
    result
}

/// `result`, marked complete as a 2026-07-28 result is.
fn with_era(mut result: Json, modern: bool) -> Json {
    if modern && let Json::Object(fields) = &mut result {
        fields.insert("resultType".to_string(), Json::from("complete"));
    }
    result
}

/// Runs the tool whose route is `route` as `caller`, with `arguments` its
/// input: the `CallToolResult`, and the route's response, whose work after
/// it and failure code go on with the endpoint's.
async fn call_tool(
    app: &App<'_>,
    executor: &dyn Executor,
    ctx: &mut Ctx<'_>,
    request: &Request,
    request_id: &str,
    (route, caller): (u32, crate::ctx::Caller),
    arguments: Json,
) -> (Json, Response) {
    let called = Request {
        method: "POST".to_string(),
        path: request.path.clone(),
        query: None,
        headers: vec![("content-type".to_string(), "application/json".to_string())],
        body: arguments.to_string().into_bytes(),
        address: request.address.clone(),
        too_large: false,
        stream: None,
        socket: crate::socket::Socket::Unheld,
    };
    let allow = super::trie::Methods::default();
    ctx.admit(caller);
    let response = crate::boxed(|| {
        super::route_request(
            app,
            executor,
            ctx,
            &called,
            request_id,
            super::trie::Found::Route {
                route: Some(route),
                allow,
            },
        )
    })
    .await;
    // A caller the route didn't take is never left for the next request.
    let _ = ctx.take_admitted();
    let text = String::from_utf8_lossy(&response.body).into_owned();
    let failed = !(200..300).contains(&response.status);
    let mut result = Map::new();
    let text = if text.is_empty() {
        "null".to_string()
    } else {
        text
    };
    if !failed && let Ok(value @ Json::Object(_)) = serde_json::from_str::<Json>(&text) {
        result.insert("structuredContent".to_string(), value);
    }
    result.insert(
        "content".to_string(),
        json!([{ "type": "text", "text": text }]),
    );
    result.insert("isError".to_string(), Json::from(failed));
    (Json::Object(result), response)
}

/// `202` with no body: a notification or a client's answer, taken.
fn accepted() -> Response {
    Response {
        status: 202,
        headers: vec![("cache-control".to_string(), "no-store".to_string())],
        ..Response::default()
    }
}

fn rpc_result(id: &Json, result: Json) -> Json {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn rpc_error(id: &Json, code: i64, message: &str, data: Option<Json>) -> Json {
    let mut error = Map::new();
    error.insert("code".to_string(), Json::from(code));
    error.insert("message".to_string(), Json::from(message));
    if let Some(data) = data {
        error.insert("data".to_string(), data);
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": error })
}

fn json_response(status: u16, body: &Json, cache: &str) -> Response {
    Response {
        status,
        headers: vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("cache-control".to_string(), cache.to_string()),
        ],
        body: body.to_string().into_bytes(),
        ..Response::default()
    }
}
