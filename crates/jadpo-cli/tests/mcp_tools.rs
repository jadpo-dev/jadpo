//! An app's actions as MCP tools (area 7, "Actions as tools for agents";
//! area 8, "Clients that register themselves"), end to end over real
//! PostgreSQL: the golden todo, with the OAuth provider of
//! `oauth_provider.rs` and a `tools` declaration serving `add_todo`,
//! `edit_todo` and `todos_page`.
//!
//! An agent is refused without a token and sent to the endpoint's
//! metadata, which names the issuer; it registers itself, asks Ann for a
//! token for the endpoint alone with `resource`, and calls her tools, on
//! both protocol eras, under her policy and the token's scopes. Its token
//! is refused by the app's routes, as a token for the routes is by the
//! endpoint. All of it runs on the interpreter, and on a native
//! deployable `jadpo build` compiles, over HTTP, whose log records each
//! call naming the client and never a token.

use std::collections::BTreeMap;

use jadpo_host_native::{NativeHost, Runtime};
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::Host;
use jadpo_runtime::http::{Request, Worker, serve_request};
use serde_json::{Value, json};

use super::oauth_provider::{
    CALLBACK, CSRF, FIELD_KEY, Got, SESSION, SESSION_KEY, SITE, Send, approved_for, borrowed,
    browser, form, over_http, project_with, refresh, revoke, seed, settings,
};

/// The tools, and the client route of `oauth_provider.rs` the endpoint's
/// token is refused on.
pub(super) const TOOLS: [(&str, &str); 1] = [(
    "domains/todo/tools/todo_tools.jadpo",
    "use todo/actions { add_todo, edit_todo }\nuse todo/queries { todos_page }\n\n/// Todos an agent can manage for the person who signed it in.\ntools TodoTools {\n    actions: [add_todo, edit_todo, todos_page]\n}\n",
)];

const MODERN: &str = "2026-07-28";

/// The endpoint's address, which a token is asked for with.
pub(super) fn endpoint() -> String {
    format!("{SITE}/mcp")
}

/// A 2026-07-28 request for `method`, its headers saying what its body
/// does.
pub(super) fn modern(send: Send<'_>, token: &str, id: u32, method: &str, params: Value) -> Got {
    let mut params = params;
    params["_meta"] = json!({ "io.modelcontextprotocol/protocolVersion": MODERN });
    let name = params["name"].as_str().map(str::to_string);
    let bearer = format!("Bearer {token}");
    let mut headers = vec![
        ("authorization", bearer.as_str()),
        ("content-type", "application/json"),
        ("accept", "application/json, text/event-stream"),
        ("mcp-protocol-version", MODERN),
        ("mcp-method", method),
    ];
    if let Some(name) = &name {
        headers.push(("mcp-name", name.as_str()));
    }
    let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
    send("POST", "/mcp", &headers, &body.to_string())
}

/// A request of an `initialize` revision, `version`.
fn legacy(send: Send<'_>, token: &str, version: Option<&str>, body: &Value) -> Got {
    let bearer = format!("Bearer {token}");
    let mut headers = vec![
        ("authorization", bearer.as_str()),
        ("content-type", "application/json"),
        ("accept", "application/json, text/event-stream"),
    ];
    if let Some(version) = version {
        headers.push(("mcp-protocol-version", version));
    }
    send("POST", "/mcp", &headers, &body.to_string())
}

/// A 2026-07-28 tool call's result.
pub(super) fn called(send: Send<'_>, token: &str, tool: &str, arguments: Value) -> Value {
    let got = modern(
        send,
        token,
        7,
        "tools/call",
        json!({ "name": tool, "arguments": arguments }),
    );
    assert_eq!(got.status, 200, "{}", got.text());
    let answer = got.json();
    assert_eq!(answer["jsonrpc"], "2.0");
    assert_eq!(answer["id"], 7);
    answer["result"].clone()
}

/// The envelope a failed call's text holds.
fn failure(result: &Value) -> Value {
    assert_eq!(result["isError"], true, "{result}");
    let text = result["content"][0]["text"].as_str().expect("its text");
    serde_json::from_str(text).expect("the failure envelope")
}

