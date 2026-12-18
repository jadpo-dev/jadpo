//! Clients named by a metadata document (area 8, "Clients named by a
//! metadata document"; MCP's 2026-07-28 revision), end to end over real
//! PostgreSQL: the golden todo serving tools, as `mcp_tools.rs` builds it.
//!
//! An agent gives the address of its document as its `client_id`; the app
//! reads it once, through the native host's outbound guard, Ann approves
//! it on a consent page naming it and its host, and it calls her tools
//! and refreshes its token, the ID token's audience its address. A
//! document that doesn't name its own address exactly, redirects, is too
//! large or too slow, or one at an address that isn't public, is refused
//! with no redirect; one read again that no longer describes the client
//! ends it and its tokens. A native deployable `jadpo build` compiles
//! does the same for a client whose document it holds, refuses documents
//! at loopback addresses without connecting, and counts each read against
//! the asking address as a registration.
//!
//! The documents are served over plain HTTP by a server on this machine,
//! which the interpreter's host reaches in `agent.example`'s place
//! (`Outward::reaching`, never built outside a test); a deployable reaches
//! public addresses only, so the client it signs in is one whose document
//! it read already.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jadpo_host_native::fetch::Outward;
use jadpo_host_native::{NativeHost, Runtime};
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::Host;
use jadpo_runtime::http::{Request, Worker, serve_request};
use serde_json::{Value, json};

use super::mcp_tools::{TOOLS, called, endpoint};
use super::oauth_provider::{
    CALLBACK, FIELD_KEY, Got, SESSION, SESSION_KEY, SITE, Send, approved_as, form, over_http,
    project_with, refresh, seed, settings,
};

/// The host the agent's documents are at.
const AGENT: &str = "agent.example";

/// The agent's document's address, its `client_id`.
const ADDRESS: &str = "https://agent.example/client.json";

/// A document that is changed once the test says so.
const CHANGING: &str = "https://agent.example/changing.json";

/// What the consent page names the agent: its name and its host.
const NAMED: &str = "Todo desktop (agent.example)";

/// What the documents' server was asked: each request's path and
/// headers, and how many connections it took.
#[derive(Default)]
struct Asked {
    requests: Mutex<Vec<(String, BTreeMap<String, String>)>>,
    connections: AtomicUsize,
    /// Whether `/changing.json` now names another address.
    changed: AtomicBool,
}

impl Asked {
    fn paths(&self, path: &str) -> usize {
        self.requests
            .lock()
            .expect("not poisoned")
            .iter()
            .filter(|(asked, _)| asked == path)
            .count()
    }
}

/// A document describing the client at `address`.
fn document(address: &str) -> String {
    json!({
        "client_id": address,
        "client_name": "Todo desktop",
        "client_uri": "https://agent.example",
        "redirect_uris": [CALLBACK],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    })
    .to_string()
}

/// The documents' server, on a port of this machine, each connection on
/// a thread of its own.
fn documents() -> (SocketAddr, Arc<Asked>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let at = listener.local_addr().expect("its address");
    let asked = Arc::new(Asked::default());
    let shared = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            shared.connections.fetch_add(1, Ordering::SeqCst);
            let asked = shared.clone();
            std::thread::spawn(move || answer(stream, &asked));
        }
    });
    (at, asked)
}

/// One request's answer, as its path says.
fn answer(stream: TcpStream, asked: &Asked) {
    let mut reader = BufReader::new(stream.try_clone().expect("a stream"));
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let path = line.split(' ').nth(1).unwrap_or_default().to_string();
    let mut headers = BTreeMap::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.trim().split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    asked
        .requests
        .lock()
        .expect("not poisoned")
        .push((path.clone(), headers));
    let at = |name: &str| format!("https://{AGENT}{name}");
    let (status, extra, body) = match path.as_str() {
        "/client.json" => (
            "200 OK",
            "Cache-Control: public, max-age=3600\r\n".to_string(),
            document(ADDRESS),
        ),
        "/changing.json" if asked.changed.load(Ordering::SeqCst) => {
            ("200 OK", String::new(), document(&at("/elsewhere.json")))
        }
        "/changing.json" => ("200 OK", String::new(), document(CHANGING)),
        // Names another address than its own.
        "/other.json" => ("200 OK", String::new(), document(ADDRESS)),
        "/moved.json" => (
            "302 Found",
            format!("Location: {ADDRESS}\r\n"),
            String::new(),
        ),
        "/large.json" => {
            let mut large: Value =
                serde_json::from_str(&document(&at("/large.json"))).expect("a document");
            large["padding"] = Value::from("x".repeat(6 * 1024));
            ("200 OK", String::new(), large.to_string())
        }
        "/slow.json" => {
            std::thread::sleep(Duration::from_secs(5));
            ("200 OK", String::new(), document(&at("/slow.json")))
        }
        _ => ("404 Not Found", String::new(), String::new()),
    };
    let mut stream = stream;
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{body}",
        body.len()
    );
}

