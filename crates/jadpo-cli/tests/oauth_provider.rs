//! Acting as an OAuth provider (area 8, "Acting as an OAuth provider";
//! area 9, "Scopes"), end to end over real PostgreSQL: the golden todo,
//! copied with `oauth_provider:` added beside its own files, a consent
//! page's routes calling `oauth.request` and `oauth.approve`, a route
//! registering clients, and its todos narrowed by `todos:read` and
//! `todos:write`.
//!
//! A test client, a public one on the person's own machine, registers,
//! sends Ann's browser through the authorize endpoint with an S256
//! challenge, the consent routes approve the request in that browser, and
//! the client exchanges the code with its verifier, as RFC 6749 and RFC
//! 7636 say a client does. Its ID token verifies against the key set the
//! discovery document names; its access token lists and adds Ann's todos.
//! A second token, asked for `todos:read` alone, lists them and is refused
//! adding one. A code works once, only with its verifier, and only in the
//! browser that asked. A refresh token gives the next access token with
//! the same scopes, or fewer asked for, and a new refresh token; used a
//! second time it ends every token of its approval. The revocation
//! endpoint ends an access token, or a refresh token with its approval,
//! and either is refused after.
//!
//! A confidential client Ann ties to one of her services gets, with the
//! `client_credentials` grant, a token that acts as that service (area 8,
//! "Client credentials"): it files and lists the service's reports with
//! both scopes, only lists them with `todos:read`, and is refused once its
//! client is revoked or its service deleted. A public client is refused
//! the grant. All of it runs on the interpreter, and on a native
//! deployable `jadpo build` compiles, over HTTP, and on the interpreter
//! again with the user and the provider's tables on workerd's local D1.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use jadpo_host_native::{NativeHost, Runtime};
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::Host;
use jadpo_runtime::http::{Request, Worker, serve_request};
use jadpo_value::encoding::to_base64url;
use serde_json::Value;

pub(super) const ANN: &str = "00000000-0000-4000-8000-0000000000a1";
/// Two of Ann's services, each a client is tied to.
const ROBOT: &str = "00000000-0000-4000-8000-0000000000b1";
const SPARE: &str = "00000000-0000-4000-8000-0000000000b2";
pub(super) const SITE: &str = "https://item.example.test";
pub(super) const CALLBACK: &str = "http://127.0.0.1:8765/callback";
pub(super) const SESSION_KEY: &str = "a-session-signing-key-of-forty-characters";
pub(super) const FIELD_KEY: &str = "gIGCg4SFhoeIiYqLjI2Oj5CRkpOUlZaXmJmam5ydnp8";
/// Ann's browser session's token and CSRF token, as her cookies hold them.
pub(super) const SESSION: &str = "5e55105e55105e55105e55105e55105e55105e55105e55105e55105e55105e55";
pub(super) const CSRF: &str = "c5f0c5f0c5f0c5f0c5f0c5f0c5f0c5f0c5f0c5f0c5f0c5f0c5f0c5f0c5f0c5f0";