/// A sign-in for the endpoint with `scope`: the access token and the
/// refresh token.
fn signed_in(send: Send<'_>, client_id: &str, scope: &str) -> (String, String) {
    let resource = endpoint();
    let (code, verifier) = approved_for(send, client_id, scope, None, Some(&resource));
    let token = send(
        "POST",
        "/oauth/token",
        &[("content-type", "application/x-www-form-urlencoded")],
        &form(&[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", CALLBACK),
            ("client_id", client_id),
            ("code_verifier", &verifier),
            ("resource", &resource),
        ]),
    );
    assert_eq!(token.status, 200, "{}", token.text());
    assert_eq!(token.header("cache-control"), ["no-store"]);
    let token = token.json();
    let access = token["access_token"].as_str().expect("a token").to_string();
    assert!(access.starts_with("jadpo_mcp_"), "{access}");
    assert_eq!(access.len(), "jadpo_mcp_".len() + 64, "no signed part");
    (
        access,
        token["refresh_token"]
            .as_str()
            .expect("a refresh token")
            .to_string(),
    )
}

/// The whole flow, through `send`.
fn agent_calls_tools(send: Send<'_>) {
    // Without a token, the endpoint says where to start.
    let bare = send(
        "POST",
        "/mcp",
        &[("content-type", "application/json")],
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
    );
    assert_eq!(bare.status, 401, "{}", bare.text());
    let challenge = bare.header("www-authenticate").join(",");
    assert_eq!(
        challenge,
        format!(
            "Bearer resource_metadata=\"{SITE}/.well-known/oauth-protected-resource/mcp\", scope=\"todos:read todos:write\""
        )
    );
    let metadata = send("GET", "/.well-known/oauth-protected-resource/mcp", &[], "");
    assert_eq!(metadata.status, 200, "{}", metadata.text());
    let metadata = metadata.json();
    assert_eq!(metadata["resource"], endpoint());
    assert_eq!(metadata["authorization_servers"], json!([SITE]));
    assert_eq!(
        metadata["scopes_supported"],
        json!(["todos:read", "todos:write"])
    );
    assert_eq!(metadata["bearer_methods_supported"], json!(["header"]));
    let discovered = send("GET", "/.well-known/oauth-authorization-server", &[], "");
    assert_eq!(
        discovered.json()["registration_endpoint"],
        format!("{SITE}/oauth/register")
    );

    // It registers itself: a public client, named as it asks.
    let json_headers = [("content-type", "application/json")];
    let registered = send(
        "POST",
        "/oauth/register",
        &json_headers,
        &json!({
            "client_name": "Todo desktop",
            "redirect_uris": [CALLBACK],
            "grant_types": ["authorization_code", "refresh_token"],
            "token_endpoint_auth_method": "none",
            "logo_uri": "https://agent.example/logo.png",
        })
        .to_string(),
    );
    assert_eq!(registered.status, 201, "{}", registered.text());
    assert_eq!(registered.header("cache-control"), ["no-store"]);
    let registered = registered.json();
    assert_eq!(registered["client_name"], "Todo desktop");
    assert_eq!(registered["token_endpoint_auth_method"], "none");
    assert!(registered.get("client_secret").is_none(), "{registered}");
    let client_id = registered["client_id"]
        .as_str()
        .expect("a client id")
        .to_string();
    // Without a name, by its redirect URI's host.
    let unnamed = send(
        "POST",
        "/oauth/register",
        &json_headers,
        &json!({ "redirect_uris": ["https://agent.example/back"] }).to_string(),
    );
    assert_eq!(unnamed.status, 201, "{}", unnamed.text());
    assert_eq!(unnamed.json()["client_name"], "agent.example");
    for (metadata, error) in [
        (
            json!({ "redirect_uris": ["http://agent.example/back"] }),
            "invalid_redirect_uri",
        ),
        (json!({ "redirect_uris": [] }), "invalid_redirect_uri"),
        (json!({}), "invalid_redirect_uri"),
        (
            json!({ "redirect_uris": [CALLBACK], "token_endpoint_auth_method": "client_secret_basic" }),
            "invalid_client_metadata",
        ),
        (
            json!({ "redirect_uris": [CALLBACK], "grant_types": ["client_credentials"] }),
            "invalid_client_metadata",
        ),
        (json!([CALLBACK]), "invalid_client_metadata"),
    ] {
        let refused = send(
            "POST",
            "/oauth/register",
            &json_headers,
            &metadata.to_string(),
        );
        assert_eq!(refused.status, 400, "{metadata}: {}", refused.text());
        assert_eq!(refused.json()["error"], error, "{metadata}");
    }

    // A token for anything else is refused while asking.
    let ann = browser(None);
    let other = form(&[
        ("response_type", "code"),
        ("client_id", &client_id),
        ("redirect_uri", CALLBACK),
        ("scope", "todos:read"),
        ("state", "s"),
        (
            "code_challenge",
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
        ),
        ("code_challenge_method", "S256"),
        ("resource", "https://elsewhere.example/mcp"),
    ]);
    let refused = send(
        "GET",
        &format!("/oauth/authorize?{other}"),
        &borrowed(&ann),
        "",
    );
    assert_eq!(refused.status, 303, "{}", refused.text());
    let location = refused.header("location").join(",");
    assert!(location.contains("error=invalid_target"), "{location}");

    // Ann lets it manage her todos.
    let (token, refresh_token) = signed_in(send, &client_id, "todos:read todos:write");
    let ann_routes = send(
        "GET",
        "/todos",
        &[("authorization", &format!("Bearer {token}"))],
        "",
    );
    assert_eq!(ann_routes.status, 401, "the routes refuse it");

    // A legacy client starts with `initialize`, sessions or none.
    let started = legacy(
        send,
        &token,
        None,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "agent", "version": "1" },
            },
        }),
    );
    assert_eq!(started.status, 200, "{}", started.text());
    assert!(started.header("mcp-session-id").is_empty());
    let started = started.json();
    assert_eq!(started["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(started["result"]["capabilities"], json!({ "tools": {} }));
    assert_eq!(
        started["result"]["instructions"],
        "Todos an agent can manage for the person who signed it in."
    );
    let note = legacy(
        send,
        &token,
        Some("2025-06-18"),
        &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    );
    assert_eq!(note.status, 202, "{}", note.text());
    assert!(note.body.is_empty());
    let listed = legacy(
        send,
        &token,
        Some("2025-06-18"),
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    );
    assert_eq!(listed.status, 200, "{}", listed.text());
    let tools = listed.json()["result"]["tools"].clone();
    let names: Vec<&str> = tools
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert_eq!(names, ["add_todo", "edit_todo", "todos_page"]);
    let add = &tools[0];
    assert!(
        add["description"]
            .as_str()
            .is_some_and(|text| text.contains("`due_date_in_past`")),
        "{add}"
    );
    assert_eq!(add["inputSchema"]["type"], "object");
    assert_eq!(add["inputSchema"]["required"], json!(["input"]));
    assert_eq!(add["inputSchema"]["additionalProperties"], false);
    assert!(
        add["inputSchema"]["properties"].get("caller").is_none(),
        "the caller is the person signed in: {add}"
    );
    assert!(add.get("outputSchema").is_none());
    assert_eq!(tools[2]["annotations"]["readOnlyHint"], true);

    // A modern client finds the revisions and calls.
    let found = modern(send, &token, 3, "server/discover", json!({}));
    assert_eq!(found.status, 200, "{}", found.text());
    let found = found.json();
    assert_eq!(found["result"]["resultType"], "complete");
    assert_eq!(
        found["result"]["supportedVersions"],
        json!([MODERN, "2025-11-25", "2025-06-18", "2025-03-26"])
    );
    let added = called(
        send,
        &token,
        "add_todo",
        json!({ "input": { "title": "Buy milk" } }),
    );
    assert_eq!(added["isError"], false, "{added}");
    assert_eq!(added["resultType"], "complete");
    let todo = added["structuredContent"].clone();
    assert_eq!(todo["title"], "Buy milk");
    let todo_id = todo["id"].as_str().expect("an id").to_string();
    let edited = called(
        send,
        &token,
        "edit_todo",
        json!({ "todo_id": todo_id, "input": { "status": "done" } }),
    );
    assert_eq!(edited["isError"], false, "{edited}");
    assert_eq!(edited["structuredContent"]["status"], "done");
    let page = called(send, &token, "todos_page", json!({ "input": {} }));
    assert_eq!(page["isError"], false, "{page}");
    assert_eq!(
        page["structuredContent"]["items"][0]["id"],
        todo_id.as_str()
    );

    // Failures are results, as a route's envelope.
    let past = called(
        send,
        &token,
        "add_todo",
        json!({ "input": { "title": "Late", "due_at": "2000-01-01T00:00:00Z" } }),
    );
    assert_eq!(failure(&past)["error"]["code"], "due_date_in_past");
    let missing = called(
        send,
        &token,
        "edit_todo",
        json!({ "todo_id": "00000000-0000-4000-8000-00000000dead", "input": {} }),
    );
    assert_eq!(failure(&missing)["error"]["code"], "todo_not_found");
    let invalid = called(
        send,
        &token,
        "add_todo",
        json!({ "input": { "title": "" } }),
    );
    assert_eq!(failure(&invalid)["error"]["code"], "invalid_input");
    let unknown = modern(
        send,
        &token,
        8,
        "tools/call",
        json!({ "name": "delete_todo", "arguments": {} }),
    );
    assert_eq!(
        unknown.json()["error"]["code"],
        -32602,
        "{}",
        unknown.text()
    );

    // The headers say what the body does.
    let params = json!({
        "name": "todos_page",
        "arguments": { "input": {} },
        "_meta": { "io.modelcontextprotocol/protocolVersion": MODERN },
    });
    let bearer = format!("Bearer {token}");
    let mismatched = send(
        "POST",
        "/mcp",
        &[
            ("authorization", bearer.as_str()),
            ("content-type", "application/json"),
            ("mcp-protocol-version", MODERN),
            ("mcp-method", "tools/call"),
            ("mcp-name", "add_todo"),
        ],
        &json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": params }).to_string(),
    );
    assert_eq!(mismatched.status, 400, "{}", mismatched.text());
    assert_eq!(mismatched.json()["error"]["code"], -32020);
    let unsupported = send(
        "POST",
        "/mcp",
        &[
            ("authorization", bearer.as_str()),
            ("content-type", "application/json"),
            ("mcp-protocol-version", "1900-01-01"),
        ],
        &json!({ "jsonrpc": "2.0", "id": 10, "method": "tools/list" }).to_string(),
    );
    assert_eq!(unsupported.status, 400, "{}", unsupported.text());
    let unsupported = unsupported.json();
    assert_eq!(unsupported["error"]["code"], -32022);
    assert_eq!(unsupported["error"]["data"]["requested"], "1900-01-01");
    let elsewhere = send(
        "POST",
        "/mcp",
        &[
            ("authorization", bearer.as_str()),
            ("content-type", "application/json"),
            ("origin", "https://evil.example"),
        ],
        r#"{"jsonrpc":"2.0","id":11,"method":"tools/list"}"#,
    );
    assert_eq!(elsewhere.status, 403, "{}", elsewhere.text());
    let streamed = send("GET", "/mcp", &[("authorization", bearer.as_str())], "");
    assert_eq!(streamed.status, 405, "{}", streamed.text());

    // A token for `todos:read` lists her todos and adds none.
    let (reader, _) = signed_in(send, &client_id, "todos:read");
    let listed = called(send, &reader, "todos_page", json!({ "input": {} }));
    assert_eq!(listed["isError"], false, "{listed}");
    let refused = called(
        send,
        &reader,
        "add_todo",
        json!({ "input": { "title": "No" } }),
    );
    assert_eq!(failure(&refused)["error"]["code"], "not_permitted");

    // A token for the routes is refused by the endpoint.
    let resource_less =
        super::oauth_provider::approved_for(send, &client_id, "todos:read", None, None);
    let route_token = send(
        "POST",
        "/oauth/token",
        &[("content-type", "application/x-www-form-urlencoded")],
        &form(&[
            ("grant_type", "authorization_code"),
            ("code", &resource_less.0),
            ("redirect_uri", CALLBACK),
            ("client_id", &client_id),
            ("code_verifier", &resource_less.1),
        ]),
    )
    .json()["access_token"]
        .as_str()
        .expect("a token")
        .to_string();
    assert!(route_token.starts_with("jadpo_oauth_"), "{route_token}");
    let refused = modern(send, &route_token, 12, "tools/list", json!({}));
    assert_eq!(refused.status, 401, "{}", refused.text());
    assert!(
        refused
            .header("www-authenticate")
            .join(",")
            .contains("error=\"invalid_token\"")
    );

    // A refresh gives the next token for the endpoint; revoking ends it.
    let next = refresh(send, &client_id, &refresh_token, None);
    assert_eq!(next.status, 200, "{}", next.text());
    let next = next.json()["access_token"]
        .as_str()
        .expect("a token")
        .to_string();
    assert!(next.starts_with("jadpo_mcp_"), "{next}");
    let listed = called(send, &next, "todos_page", json!({ "input": {} }));
    assert_eq!(listed["isError"], false, "{listed}");
    let revoked = revoke(send, &client_id, &next);
    assert_eq!(revoked.status, 200, "{}", revoked.text());
    let ended = modern(send, &next, 13, "tools/list", json!({}));
    assert_eq!(ended.status, 401, "{}", ended.text());
}

#[test]
fn an_agent_calls_golden_todo_tools_on_the_interpreter() {
    if !jadpo_test::live() {
        return;
    }
    let root = project_with("mcp-interpreted", &TOOLS);
    let loaded = jadpo_db::load(&root);
    let prepared = Prepared::load(&loaded.db, loaded.project).expect("checks");
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server
        .create_database("mcp_tools_interpreted")
        .expect("a database");
    super::deployable::apply(&url, &super::deployable::migrations(&root));
    seed(&url);
    let store = jadpo_host_native::postgres(&url).expect("a store");
    let host = NativeHost::new().with_store("main", store);
    let mut variables: BTreeMap<String, String> = settings()
        .into_iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    variables.insert("DATABASE_URL".to_string(), super::deployable::as_url(&url));
    let config = prepared
        .config(
            &variables,
            jadpo_runtime::config::Mode::Environment,
            &|bytes| host.random(bytes),
        )
        .expect("config");
    let program = Program::new(prepared).with_config(&config);
    let app = program.app();
    let runtime = Runtime::new().expect("a runtime");
    let worker = Worker::default();
    let send = |method: &str, target: &str, headers: &[(&str, &str)], body: &str| -> Got {
        let (path, query) = match target.split_once('?') {
            Some((path, query)) => (path, Some(query.to_string())),
            None => (target, None),
        };
        let mut sent: Vec<(String, String)> = headers
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
        sent.push(("host".to_string(), "item.example.test".to_string()));
        let response = runtime.block_on(serve_request(
            &app,
            &program,
            &host,
            &worker,
            &Request {
                method: method.into(),
                path: path.into(),
                query,
                headers: sent,
                body: body.as_bytes().to_vec(),
                ..Request::default()
            },
        ));
        Got {
            status: response.status,
            headers: response
                .headers
                .into_iter()
                .map(|(name, value)| (name.to_ascii_lowercase(), value))
                .collect(),
            body: response.body,
        }
    };
    agent_calls_tools(&send);
}

#[cfg(unix)]
#[test]
fn an_agent_calls_golden_todo_tools_built_as_a_deployable() {
    if !jadpo_test::live() {
        return;
    }
    let root = project_with("mcp-compiled", &TOOLS);
    let output = jadpo_cli::run(
        &["build".to_string(), "--json".to_string()],
        &super::deployable::at(&root, &super::deployable::shared_cache()),
    );
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let connection = server
        .create_database("mcp_tools_compiled")
        .expect("a database");
    super::deployable::apply(&connection, &super::deployable::migrations(&root));
    let url = super::deployable::as_url(&connection);
    seed(&url);
    let mut variables = settings();
    variables.extend([
        ("DATABASE_URL", url.as_str()),
        ("HOST", "127.0.0.1"),
        ("PORT", "0"),
    ]);
    let binary = root.join("build/target/app/app");
    let (mut child, lines) = super::deployable::start(&binary, &variables);
    let started = super::deployable::next(&lines, 60);
    assert_eq!(started["event"], "runtime.started", "{started}");
    let address = started["address"]
        .as_str()
        .expect("its address")
        .to_string();
    let send = |method: &str, target: &str, headers: &[(&str, &str)], body: &str| -> Got {
        over_http(&address, method, target, headers, body)
    };
    agent_calls_tools(&send);
    let stopped = std::process::Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(super::deployable::ended(&mut child, 30), Some(0));
    // Each call is recorded, naming the client; no credential reached the
    // log, nor an argument.
    let mut recorded = Vec::new();
    while let Ok(line) = lines.try_recv() {
        let text = line.to_string();
        for secret in [
            SESSION,
            CSRF,
            SESSION_KEY,
            FIELD_KEY,
            "jadpo_oauth_",
            "jadpo_refresh_",
            "jadpo_mcp_",
            "Buy milk",
        ] {
            assert!(!text.contains(secret), "{text}");
        }
        if line["event"] == "mcp.tool_called" {
            recorded.push(line);
        }
    }
    let first = recorded.first().expect("a tool call recorded");
    assert_eq!(first["tool"], "add_todo", "{first}");
    assert_eq!(first["outcome"], "ok", "{first}");
    assert_eq!(first["api"], "main", "{first}");
    assert_eq!(first["kept"], "long", "{first}");
    assert!(first["client_id"].is_string(), "{first}");
    assert!(
        recorded
            .iter()
            .any(|line| line["outcome"] == "due_date_in_past"),
        "{recorded:?}"
    );
}