/// An authorization request for `client_id`, from Ann's browser.
fn authorize(send: Send<'_>, client_id: &str, redirect_uri: &str) -> Got {
    let asked = form(&[
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", redirect_uri),
        ("scope", "todos:read"),
        ("state", "s"),
        (
            "code_challenge",
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
        ),
        ("code_challenge_method", "S256"),
    ]);
    send(
        "GET",
        &format!("/oauth/authorize?{asked}"),
        &[("cookie", &format!("todo_session={SESSION}"))],
        "",
    )
}

/// An authorization request refused where it was made: `400`, the browser
/// sent nowhere.
fn refused_here(send: Send<'_>, client_id: &str) {
    let refused = authorize(send, client_id, CALLBACK);
    assert_eq!(refused.status, 400, "{client_id}: {}", refused.text());
    assert!(refused.header("location").is_empty(), "{client_id}");
}

/// A sign-in for the endpoint, as the client named by `address`: the
/// access token, the refresh token, and the ID token's claims.
fn signed_in(send: Send<'_>, address: &str) -> (String, String, Value) {
    let resource = endpoint();
    let (code, verifier) = approved_as(
        send,
        address,
        "openid todos:read todos:write",
        None,
        Some(&resource),
        NAMED,
    );
    let token = send(
        "POST",
        "/oauth/token",
        &[("content-type", "application/x-www-form-urlencoded")],
        &form(&[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", CALLBACK),
            ("client_id", address),
            ("code_verifier", &verifier),
            ("resource", &resource),
        ]),
    );
    assert_eq!(token.status, 200, "{}", token.text());
    assert_eq!(token.header("cache-control"), ["no-store"]);
    let token = token.json();
    let access = token["access_token"].as_str().expect("a token").to_string();
    assert!(access.starts_with("jadpo_mcp_"), "{access}");
    let id_token = token["id_token"].as_str().expect("an ID token");
    let claims = id_token.split('.').nth(1).expect("its claims");
    let claims: Value =
        serde_json::from_slice(&jadpo_value::encoding::from_base64url(claims).expect("base64url"))
            .expect("JSON");
    (
        access,
        token["refresh_token"]
            .as_str()
            .expect("a refresh token")
            .to_string(),
        claims,
    )
}

/// The agent named by its document signs in and calls Ann's tools; what
/// the token endpoint refuses of it.
fn named_by_its_document(send: Send<'_>) {
    for path in [
        "/.well-known/oauth-authorization-server",
        "/.well-known/openid-configuration",
    ] {
        let discovered = send("GET", path, &[], "");
        assert_eq!(discovered.status, 200, "{}", discovered.text());
        assert_eq!(
            discovered.json()["client_id_metadata_document_supported"],
            true
        );
    }
    let (access, refresh_token, claims) = signed_in(send, ADDRESS);
    assert_eq!(claims["aud"], ADDRESS, "{claims}");
    let added = called(
        send,
        &access,
        "add_todo",
        json!({ "input": { "title": "Buy milk" } }),
    );
    assert_eq!(added["isError"], false, "{added}");
    let page = called(send, &access, "todos_page", json!({ "input": {} }));
    assert_eq!(page["structuredContent"]["items"][0]["title"], "Buy milk");
    let next = refresh(send, ADDRESS, &refresh_token, None);
    assert_eq!(next.status, 200, "{}", next.text());
    // A second sign-in reads what is kept.
    let (again, _, _) = signed_in(send, ADDRESS);
    let listed = called(send, &again, "todos_page", json!({ "input": {} }));
    assert_eq!(listed["isError"], false, "{listed}");

    // It is a public client: a secret is refused, as is an address no
    // client asked with, which the token endpoint never reads.
    let (code, verifier) = approved_as(send, ADDRESS, "todos:read", None, None, NAMED);
    for (client_id, secret) in [
        (ADDRESS, Some("a-secret-it-gave-itself")),
        ("https://agent.example/unknown.json", None),
    ] {
        let mut sent = vec![
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", CALLBACK),
            ("client_id", client_id),
            ("code_verifier", verifier.as_str()),
        ];
        if let Some(secret) = secret {
            sent.push(("client_secret", secret));
        }
        let refused = send(
            "POST",
            "/oauth/token",
            &[("content-type", "application/x-www-form-urlencoded")],
            &form(&sent),
        );
        assert_eq!(refused.status, 401, "{client_id}: {}", refused.text());
        assert_eq!(refused.json()["error"], "invalid_client");
    }
    // A redirect URI the document doesn't list sends the browser nowhere.
    let unlisted = authorize(send, ADDRESS, "http://127.0.0.1:9999/elsewhere");
    assert_eq!(unlisted.status, 400, "{}", unlisted.text());
    assert!(unlisted.header("location").is_empty());
}