/// What the copy adds to the golden todo, beside its own files.
const ADDED: [(&str, &str); 25] = [
    (
        "policy.jadpo",
        "use todo\n\npolicy {\n    actions: {\n        todo.add_client: [Access.authenticated]\n        todo.add_service_client: [Access.authenticated]\n        todo.remove_client: [Access.authenticated]\n    }\n}\n",
    ),
    // A service's reports, and the clients that act as a service (area
    // 8, "Client credentials").
    (
        "domains/todo/types/report_text.jadpo",
        "/// What a report says.\ntype ReportText = Text {\n    min_length: 1\n    max_length: 200\n}\n",
    ),
    (
        "domains/todo/entities/report.jadpo",
        "use todo/entities { Service }\nuse todo/types { ReportText }\n\n/// A report a service files.\nentity Report {\n    id: Uuid\n    service_id: Service.id {\n        on_delete: OnDelete.cascade\n    }\n    text: ReportText\n\n    policy: {\n        create: [service_id]\n        read: [service_id]\n        scopes: {\n            create: OAuthScope.todos_write\n            read: OAuthScope.todos_read\n        }\n    }\n}\n",
    ),
    (
        "domains/todo/types/new_report.jadpo",
        "use todo/types { ReportText }\n\n/// A report to file.\ntype NewReport = Input {\n    text: ReportText\n}\n",
    ),
    (
        "domains/todo/types/report_view.jadpo",
        "use todo/entities { Report }\n\n/// A filed report.\ntype ReportView = Output {\n    pick: [Report.id, Report.text]\n}\n",
    ),
    (
        "domains/todo/actions/file_report.jadpo",
        "use todo/entities { Report }\nuse todo/types { NewReport, ReportView }\n\n/// Files a report as the service calling.\naction file_report(input: NewReport, service: Principal.service) -> ReportView {\n    var filed: Report = Report.create {\n        set: {\n            service_id: service.id\n            text: input.text\n        }\n    }\n    return ReportView {\n        id: filed.id\n        text: filed.text\n    }\n}\n",
    ),
    (
        "domains/todo/queries/service_reports.jadpo",
        "use todo/entities { Report }\nuse todo/types { ReportView }\n\n/// The reports the caller may read.\nquery service_reports() -> List<ReportView> {\n    from: Report\n    order: [Report.id asc]\n    limit: 100\n}\n",
    ),
    (
        "domains/todo/routes/reports.jadpo",
        "use todo/actions { file_report }\nuse todo/queries { service_reports }\nuse todo/types { NewReport, ReportView }\n\nroutes Reports {\n    prefix: /reports\n    POST / {\n        input: NewReport\n        output: ReportView\n        status: SuccessStatus.created\n        run: file_report(input, current_principal.service)\n    }\n    GET / {\n        output: List<ReportView>\n        run: service_reports()\n    }\n}\n",
    ),
    (
        "domains/todo/types/new_service_client.jadpo",
        "use todo/entities { Service }\n\n/// A server to let act as one of the member's services.\ntype NewServiceClient = Input {\n    name: Text\n    service_id: Service.id\n}\n",
    ),
    (
        "domains/todo/types/service_client_view.jadpo",
        "/// A registered server, and its secret, shown this once.\ntype ServiceClientView = Output {\n    client_id: Uuid\n    client_secret: ClientSecret?\n}\n",
    ),
    (
        "domains/todo/types/gone_client.jadpo",
        "/// A client to remove.\ntype GoneClient = Input {\n    client_id: Uuid\n}\n",
    ),
    (
        "domains/todo/actions/add_service_client.jadpo",
        "use todo/types { NewServiceClient, ServiceClientView }\n\n/// Registers a server that acts as one of the member's services.\naction add_service_client(input: NewServiceClient) -> ServiceClientView {\n    var registered: RegisteredClient = OAuthClient.register(input.name, [], confidential: true, service: input.service_id)\n    return ServiceClientView {\n        client_id: registered.client_id\n        client_secret: registered.client_secret\n    }\n}\n",
    ),
    (
        "domains/todo/actions/remove_client.jadpo",
        "use todo/types { GoneClient }\n\n/// Removes a client and ends its tokens.\naction remove_client(input: GoneClient) -> Unit {\n    OAuthClient.revoke(input.client_id)\n}\n",
    ),
    (
        "domains/todo/actions/remove_service.jadpo",
        "use todo/entities { Service, ServiceNotFound }\n\n/// Deletes one of the member's services for good.\naction remove_service(service_id: Service.id) fails ServiceNotFound -> Unit {\n    attempt Service.delete(service_id)\n}\n",
    ),
    (
        "domains/todo/routes/service_clients.jadpo",
        "use todo/actions { add_service_client, remove_client, remove_service }\nuse todo/entities { Service }\nuse todo/types { GoneClient, NewServiceClient, ServiceClientView }\n\nroutes ServiceClients {\n    prefix: /service-clients\n    POST / {\n        input: NewServiceClient\n        output: ServiceClientView\n        status: SuccessStatus.created\n        run: add_service_client(input)\n    }\n    POST /remove {\n        input: GoneClient\n        status: SuccessStatus.no_content\n        run: remove_client(input)\n    }\n    DELETE /services/{service_id: Service.id} {\n        status: SuccessStatus.no_content\n        run: remove_service(service_id)\n    }\n}\n",
    ),
    (
        "domains/todo/types/consent.jadpo",
        "/// A request for access the consent page shows.\ntype Consent = Input {\n    request_id: Uuid\n}\n",
    ),
    (
        "domains/todo/types/consent_view.jadpo",
        "/// Who is asking, and what for.\ntype ConsentView = Output {\n    client_name: Text\n    redirect_host: Text\n    scopes: List<Text>\n}\n",
    ),
    (
        "domains/todo/types/consent_redirect.jadpo",
        "/// Where the browser goes back to.\ntype ConsentRedirect = Output {\n    address: Url\n}\n",
    ),
    (
        "domains/todo/types/new_client.jadpo",
        "/// An app to register.\ntype NewClient = Input {\n    name: Text\n    redirect_uris: List<Url>\n}\n",
    ),
    (
        "domains/todo/types/client_view.jadpo",
        "/// A registered app's identifier.\ntype ClientView = Output {\n    client_id: Uuid\n}\n",
    ),
    (
        "domains/todo/actions/describe_consent.jadpo",
        "use todo/types { Consent, ConsentView }\n\n/// What the consent page shows.\naction describe_consent(input: Consent) -> ConsentView {\n    var asked: OAuthRequest = oauth.request(input.request_id)\n    return ConsentView {\n        client_name: asked.client_name\n        redirect_host: asked.redirect_host\n        scopes: list.map(asked.scopes, scope -> scope.description)\n    }\n}\n",
    ),
    (
        "domains/todo/actions/allow_consent.jadpo",
        "use todo/types { Consent, ConsentRedirect }\n\n/// Approves the request for the person signed in.\naction allow_consent(input: Consent, caller: Principal.user) -> ConsentRedirect {\n    var approved: OAuthRedirect = oauth.approve(input.request_id, caller)\n    return ConsentRedirect {\n        address: approved.address\n    }\n}\n",
    ),
    (
        "domains/todo/actions/add_client.jadpo",
        "use todo/types { ClientView, NewClient }\n\n/// Registers an app that runs on its person's own device.\naction add_client(input: NewClient) -> ClientView {\n    var registered: RegisteredClient = OAuthClient.register(input.name, input.redirect_uris, confidential: false)\n    return ClientView {\n        client_id: registered.client_id\n    }\n}\n",
    ),
    (
        "domains/todo/routes/consents.jadpo",
        "use todo/actions { allow_consent, describe_consent }\nuse todo/types { Consent, ConsentRedirect, ConsentView }\n\nroutes Consents {\n    prefix: /consents\n    POST /describe {\n        input: Consent\n        output: ConsentView\n        run: describe_consent(input)\n    }\n    POST /allow {\n        input: Consent\n        output: ConsentRedirect\n        run: allow_consent(input, current_principal.user)\n    }\n}\n",
    ),
    (
        "domains/todo/routes/clients.jadpo",
        "use todo/actions { add_client }\nuse todo/types { ClientView, NewClient }\n\nroutes Clients {\n    prefix: /clients\n    POST / {\n        input: NewClient\n        output: ClientView\n        status: SuccessStatus.created\n        run: add_client(input)\n    }\n}\n",
    ),
];

/// The golden todo, copied whole into `name`'s folder with the provider
/// added, migrated and checked.
fn project(name: &str) -> PathBuf {
    project_with(name, &[])
}

/// The golden todo with the provider, as [`project`] makes it, and
/// `extra`'s files added too.
pub(super) fn project_with(name: &str, extra: &[(&str, &str)]) -> PathBuf {
    provider_project(name, extra, false)
}

/// The golden todo with the provider, as [`project`] makes it, but its
/// `main` store, and with it the user and the provider's own tables, on
/// D1.
fn project_on_d1(name: &str) -> PathBuf {
    provider_project(name, &[], true)
}