/// Addresses that aren't a document's, or are the app's own, are refused
/// before anything is read.
fn not_documents(send: Send<'_>) {
    let own = format!("{SITE}/client.json");
    for client_id in [
        "http://agent.example/client.json",
        "https://agent.example",
        "https://agent.example/",
        "https://agent.example/a/../client.json",
        "https://agent.example/client.json?v=1",
        "https://agent.example/client.json#x",
        "https://ann@agent.example/client.json",
        own.as_str(),
    ] {
        refused_here(send, client_id);
    }
}

/// The app with its host on `host`, run by the interpreter.
fn interpreted(name: &str, host: NativeHost) -> (Program, NativeHost, String) {
    let root = project_with(name, &TOOLS);
    let loaded = jadpo_db::load(&root);
    let prepared = Prepared::load(&loaded.db, loaded.project).expect("checks");
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server.create_database(name).expect("a database");
    super::deployable::apply(&url, &super::deployable::migrations(&root));
    seed(&url);
    let store = jadpo_host_native::postgres(&url).expect("a store");
    let host = host.with_store("main", store);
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
    (Program::new(prepared).with_config(&config), host, url)
}

#[test]
fn an_agent_named_by_its_document_signs_in_on_the_interpreter() {
    if !jadpo_test::live() {
        return;
    }
    let (at, asked) = documents();
    let (program, host, url) = interpreted(
        "client_metadata_interpreted",
        NativeHost::new().with_outbound(Outward::reaching(AGENT, at)),
    );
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
    named_by_its_document(&send);
    // Read once, kept for the hour its headers allow; asked for JSON with
    // nothing of Ann's.
    assert_eq!(asked.paths("/client.json"), 1);
    {
        let requests = asked.requests.lock().expect("not poisoned");
        let (_, headers) = &requests[0];
        assert_eq!(
            headers.get("accept").map(String::as_str),
            Some("application/json")
        );
        assert_eq!(headers.get("host").map(String::as_str), Some(AGENT));
        for kept in ["cookie", "authorization", "x-jadpo-csrf", "origin"] {
            assert!(!headers.contains_key(kept), "{kept}: {headers:?}");
        }
    }
    let kept = super::deployable::rows(
        &url,
        &format!(
            "SELECT \"name\", \"redirect_uris\", (\"secret_verifier\" IS NULL)::text, (\"fresh_until\" > now() + interval '50 minutes')::text FROM \"jadpo_oauth_clients\" WHERE \"metadata_address\" = '{ADDRESS}'"
        ),
    );
    assert_eq!(kept, [[NAMED, CALLBACK, "true", "true"]]);
    // It is found by its address alone, never by the id it is kept under.
    let id = super::deployable::rows(
        &url,
        &format!(
            "SELECT \"id\"::text FROM \"jadpo_oauth_clients\" WHERE \"metadata_address\" = '{ADDRESS}'"
        ),
    );
    refused_here(&send, &id[0][0]);

    // What isn't a document's address is refused unread.
    let before = asked.connections.load(Ordering::SeqCst);
    not_documents(&send);
    // A document naming another address, a redirect, one too large or
    // too slow, and one at an address that isn't public, are refused.
    for client_id in [
        "https://agent.example/other.json",
        "https://agent.example/moved.json",
        "https://agent.example/large.json",
        "https://agent.example/slow.json",
    ] {
        refused_here(&send, client_id);
    }
    assert_eq!(asked.paths("/moved.json"), 1);
    assert_eq!(asked.paths("/client.json"), 1, "a redirect isn't followed");
    let read = asked.connections.load(Ordering::SeqCst);
    assert_eq!(read - before, 4, "one read each, none for the rest");
    for client_id in [
        format!("https://127.0.0.1:{}/client.json", at.port()),
        format!("https://localhost:{}/client.json", at.port()),
    ] {
        refused_here(&send, &client_id);
    }
    assert_eq!(asked.connections.load(Ordering::SeqCst), read);
    assert_eq!(
        super::deployable::count(
            &url,
            "\"jadpo_oauth_clients\" WHERE \"metadata_address\" IS NOT NULL"
        ),
        1,
        "nothing refused is kept"
    );

    // A document read again that no longer names its own address ends the
    // client and its tokens.
    let (_, refresh_token, _) = signed_in(&send, CHANGING);
    super::deployable::rows(
        &url,
        &format!(
            "UPDATE \"jadpo_oauth_clients\" SET \"fresh_until\" = now() - interval '1 second' WHERE \"metadata_address\" = '{CHANGING}' RETURNING 1"
        ),
    );
    asked.changed.store(true, Ordering::SeqCst);
    refused_here(&send, CHANGING);
    assert_eq!(asked.paths("/changing.json"), 2);
    let ended = refresh(&send, CHANGING, &refresh_token, None);
    assert_eq!(ended.status, 401, "{}", ended.text());
    assert_eq!(ended.json()["error"], "invalid_client");
    assert_eq!(
        super::deployable::count(
            &url,
            &format!("\"jadpo_oauth_clients\" WHERE \"metadata_address\" = '{CHANGING}'")
        ),
        0
    );
}