fn provider_project(name: &str, extra: &[(&str, &str)], on_d1: bool) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/golden-todo");
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let root = target
        .parent()
        .unwrap_or(target)
        .join("jadpo-oauth-provider")
        .join(name);
    // What an earlier run added goes; its build stays, so this one
    // compiles only what changed.
    for written in ["database", "domains", "api", "policy.jadpo", ".jadpo/d1"] {
        let path = root.join(written);
        let _ = std::fs::remove_dir_all(&path);
        let _ = std::fs::remove_file(&path);
    }
    copied(&from, &root);
    let edit = |path: &str, from: &str, to: &str| {
        let path = root.join(path);
        let text = std::fs::read_to_string(&path).expect("a file");
        assert!(text.contains(from), "{}: {from}", path.display());
        std::fs::write(&path, text.replacen(from, to, 1)).expect("written");
    };
    edit(
        "authentication.jadpo",
        "    service_key: {",
        "    oauth_provider: {\n        issuer: config.oauth_issuer\n        consent: \"/oauth/consent\"\n        scopes: {\n            todos_read: {\n                token: \"todos:read\"\n                description: \"See your todos\"\n            }\n            todos_write: {\n                token: \"todos:write\"\n                description: \"Add and change your todos\"\n            }\n        }\n    }\n    service_key: {",
    );
    edit(
        "app.jadpo",
        "    revocation_delay: 5m\n",
        "    revocation_delay: 5m\n    field_encryption_key: config.field_encryption_key\n",
    );
    edit(
        "config.jadpo",
        "    database_url: PostgresUrl\n",
        if on_d1 {
            "    field_encryption_key: EncryptionKey\n    oauth_issuer: Url {\n        test: \"https://item.example.test\"\n    }\n"
        } else {
            "    database_url: PostgresUrl\n    field_encryption_key: EncryptionKey\n    oauth_issuer: Url {\n        test: \"https://item.example.test\"\n    }\n"
        },
    );
    if on_d1 {
        // The golden todo's migrations are PostgreSQL's; a D1 store's
        // start again from its first.
        std::fs::remove_dir_all(root.join("database/migrations")).expect("its migrations");
        edit(
            "app.jadpo",
            "            driver: Driver.postgres\n            url: config.database_url\n",
            "            driver: Driver.d1\n",
        );
    }
    // Ann may change and delete her services, so tie a client to one.
    edit(
        "domains/todo/entities/service.jadpo",
        "        read: [owner_id]\n",
        "        read: [owner_id]\n        update: [owner_id]\n        delete: [owner_id]\n",
    );
    edit(
        "domains/todo/entities/todo.jadpo",
        "        delete: [owner_id]\n",
        "        delete: [owner_id]\n        scopes: {\n            create: OAuthScope.todos_write\n            read: OAuthScope.todos_read\n            update: OAuthScope.todos_write\n            delete: OAuthScope.todos_write\n        }\n",
    );
    for (path, text) in ADDED.iter().chain(extra) {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(path, text).expect("written");
    }
    for args in [
        &["migrate", "new", "oauth_provider"][..],
        &["records", "update"][..],
        &["check"][..],
    ] {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        let output = jadpo_cli::run(
            &args,
            &super::deployable::at(&root, &super::deployable::shared_cache()),
        );
        assert_eq!(
            output.code, 0,
            "{args:?}: {}{}",
            output.stdout, output.stderr
        );
    }
    root
}

/// Copies the folder `from` into `to`, but for its TypeScript twin and
/// what a run or an install keeps beside it.
pub(super) fn copied(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("folders");
    for entry in std::fs::read_dir(from).expect("a folder") {
        let entry = entry.expect("an entry");
        let name = entry.file_name();
        let path = entry.path();
        if path.is_dir() {
            if ![".jadpo", "build", "node_modules", "typescript"]
                .iter()
                .any(|skipped| name == *skipped)
            {
                copied(&path, &to.join(&name));
            }
        } else {
            std::fs::copy(&path, to.join(&name)).expect("a copy");
        }
    }
}

/// The settings a deployment gives, but its database's address.
pub(super) fn settings() -> Vec<(&'static str, &'static str)> {
    vec![
        ("BROWSER_ORIGIN", SITE),
        ("FIELD_ENCRYPTION_KEY", FIELD_KEY),
        ("MAIL_API_KEY", "a-mail-api-key"),
        ("OAUTH_ISSUER", SITE),
        ("OIDC_AUDIENCE", "golden-todo"),
        ("OIDC_ISSUER", "https://identity.example/tenant/"),
        ("SESSION_SIGNING_KEY", SESSION_KEY),
    ]
}

/// Ann, her browser session, started an hour ago, and two of her
/// services.
pub(super) fn seed(url: &str) {
    super::deployable::rows(
        url,
        &format!(
            "WITH u AS (INSERT INTO \"user\" (\"id\", \"authentication_subject\", \"status\", \"email\") VALUES ('{ANN}', 'ann', 'active', 'ann@example.test') RETURNING 1) INSERT INTO \"jadpo_sessions\" (\"id\", \"principal_id\", \"verifier\", \"csrf_verifier\", \"started_at\", \"ends_at\") VALUES ('00000000-0000-4000-8000-00000000c0a1', '{ANN}', '{}', '{}', now() - interval '1 hour', now() + interval '1 day') RETURNING 1",
            jadpo_runtime::http::identity::verifier(SESSION),
            jadpo_runtime::http::identity::verifier(CSRF),
        ),
    );
    super::deployable::rows(
        url,
        &format!(
            "INSERT INTO \"service\" (\"id\", \"owner_id\", \"name\", \"status\") VALUES ('{ROBOT}', '{ANN}', 'robot', 'active'), ('{SPARE}', '{ANN}', 'spare', 'active') RETURNING 1"
        ),
    );
}

/// An answer: its status, its headers named in lower case, and its body.
pub(super) struct Got {
    pub(super) status: u16,
    pub(super) headers: Vec<(String, String)>,
    pub(super) body: Vec<u8>,
}

impl Got {
    pub(super) fn header(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(header, _)| header == name)
            .map(|(_, value)| value.as_str())
            .collect()
    }

    pub(super) fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    pub(super) fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// One request: its method, its path with any query, its headers and its
/// body.
pub(super) type Send<'a> = &'a dyn Fn(&str, &str, &[(&str, &str)], &str) -> Got;

/// One HTTP/1.1 exchange with the deployable at `address`, sending only
/// `headers`.
pub(super) fn over_http(
    address: &str,
    method: &str,
    target: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Got {
    let mut stream = TcpStream::connect(address).expect("it accepts");
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .expect("a timeout");
    let extra: String = headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect();
    write!(
        stream,
        "{method} {target} HTTP/1.1\r\nHost: {address}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{body}",
        body.len()
    )
    .expect("sent");
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).expect("an answer");
    let split = answer
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("a head");
    let head = String::from_utf8_lossy(&answer[..split]).into_owned();
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("an HTTP answer: {head}"));
    let headers = head
        .lines()
        .skip(1)
        .filter_map(|line| line.split_once(": "))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.to_string()))
        .collect();
    Got {
        status,
        headers,
        body: answer[split + 4..].to_vec(),
    }
}

/// `text` with every byte but RFC 3986's unreserved ones percent-encoded.
pub(super) fn encoded(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

/// `pairs` as a query string or a form body.
pub(super) fn form(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(name, value)| format!("{name}={}", encoded(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// The query of `address`, its values decoded.
pub(super) fn query_of(address: &str) -> BTreeMap<String, String> {
    let query = address.split_once('?').map_or("", |(_, query)| query);
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (name.to_string(), decoded(value)))
        .collect()
}

pub(super) fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' && at + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[at + 1..at + 3]).expect("hex");
            out.push(u8::from_str_radix(hex, 16).expect("a byte"));
            at += 3;
        } else {
            out.push(if bytes[at] == b'+' { b' ' } else { bytes[at] });
            at += 1;
        }
    }
    String::from_utf8(out).expect("UTF-8")
}

/// What a client keeps from one sign-in: the tokens the token endpoint
/// gave.
struct Signed {
    access_token: String,
    refresh_token: String,
    id_token: Option<String>,
    scope: String,
}

/// Ann's browser's cookies and CSRF headers, from `SITE`, with the
/// request's binding cookie when there is one.
pub(super) fn browser(binding: Option<&str>) -> Vec<(String, String)> {
    let mut cookie = format!("todo_session={SESSION}; todo_session_csrf={CSRF}");
    if let Some(binding) = binding {
        cookie.push_str(&format!("; {binding}"));
    }
    vec![
        ("cookie".to_string(), cookie),
        ("origin".to_string(), SITE.to_string()),
        ("x-jadpo-csrf".to_string(), CSRF.to_string()),
        ("content-type".to_string(), "application/json".to_string()),
    ]
}

pub(super) fn borrowed(headers: &[(String, String)]) -> Vec<(&str, &str)> {
    headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect()
}

/// The whole flow, through `send`: registering, authorizing, consenting,
/// exchanging and calling, with each refusal along the way.
fn signs_in_and_calls(send: Send<'_>) {
    // The discovery document names the endpoints at the issuer's origin.
    let discovered = send("GET", "/.well-known/openid-configuration", &[], "");
    assert_eq!(discovered.status, 200, "{}", discovered.text());
    let discovered = discovered.json();
    assert_eq!(discovered["issuer"], SITE);
    assert_eq!(
        discovered["authorization_endpoint"],
        format!("{SITE}/oauth/authorize")
    );
    assert_eq!(discovered["token_endpoint"], format!("{SITE}/oauth/token"));
    assert_eq!(discovered["jwks_uri"], format!("{SITE}/oauth/jwks"));
    assert_eq!(
        discovered["revocation_endpoint"],
        format!("{SITE}/oauth/revoke")
    );
    // `client_credentials` too, since the app declares a service a client
    // may be tied to.
    assert_eq!(
        discovered["grant_types_supported"],
        serde_json::json!(["authorization_code", "refresh_token", "client_credentials"])
    );
    assert_eq!(
        discovered["code_challenge_methods_supported"],
        serde_json::json!(["S256"])
    );
    assert_eq!(
        discovered["scopes_supported"],
        serde_json::json!(["openid", "todos:read", "todos:write"])
    );

    // The app registers a client that runs on Ann's machine.
    let ann = browser(None);
    let registered = send(
        "POST",
        "/clients",
        &borrowed(&ann),
        &format!(r#"{{"name":"Todo desktop","redirect_uris":["{CALLBACK}"]}}"#),
    );
    assert_eq!(registered.status, 201, "{}", registered.text());
    let client_id = registered.json()["client_id"]
        .as_str()
        .expect("a client id")
        .to_string();

    // The consent page shows the host of the redirect URI the request
    // goes back to, not the client's first: a client with two asks for
    // its second, and the page shows that one's host, in lower case and
    // without its port.
    let two = send(
        "POST",
        "/clients",
        &borrowed(&ann),
        &format!(
            r#"{{"name":"Todo desktop","redirect_uris":["{CALLBACK}","https://Desktop.Todo.Example:8443/back"]}}"#
        ),
    );
    assert_eq!(two.status, 201, "{}", two.text());
    let two = two.json()["client_id"]
        .as_str()
        .expect("a client id")
        .to_string();
    let started = send(
        "GET",
        &format!(
            "/oauth/authorize?{}",
            form(&[
                ("response_type", "code"),
                ("client_id", &two),
                ("redirect_uri", "https://Desktop.Todo.Example:8443/back"),
                ("scope", "todos:read"),
                ("state", "af0ifjsldkj"),
                (
                    "code_challenge",
                    "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
                ),
                ("code_challenge_method", "S256"),
            ])
        ),
        &[("cookie", &format!("todo_session={SESSION}"))],
        "",
    );
    assert_eq!(started.status, 303, "{}", started.text());
    let request_id = query_of(&started.header("location").join(","))["request"].clone();
    let binding = started
        .header("set-cookie")
        .into_iter()
        .find(|cookie| cookie.starts_with("todo_session_oauth="))
        .and_then(|cookie| cookie.split(';').next())
        .expect("a binding cookie")
        .to_string();
    let shown = send(
        "POST",
        "/consents/describe",
        &borrowed(&browser(Some(&binding))),
        &format!(r#"{{"request_id":"{request_id}"}}"#),
    );
    assert_eq!(shown.status, 200, "{}", shown.text());
    assert_eq!(shown.json()["client_name"], "Todo desktop");
    assert_eq!(shown.json()["redirect_host"], "desktop.todo.example");

    // A whole sign-in, and its tokens.
    let full = sign_in(
        send,
        &client_id,
        "openid todos:read todos:write",
        Some("n-0S6"),
    );
    assert_eq!(full.scope, "openid todos:read todos:write");
    assert!(
        full.access_token.starts_with("jadpo_oauth_"),
        "{}",
        full.access_token
    );
    // Its ID token is signed by a key the key set publishes, for this
    // client, from this issuer, about Ann.
    let keys = send("GET", "/oauth/jwks", &[], "");
    assert_eq!(keys.status, 200, "{}", keys.text());
    let keys: Vec<jadpo_value::Value> = keys.json()["keys"]
        .as_array()
        .expect("keys")
        .iter()
        .filter_map(jadpo_value::jwt::read_jwk)
        .collect();
    assert_eq!(keys.len(), 1);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970")
        .as_millis() as i64;
    let (_, claims) = jadpo_value::jwt::verify_jwt_members(
        full.id_token.as_deref().expect("an ID token"),
        &keys,
        Some(SITE),
        Some(&client_id),
        now,
    )
    .expect("the ID token verifies");
    assert_eq!(claims["sub"], ANN);
    assert_eq!(claims["nonce"], "n-0S6");

    // The token lists and adds Ann's todos.
    let bearer = |token: &str| {
        vec![
            ("authorization".to_string(), format!("Bearer {token}")),
            ("content-type".to_string(), "application/json".to_string()),
        ]
    };
    let whole = bearer(&full.access_token);
    let added = send(
        "POST",
        "/todos",
        &borrowed(&whole),
        r#"{"title":"Buy milk"}"#,
    );
    assert_eq!(added.status, 201, "{}", added.text());
    let listed = send("GET", "/todos", &borrowed(&whole), "");
    assert_eq!(listed.status, 200, "{}", listed.text());
    assert!(listed.text().contains("Buy milk"), "{}", listed.text());

    // A token asked for `todos:read` alone reads them and can't add one.
    let reading = sign_in(send, &client_id, "todos:read", None);
    assert_eq!(reading.scope, "todos:read");
    assert!(reading.id_token.is_none(), "no ID token without `openid`");
    let reader = bearer(&reading.access_token);
    let listed = send("GET", "/todos", &borrowed(&reader), "");
    assert_eq!(listed.status, 200, "{}", listed.text());
    assert!(listed.text().contains("Buy milk"), "{}", listed.text());
    let refused = send(
        "POST",
        "/todos",
        &borrowed(&reader),
        r#"{"title":"Buy bread"}"#,
    );
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert_eq!(
        refused.json()["error"]["code"],
        "not_permitted",
        "{}",
        refused.text()
    );
    // Nor may it register clients, which root policy lists.
    let registering = send(
        "POST",
        "/clients",
        &borrowed(&reader),
        &format!(r#"{{"name":"Another","redirect_uris":["{CALLBACK}"]}}"#),
    );
    assert_eq!(registering.status, 403, "{}", registering.text());

    // A code works once, only with its verifier, and only in the browser
    // that asked.
    let (code, verifier) = approved(send, &client_id, "todos:read", None);
    let wrong = exchange(send, &client_id, &code, &"x".repeat(43));
    assert_eq!(wrong.status, 400, "{}", wrong.text());
    assert_eq!(wrong.json()["error"], "invalid_grant");
    // The failed exchange used the code up.
    let again = exchange(send, &client_id, &code, &verifier);
    assert_eq!(again.status, 400, "{}", again.text());
    assert_eq!(again.json()["error"], "invalid_grant");
    let (request_id, _, _) = authorize(send, &client_id, "todos:read", None);
    let elsewhere = send(
        "POST",
        "/consents/allow",
        &borrowed(&browser(None)),
        &format!(r#"{{"request_id":"{request_id}"}}"#),
    );
    assert_eq!(elsewhere.status, 401, "{}", elsewhere.text());
    assert_eq!(
        elsewhere.json()["error"]["code"],
        "oauth_request_expired",
        "{}",
        elsewhere.text()
    );
    // Refresh tokens rotate, and revoked tokens are refused.
    let other = send(
        "POST",
        "/clients",
        &borrowed(&ann),
        &format!(r#"{{"name":"Another app","redirect_uris":["{CALLBACK}"]}}"#),
    );
    assert_eq!(other.status, 201, "{}", other.text());
    let other = other.json()["client_id"]
        .as_str()
        .expect("a client id")
        .to_string();
    refreshes_and_revokes(send, &client_id, &other);
    acts_as_a_service(send, &client_id);
}

/// A confidential client's `client_credentials` request, by HTTP Basic,
/// asking for `scope` when given (RFC 6749 §4.4.2).
fn credentials(send: Send<'_>, client_id: &str, secret: &str, scope: Option<&str>) -> Got {
    let basic = format!(
        "Basic {}",
        jadpo_value::encoding::to_base64(format!("{client_id}:{secret}").as_bytes())
    );
    let mut pairs = vec![("grant_type", "client_credentials")];
    if let Some(scope) = scope {
        pairs.push(("scope", scope));
    }
    send(
        "POST",
        "/oauth/token",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("authorization", &basic),
        ],
        &form(&pairs),
    )
}

/// The token a `client_credentials` request gives: an access token for an
/// hour with the scopes asked for, never kept, and no refresh token.
fn service_token(send: Send<'_>, client_id: &str, secret: &str, scope: &str) -> String {
    let got = credentials(send, client_id, secret, Some(scope));
    assert_eq!(got.status, 200, "{}", got.text());
    assert_eq!(got.header("cache-control"), ["no-store"]);
    let body = got.json();
    assert_eq!(body["token_type"], "Bearer");
    assert_eq!(body["expires_in"], 3600);
    assert_eq!(body["scope"], scope);
    assert!(body.get("refresh_token").is_none(), "{body}");
    assert!(body.get("id_token").is_none(), "{body}");
    let token = body["access_token"].as_str().expect("a token").to_string();
    assert!(token.starts_with("jadpo_oauth_"), "{token}");
    token
}

/// Ann registers a confidential client tied to `service`: its id and its
/// secret, shown this once.
fn tied_client(send: Send<'_>, service: &str) -> (String, String) {
    let ann = browser(None);
    let registered = send(
        "POST",
        "/service-clients",
        &borrowed(&ann),
        &format!(r#"{{"name":"Report server","service_id":"{service}"}}"#),
    );
    assert_eq!(registered.status, 201, "{}", registered.text());
    let body = registered.json();
    let secret = body["client_secret"]
        .as_str()
        .expect("a secret")
        .to_string();
    assert!(secret.starts_with("jadpo_client_secret_"), "{secret}");
    (
        body["client_id"].as_str().expect("a client id").to_string(),
        secret,
    )
}

/// The `client_credentials` grant (area 8, "Client credentials"): a
/// client tied to Ann's robot acts as the robot under policy, narrowed to
/// the scopes it asked for, until its client is revoked or its service
/// deleted; `public` is a public client's id, which is refused the grant.
fn acts_as_a_service(send: Send<'_>, public: &str) {
    let (client_id, secret) = tied_client(send, ROBOT);
    let bearer = |token: &str| {
        vec![
            ("authorization".to_string(), format!("Bearer {token}")),
            ("content-type".to_string(), "application/json".to_string()),
        ]
    };
    // With both scopes it files and lists the robot's reports.
    let whole = service_token(send, &client_id, &secret, "todos:read todos:write");
    let filed = send(
        "POST",
        "/reports",
        &borrowed(&bearer(&whole)),
        r#"{"text":"All quiet"}"#,
    );
    assert_eq!(filed.status, 201, "{}", filed.text());
    let listed = send("GET", "/reports", &borrowed(&bearer(&whole)), "");
    assert_eq!(listed.status, 200, "{}", listed.text());
    assert!(listed.text().contains("All quiet"), "{}", listed.text());
    // It is the robot, never Ann: her todos' routes take a person.
    let todos = send(
        "POST",
        "/todos",
        &borrowed(&bearer(&whole)),
        r#"{"title":"x"}"#,
    );
    assert_eq!(todos.status, 403, "{}", todos.text());
    // With `todos:read` alone it lists them, and can't file one.
    let reading = service_token(send, &client_id, &secret, "todos:read");
    let listed = send("GET", "/reports", &borrowed(&bearer(&reading)), "");
    assert_eq!(listed.status, 200, "{}", listed.text());
    assert!(listed.text().contains("All quiet"), "{}", listed.text());
    let refused = send(
        "POST",
        "/reports",
        &borrowed(&bearer(&reading)),
        r#"{"text":"Too much"}"#,
    );
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert_eq!(refused.json()["error"]["code"], "not_permitted");
    // A scope not declared, `openid`, or none at all is refused.
    for scope in [Some("todos:delete"), Some("openid todos:read"), None] {
        let got = credentials(send, &client_id, &secret, scope);
        assert_eq!(got.status, 400, "{scope:?}: {}", got.text());
        assert_eq!(got.json()["error"], "invalid_scope", "{scope:?}");
    }
    // A wrong secret is no client; a public client is refused the grant.
    let wrong = credentials(send, &client_id, &format!("{secret}0"), Some("todos:read"));
    assert_eq!(wrong.status, 401, "{}", wrong.text());
    assert_eq!(wrong.json()["error"], "invalid_client");
    let public = send(
        "POST",
        "/oauth/token",
        &[("content-type", "application/x-www-form-urlencoded")],
        &form(&[
            ("grant_type", "client_credentials"),
            ("client_id", public),
            ("scope", "todos:read"),
        ]),
    );
    assert_eq!(public.status, 400, "{}", public.text());
    assert_eq!(public.json()["error"], "unauthorized_client");
    // The revocation endpoint ends a token, which is refused after.
    let basic = format!(
        "Basic {}",
        jadpo_value::encoding::to_base64(format!("{client_id}:{secret}").as_bytes())
    );
    let ended = send(
        "POST",
        "/oauth/revoke",
        &[
            ("content-type", "application/x-www-form-urlencoded"),
            ("authorization", &basic),
        ],
        &form(&[("token", &reading)]),
    );
    assert_eq!(ended.status, 200, "{}", ended.text());
    let gone = send("GET", "/reports", &borrowed(&bearer(&reading)), "");
    assert_eq!(gone.status, 401, "{}", gone.text());
    // Revoking the client ends its tokens.
    let ann = browser(None);
    let removed = send(
        "POST",
        "/service-clients/remove",
        &borrowed(&ann),
        &format!(r#"{{"client_id":"{client_id}"}}"#),
    );
    assert_eq!(removed.status, 204, "{}", removed.text());
    let gone = send("GET", "/reports", &borrowed(&bearer(&whole)), "");
    assert_eq!(gone.status, 401, "{}", gone.text());
    assert_eq!(gone.json()["error"]["code"], "invalid_credentials");
    let unknown = credentials(send, &client_id, &secret, Some("todos:read"));
    assert_eq!(unknown.status, 401, "{}", unknown.text());
    // Deleting the service ends the tokens of a client tied to it.
    let (spare_id, spare_secret) = tied_client(send, SPARE);
    let spare = service_token(send, &spare_id, &spare_secret, "todos:read");
    let listed = send("GET", "/reports", &borrowed(&bearer(&spare)), "");
    assert_eq!(listed.status, 200, "{}", listed.text());
    assert!(!listed.text().contains("All quiet"), "{}", listed.text());
    let deleted = send(
        "DELETE",
        &format!("/service-clients/services/{SPARE}"),
        &borrowed(&ann),
        "",
    );
    assert_eq!(deleted.status, 204, "{}", deleted.text());
    let gone = send("GET", "/reports", &borrowed(&bearer(&spare)), "");
    assert_eq!(gone.status, 401, "{}", gone.text());
    let orphan = credentials(send, &spare_id, &spare_secret, Some("todos:read"));
    assert_eq!(orphan.status, 400, "{}", orphan.text());
    assert_eq!(orphan.json()["error"], "unauthorized_client");
}

/// The authorize step in Ann's browser: the request's id, its binding
/// cookie, and the verifier the client keeps.
fn authorize(
    send: Send<'_>,
    client_id: &str,
    scope: &str,
    nonce: Option<&str>,
) -> (String, String, String) {
    authorize_for(send, client_id, scope, nonce, None)
}

/// The authorize step, asking for a token for `resource` when given (RFC
/// 8707).
pub(super) fn authorize_for(
    send: Send<'_>,
    client_id: &str,
    scope: &str,
    nonce: Option<&str>,
    resource: Option<&str>,
) -> (String, String, String) {
    let verifier = to_base64url(&jadpo_value::hash::sha256(
        format!("{client_id} {scope} {nonce:?} verifier").as_bytes(),
    ));
    let verifier = format!("{verifier}{verifier}");
    let challenge = to_base64url(&jadpo_value::hash::sha256(verifier.as_bytes()));
    let mut asked = vec![
        ("response_type", "code"),
        ("client_id", client_id),
        ("redirect_uri", CALLBACK),
        ("scope", scope),
        ("state", "af0ifjsldkj"),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
    ];
    if let Some(nonce) = nonce {
        asked.push(("nonce", nonce));
    }
    if let Some(resource) = resource {
        asked.push(("resource", resource));
    }
    let started = send(
        "GET",
        &format!("/oauth/authorize?{}", form(&asked)),
        &[("cookie", &format!("todo_session={SESSION}"))],
        "",
    );
    assert_eq!(started.status, 303, "{}", started.text());
    let location = started.header("location").join(",");
    assert!(
        location.starts_with(&format!("{SITE}/oauth/consent?request=")),
        "{location}"
    );
    let request_id = query_of(&location)["request"].clone();
    let binding = started
        .header("set-cookie")
        .into_iter()
        .find(|cookie| cookie.starts_with("todo_session_oauth="))
        .expect("a binding cookie")
        .to_string();
    for attribute in ["HttpOnly", "Secure", "SameSite=Lax"] {
        assert!(binding.contains(attribute), "{binding}");
    }
    let binding = binding.split(';').next().expect("a value").to_string();
    (request_id, binding, verifier)
}

/// A request authorized and approved: its code and the verifier.
fn approved(send: Send<'_>, client_id: &str, scope: &str, nonce: Option<&str>) -> (String, String) {
    approved_for(send, client_id, scope, nonce, None)
}

/// A request for `resource`, when given, authorized and approved.
pub(super) fn approved_for(
    send: Send<'_>,
    client_id: &str,
    scope: &str,
    nonce: Option<&str>,
    resource: Option<&str>,
) -> (String, String) {
    approved_as(send, client_id, scope, nonce, resource, "Todo desktop")
}

/// A request approved on a consent page that names the client `name`.
pub(super) fn approved_as(
    send: Send<'_>,
    client_id: &str,
    scope: &str,
    nonce: Option<&str>,
    resource: Option<&str>,
    name: &str,
) -> (String, String) {
    let (request_id, binding, verifier) = authorize_for(send, client_id, scope, nonce, resource);
    let ann = browser(Some(&binding));
    let shown = send(
        "POST",
        "/consents/describe",
        &borrowed(&ann),
        &format!(r#"{{"request_id":"{request_id}"}}"#),
    );
    assert_eq!(shown.status, 200, "{}", shown.text());
    assert_eq!(shown.json()["client_name"], name);
    // The host the browser will go back to, beside the name.
    assert_eq!(shown.json()["redirect_host"], "127.0.0.1");
    let allowed = send(
        "POST",
        "/consents/allow",
        &borrowed(&ann),
        &format!(r#"{{"request_id":"{request_id}"}}"#),
    );
    assert_eq!(allowed.status, 200, "{}", allowed.text());
    let address = allowed.json()["address"]
        .as_str()
        .expect("an address")
        .to_string();
    assert!(address.starts_with(&format!("{CALLBACK}?")), "{address}");
    let returned = query_of(&address);
    assert_eq!(returned["state"], "af0ifjsldkj");
    assert_eq!(returned["iss"], SITE);
    (returned["code"].clone(), verifier)
}

/// The client's token request for `code`, as a public client sends it.
pub(super) fn exchange(send: Send<'_>, client_id: &str, code: &str, verifier: &str) -> Got {
    send(
        "POST",
        "/oauth/token",
        &[("content-type", "application/x-www-form-urlencoded")],
        &form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", CALLBACK),
            ("client_id", client_id),
            ("code_verifier", verifier),
        ]),
    )
}

/// A whole sign-in for `scope`.
fn sign_in(send: Send<'_>, client_id: &str, scope: &str, nonce: Option<&str>) -> Signed {
    let (code, verifier) = approved(send, client_id, scope, nonce);
    let token = exchange(send, client_id, &code, &verifier);
    assert_eq!(token.status, 200, "{}", token.text());
    assert_eq!(token.header("cache-control"), ["no-store"]);
    let token = token.json();
    assert_eq!(token["token_type"], "Bearer");
    assert_eq!(token["expires_in"], 3600);
    signed(&token)
}

/// The tokens a token response gives.
fn signed(token: &Value) -> Signed {
    let refresh_token = token["refresh_token"]
        .as_str()
        .expect("a refresh token")
        .to_string();
    assert!(
        refresh_token.starts_with("jadpo_refresh_"),
        "{refresh_token}"
    );
    Signed {
        access_token: token["access_token"]
            .as_str()
            .expect("an access token")
            .to_string(),
        refresh_token,
        id_token: token["id_token"].as_str().map(str::to_string),
        scope: token["scope"].as_str().expect("its scopes").to_string(),
    }
}

/// The client's refresh request, as a public client sends it, asking for
/// `scope` when given.
pub(super) fn refresh(send: Send<'_>, client_id: &str, token: &str, scope: Option<&str>) -> Got {
    let mut pairs = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", token),
        ("client_id", client_id),
    ];
    if let Some(scope) = scope {
        pairs.push(("scope", scope));
    }
    send(
        "POST",
        "/oauth/token",
        &[("content-type", "application/x-www-form-urlencoded")],
        &form(&pairs),
    )
}

/// A refresh that works: the next tokens, with the response's own checks.
fn refreshed(send: Send<'_>, client_id: &str, token: &str, scope: Option<&str>) -> Signed {
    let got = refresh(send, client_id, token, scope);
    assert_eq!(got.status, 200, "{}", got.text());
    assert_eq!(got.header("cache-control"), ["no-store"]);
    let got = got.json();
    assert_eq!(got["token_type"], "Bearer");
    assert_eq!(got["expires_in"], 3600);
    let next = signed(&got);
    assert!(next.id_token.is_none(), "a refresh gives no ID token");
    assert_ne!(next.refresh_token, token, "a refresh token is replaced");
    next
}

/// The client's revocation request for `token` (RFC 7009).
pub(super) fn revoke(send: Send<'_>, client_id: &str, token: &str) -> Got {
    send(
        "POST",
        "/oauth/revoke",
        &[("content-type", "application/x-www-form-urlencoded")],
        &form(&[("token", token), ("client_id", client_id)]),
    )
}

/// The rotating refresh tokens and the revocation endpoint, for the
/// client `client_id`, with `other` another client's id.
fn refreshes_and_revokes(send: Send<'_>, client_id: &str, other: &str) {
    let bearer = |token: &str| {
        vec![
            ("authorization".to_string(), format!("Bearer {token}")),
            ("content-type".to_string(), "application/json".to_string()),
        ]
    };
    let lists = |token: &str| send("GET", "/todos", &borrowed(&bearer(token)), "").status;
    let adds = |token: &str| {
        send(
            "POST",
            "/todos",
            &borrowed(&bearer(token)),
            r#"{"title":"Water plants"}"#,
        )
        .status
    };

    // A refreshed token keeps its scopes: `todos:read` reads and can't
    // add.
    let reading = sign_in(send, client_id, "todos:read", None);
    let next = refreshed(send, client_id, &reading.refresh_token, None);
    assert_eq!(next.scope, "todos:read");
    assert_eq!(lists(&next.access_token), 200);
    assert_eq!(adds(&next.access_token), 403);

    // A refresh token used a second time is refused, and ends every token
    // of its approval: the one that replaced it, and its access token.
    let reused = refresh(send, client_id, &reading.refresh_token, None);
    assert_eq!(reused.status, 400, "{}", reused.text());
    assert_eq!(reused.json()["error"], "invalid_grant");
    let after = refresh(send, client_id, &next.refresh_token, None);
    assert_eq!(after.status, 400, "{}", after.text());
    assert_eq!(after.json()["error"], "invalid_grant");
    assert_eq!(lists(&next.access_token), 401);

    // A refresh may ask for fewer of the scopes approved, never another;
    // the refresh token it gives keeps the whole approval.
    let whole = sign_in(send, client_id, "openid todos:read todos:write", None);
    let wider = refresh(send, client_id, &whole.refresh_token, Some("todos:delete"));
    assert_eq!(wider.status, 400, "{}", wider.text());
    assert_eq!(wider.json()["error"], "invalid_scope");
    let narrower = refreshed(send, client_id, &whole.refresh_token, Some("todos:read"));
    assert_eq!(narrower.scope, "todos:read");
    assert_eq!(adds(&narrower.access_token), 403);
    let again = refreshed(send, client_id, &narrower.refresh_token, None);
    assert_eq!(again.scope, "openid todos:read todos:write");
    assert_eq!(adds(&again.access_token), 201);

    // Another client can't use it, and trying doesn't use it up.
    let elsewhere = refresh(send, other, &again.refresh_token, None);
    assert_eq!(elsewhere.status, 400, "{}", elsewhere.text());
    assert_eq!(elsewhere.json()["error"], "invalid_grant");
    let kept = refreshed(send, client_id, &again.refresh_token, None);

    // Revoking an access token refuses it after; its refresh token still
    // works.
    let revoked = revoke(send, client_id, &kept.access_token);
    assert_eq!(revoked.status, 200, "{}", revoked.text());
    assert_eq!(revoked.header("cache-control"), ["no-store"]);
    assert_eq!(lists(&kept.access_token), 401);
    let last = refreshed(send, client_id, &kept.refresh_token, None);
    assert_eq!(lists(&last.access_token), 200);

    // Another client can't revoke it; a token that isn't one is answered
    // as revoked; a client that isn't one is refused.
    let theirs = revoke(send, other, &last.refresh_token);
    assert_eq!(theirs.status, 400, "{}", theirs.text());
    assert_eq!(theirs.json()["error"], "unauthorized_client");
    let unknown = revoke(
        send,
        client_id,
        &format!("jadpo_refresh_{}", "0".repeat(64)),
    );
    assert_eq!(unknown.status, 200, "{}", unknown.text());
    let nobody = revoke(
        send,
        "00000000-0000-4000-8000-000000000000",
        &last.access_token,
    );
    assert_eq!(nobody.status, 401, "{}", nobody.text());
    assert_eq!(nobody.json()["error"], "invalid_client");
    assert_eq!(lists(&last.access_token), 200);

    // Revoking a refresh token ends it and the access tokens of its
    // approval.
    let ended = revoke(send, client_id, &last.refresh_token);
    assert_eq!(ended.status, 200, "{}", ended.text());
    let refused = refresh(send, client_id, &last.refresh_token, None);
    assert_eq!(refused.status, 400, "{}", refused.text());
    assert_eq!(refused.json()["error"], "invalid_grant");
    assert_eq!(lists(&last.access_token), 401);
}

#[test]
fn a_client_signs_in_through_the_golden_todo_on_the_interpreter() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("interpreted");
    let loaded = jadpo_db::load(&root);
    let prepared = Prepared::load(&loaded.db, loaded.project).expect("checks");
    let server = jadpo_test::database::server().expect("a PostgreSQL server");
    let url = server
        .create_database("oauth_provider_interpreted")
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
    signs_in_and_calls(&send);
}

#[cfg(unix)]
#[test]
fn a_client_signs_in_through_the_golden_todo_built_as_a_deployable() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("compiled");
    let output = jadpo_cli::run(
        &["build".to_string(), "--json".to_string()],
        &super::deployable::at(&root, &super::deployable::shared_cache()),
    );
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    let server = jadpo_test::postgres::Server::start().expect("a server");
    let connection = server
        .create_database("oauth_provider_compiled")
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
    signs_in_and_calls(&send);
    let stopped = std::process::Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(stopped.success());
    assert_eq!(super::deployable::ended(&mut child, 30), Some(0));
    // No credential reached the log.
    while let Ok(line) = lines.try_recv() {
        let line = line.to_string();
        for secret in [
            SESSION,
            CSRF,
            SESSION_KEY,
            FIELD_KEY,
            "jadpo_oauth_",
            "jadpo_refresh_",
            "jadpo_client_secret_",
        ] {
            assert!(!line.contains(secret), "{line}");
        }
    }
}

/// Runs `sql` on the local D1's database `url`, refusing an error.
fn on_d1(url: &str, sql: &str) {
    let body = serde_json::json!({ "sql": sql, "params": [] }).to_string();
    let answer: Value = serde_json::from_str(&super::d1::local_d1(url, &body)).expect("an answer");
    assert_eq!(answer[0]["success"], true, "{answer}");
}

/// The whole flow with the user and the provider's own tables on D1 (area
/// 5, "Actions on D1"; area 8, "Acting as an OAuth provider"; chunk
/// Q20e), run by the interpreter against workerd's local D1, where `jadpo
/// migrate apply` made them: each authorization, token and refresh is an
/// action's reads then one batch of writes.
#[test]
fn a_client_signs_in_through_the_golden_todo_with_its_users_on_d1() {
    let root = project_on_d1("on-d1");
    let applied = jadpo_cli::run(
        &["migrate".to_string(), "apply".to_string()],
        &super::deployable::at(&root, &super::deployable::shared_cache()),
    );
    assert_eq!(applied.code, 0, "{}{}", applied.stdout, applied.stderr);
    let local = jadpo_test::local_d1::LocalD1::start(Some(&root.join(".jadpo/d1")))
        .unwrap_or_else(|why| panic!("{why}"));
    let main = local.url("main");
    on_d1(
        &main,
        &format!(
            "INSERT INTO \"user\" (\"id\", \"authentication_subject\", \"status\", \"email\") VALUES ('{ANN}', 'ann', 'active', 'ann@example.test')"
        ),
    );
    on_d1(
        &main,
        &format!(
            "INSERT INTO \"jadpo_sessions\" (\"id\", \"principal_id\", \"verifier\", \"csrf_verifier\", \"started_at\", \"ends_at\") VALUES ('00000000-0000-4000-8000-00000000c0a1', '{ANN}', '{}', '{}', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 hour'), strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+1 day'))",
            jadpo_runtime::http::identity::verifier(SESSION),
            jadpo_runtime::http::identity::verifier(CSRF),
        ),
    );
    on_d1(
        &main,
        &format!(
            "INSERT INTO \"service\" (\"id\", \"owner_id\", \"name\", \"status\") VALUES ('{ROBOT}', '{ANN}', 'robot', 'active'), ('{SPARE}', '{ANN}', 'spare', 'active')"
        ),
    );
    let loaded = jadpo_db::load(&root);
    let prepared = Prepared::load(&loaded.db, loaded.project).expect("checks");
    let variables: BTreeMap<String, String> = settings()
        .into_iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    let config = prepared
        .config(
            &variables,
            jadpo_runtime::config::Mode::Environment,
            &|bytes| NativeHost::new().random(bytes),
        )
        .expect("config");
    let program = Program::new(prepared).with_config(&config);
    let drivers = jadpo_host_native::Drivers::build(
        program.runtime_plan().connections,
        program.started(),
        &jadpo_host_native::supplies().with_d1(std::rc::Rc::new(local.databases())),
    );
    assert!(drivers.unbuilt().is_empty(), "{:?}", drivers.unbuilt());
    let host = NativeHost::new().with_drivers(drivers);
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
    signs_in_and_calls(&send);
}