#[cfg(unix)]
#[test]
fn an_agent_named_by_its_document_signs_in_to_a_deployable() {
    if !jadpo_test::live() {
        return;
    }
    let root = project_with("client-metadata-compiled", &TOOLS);
    let output = jadpo_cli::run(
        &["build".to_string(), "--json".to_string()],
        &super::deployable::at(&root, &super::deployable::shared_cache()),
    );
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let connection = server
        .create_database("client_metadata_compiled")
        .expect("a database");
    super::deployable::apply(&connection, &super::deployable::migrations(&root));
    let url = super::deployable::as_url(&connection);
    seed(&url);
    // The agent's document, read and kept an hour ago: a deployable
    // reaches public addresses only, which a test has none of.
    super::deployable::rows(
        &url,
        &format!(
            "INSERT INTO \"jadpo_oauth_clients\" (\"id\", \"name\", \"redirect_uris\", \"registered_at\", \"metadata_address\", \"fresh_until\") VALUES ('00000000-0000-4000-8000-00000000d0c5', '{NAMED}', '{CALLBACK}', now() - interval '1 hour', '{ADDRESS}', now() + interval '1 hour') RETURNING 1"
        ),
    );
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
    named_by_its_document(&send);
    not_documents(&send);

    // Documents at this machine's addresses are refused without a
    // connection, each read counted against the asking address as a
    // registration is: ten a minute.
    let (at, asked) = documents();
    let mut statuses = Vec::new();
    for host in ["127.0.0.1", "localhost", "[::1]"] {
        let refused = authorize(
            &send,
            &format!("https://{host}:{}/client.json", at.port()),
            CALLBACK,
        );
        assert!(refused.header("location").is_empty(), "{host}");
        statuses.push(refused.status);
    }
    assert_eq!(statuses, [400, 400, 400]);
    for n in 0..20 {
        let refused = authorize(
            &send,
            &format!("https://127.0.0.1:{}/client-{n}.json", at.port()),
            CALLBACK,
        );
        statuses.push(refused.status);
    }
    assert!(statuses.contains(&429), "{statuses:?}");
    assert!(statuses.iter().all(|status| [400, 429].contains(status)));
    assert_eq!(asked.connections.load(Ordering::SeqCst), 0);

    let stopped = std::process::Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(super::deployable::ended(&mut child, 30), Some(0));
    while let Ok(line) = lines.try_recv() {
        let text = line.to_string();
        for secret in [
            SESSION,
            SESSION_KEY,
            FIELD_KEY,
            "jadpo_oauth_",
            "jadpo_refresh_",
            "jadpo_mcp_",
        ] {
            assert!(!text.contains(secret), "{text}");
        }
    }
}
