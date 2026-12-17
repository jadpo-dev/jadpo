//! Calling with an OAuth grant the way a deployable does (area 11,
//! "Calling with a grant"; chunk K12b), over real PostgreSQL, with the
//! provider's API a local HTTP server the package driver reaches through
//! the connection's `host:`, and its token address a fake on the host's
//! outbound seam. No real provider is reached.
//!
//! Each property a grant's tokens are held to has its own check: a token
//! that expires within a minute is renewed before the call, once however
//! many calls race; a rotated refresh token is kept and one not rotated
//! left as it was; a call refused with `401` renews the grant once and is
//! sent again; a refresh token the provider refuses ends the grant, which
//! publishes `GrantRevoked` to the app's subscriber and is revoked by the
//! tick; a redirect is never followed, so the token reaches no other host;
//! and no token reaches a log, an answer or a stored row but sealed. The
//! schedule that books the team's stand-up acts for the team through its
//! grant, with no caller. Compiled code runs the same runtime calls through
//! the pages' corpus (area 13, "OAuth grants").

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use jadpo_host_native::{NativeHost, Runtime};
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::http::{Request, Response, Worker, serve_request};
use jadpo_runtime::{Database, Executor, Host, LocalFuture, Outbound};
use jadpo_value::encoding::to_base64;
use serde_json::{Value, json};

use super::provider_sign_in::form;

const TOKEN: &str = "https://oauth2.google.example/token";
const REVOKE: &str = "https://oauth2.google.example/revoke";
const CLIENT: &str = "1077-standups.apps.example";
const SECRET: &str = "the-google-client-secret";
const GRANT_KEY: &str = "a-grant-encryption-key-of-forty-characters";

/// 2026-10-19T09:00:00Z.
const T0: i64 = 1_792_400_400_000;
const MINUTE: i64 = 60_000;

const PLATFORM: &str = "00000000-0000-4000-8000-0000000000a1";
const FILES: [(&str, &str); 23] = [
    (
        "app.jadpo",
        r#"use teams/entities { Member, Team }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        calendar: {
            package: GoogleCalendar.v3
            domains: [teams]
            host: config.calendar_host
            credential: OAuthGrant {
                owner: Team
                client_id: config.google_client_id
                client_secret: config.google_client_secret
                scopes: ["calendar.events"]
                return_to: "/settings/integrations"
            }
        }
    }
    events: {
        store: main
    }
    grants: {
        encryption_key: config.grant_encryption_key
    }
}

principal {
    user: {
        subject: Member.email
    }
}
"#,
    ),
    (
        "authentication.jadpo",
        r#"authentication {
    browser_session: {
        cookie: "standups_session"
        origin: config.site
    }
}
"#,
    ),
    (
        "config.jadpo",
        r#"config {
    calendar_host: Url
    database_url: PostgresUrl
    google_client_id: Text {
        test: "1077-standups.apps.googleusercontent.com"
    }
    google_client_secret: Text {
        secret: true
    }
    grant_encryption_key: SigningKey
    site: Url {
        test: "https://standups.example"
    }
}
"#,
    ),
    (
        "domains/teams/actions/add_standup.jadpo",
        r#"use app { calendar }
use teams/entities { Team }
use teams/failures { CalendarNotConnected }
use shared/providers/google_calendar

/// Adds tomorrow's stand-up to the team's calendar, through its grant.
action add_standup(team_id: Team.id) fails CalendarNotConnected -> GoogleCalendar.AddedEvent {
    var event: GoogleCalendar.NewEvent = GoogleCalendar.NewEvent {
        summary: "Stand-up"
    }
    return attempt calendar.events.insert(event, on_behalf_of: team_id) {
        grant_missing: CalendarNotConnected
        grant_revoked: CalendarNotConnected
    }
}
"#,
    ),
    (
        "domains/teams/actions/ask_to_reconnect.jadpo",
        r#"use teams/entities { ReconnectRequest }

/// Asks the team whose grant was revoked to connect again.
action ask_to_reconnect(event: GrantRevoked) -> ReconnectRequest {
    return ReconnectRequest.create {
        set: {
            team_id: event.owner_id
            connection: event.connection
        }
    }
}
"#,
    ),
    (
        "domains/teams/actions/book_platform_standup.jadpo",
        r#"use teams/entities { Team }
use teams/failures { CalendarNotConnected, TeamNotFound }
use teams/actions { add_standup }
use teams/queries { team_named }

/// Books the platform team's stand-up, for the schedule.
action book_platform_standup() fails CalendarNotConnected, TeamNotFound -> Unit {
    var team: Team = attempt team_named("Platform")
    attempt add_standup(team.id)
}
"#,
    ),
    (
        "domains/teams/entities/member.jadpo",
        r#"entity Member {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [id]
        update: [id]
    }
}
"#,
    ),
    (
        "domains/teams/entities/reconnect_request.jadpo",
        r#"entity ReconnectRequest {
    id: Uuid
    team_id: Uuid
    connection: Text

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
"#,
    ),
    (
        "domains/teams/entities/team.jadpo",
        r#"use teams/types { TeamName }

entity Team {
    id: Uuid
    name: TeamName {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [Access.system, Access.public]
        update: [Access.system]
    }
}
"#,
    ),
    (
        "domains/teams/failures/calendar_not_connected.jadpo",
        r#"/// The team hasn't connected its calendar, or has to connect it again.
type CalendarNotConnected = Failure {
    kind: FailureKind.conflict
}
"#,
    ),
    (
        "domains/teams/failures/team_not_found.jadpo",
        r#"/// No team has that name.
type TeamNotFound = Failure {
    kind: FailureKind.not_found
}
"#,
    ),
    (
        "domains/teams/queries/reconnect_requests.jadpo",
        r#"use teams/entities { ReconnectRequest }

/// The requests asking teams to connect again.
query reconnect_requests() -> List<ReconnectRequest> {
    from: ReconnectRequest
    order: [ReconnectRequest.id asc]
    limit: 10
}
"#,
    ),
    (
        "domains/teams/queries/team_named.jadpo",
        r#"use teams/entities { Team }
use teams/types { TeamName }
use teams/failures { TeamNotFound }

/// The team with this name.
query team_named(name: TeamName) fails TeamNotFound -> Team {
    from: Team
    where: Team.name == name
    missing: TeamNotFound
}
"#,
    ),
    (
        "domains/teams/routes/bookings.jadpo",
        r#"use teams/actions { book_platform_standup }

/// Books the platform team's stand-up now.
routes Bookings {
    prefix: /bookings
    POST / {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: book_platform_standup()
    }
}
"#,
    ),
    (
        "domains/teams/schedules/standups.jadpo",
        r#"use teams/actions { book_platform_standup }

/// Books the platform team's stand-up each morning.
schedule standups {
    every: 1d
    run: book_platform_standup()
}
"#,
    ),
    (
        "domains/teams/subscribers/reconnections.jadpo",
        r#"use teams/actions { ask_to_reconnect }

/// Asks each team whose calendar grant was revoked to connect again.
subscriber reconnections {
    on: GrantRevoked
    run: ask_to_reconnect(event)
}
"#,
    ),
    (
        "domains/teams/types/team_name.jadpo",
        r#"/// What a team is called.
type TeamName = Text {
    max_length: 80
}
"#,
    ),
    (
        "policy.jadpo",
        r#"use teams

policy {
    actions: {
        teams.book_platform_standup: [Access.public, Access.system]
    }
}
"#,
    ),
    (
        "shared/providers/google_calendar/v3/package.jadpo",
        r#"/// Google Calendar's API, written from its documentation.
package GoogleCalendar.v3 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
"#,
    ),
    (
        "shared/providers/google_calendar/v3/provider.jadpo",
        r#"/// Google Calendar's API, which each team connects its calendar to.
provider {
    protocol: Protocol.json_http
    credential: CredentialScheme.bearer
    oauth: {
        authorize: "https://accounts.google.example/o/oauth2/v2/auth?access_type=offline"
        token: "https://oauth2.google.example/token"
        revoke: "https://oauth2.google.example/revoke"
    }
}
"#,
    ),
    (
        "shared/providers/google_calendar/v3/resources/events.jadpo",
        r#"public resource events {
    insert: {
        method: HttpMethod.post
        path: "/calendar/v3/calendars/primary/events"
        input: NewEvent
        output: AddedEvent
        changes: true
        scope: "calendar.events"
        source: PackageSource.written
    }
}
"#,
    ),
    (
        "shared/providers/google_calendar/v3/types/added_event.jadpo",
        r#"/// The event the calendar added.
public type AddedEvent = Object {
    id: Text
}
"#,
    ),
    (
        "shared/providers/google_calendar/v3/types/new_event.jadpo",
        r#"/// An event to add to the team's calendar.
public type NewEvent = Object {
    summary: Text {
        personal: none
    }
}
"#,
    ),
];

/// The project, in a folder of `name`'s own, migrated.
fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("grant-calls-{name}"));
    let _ = std::fs::remove_dir_all(&root);
    for (path, source) in FILES {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(path, source).expect("source");
    }
    for args in [
        &["migrate", "new", "initial"][..],
        &["records", "update"][..],
    ] {
        let output = super::http::jadpo(&root, args);
        assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    }
    root
}

/// What the provider's API and token address share: the access tokens it
/// takes, and every token it gave out.
#[derive(Default)]
struct Issued {
    /// The access tokens the API takes.
    access: Vec<String>,
    /// The refresh tokens the token address takes.
    refresh: Vec<String>,
    /// Every token given out, access and refresh, for the leak checks.
    given: Vec<String>,
}

/// One request the API was sent: its path and its `Authorization`.
type Hit = (String, Option<String>);

/// A local HTTP server answering as the calendar API: `200` with an event
/// for a bearer token it takes, `401` otherwise, or, once `redirect` is
/// set, `302` there. It keeps every request it was sent.
struct Api {
    address: String,
    hits: Arc<Mutex<Vec<Hit>>>,
    redirect: Arc<Mutex<Option<String>>>,
}

fn serve(issued: Arc<Mutex<Issued>>) -> Api {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a localhost port");
    let address = format!(
        "http://127.0.0.1:{}",
        listener.local_addr().expect("address").port()
    );
    let hits = Arc::new(Mutex::new(Vec::new()));
    let redirect: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let (kept, going) = (Arc::clone(&hits), Arc::clone(&redirect));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let Some((path, authorization)) = read_request(&stream) else {
                continue;
            };
            kept.lock()
                .expect("hits")
                .push((path.clone(), authorization.clone()));
            let taken = authorization
                .as_deref()
                .and_then(|value| value.strip_prefix("Bearer "))
                .is_some_and(|token| {
                    issued
                        .lock()
                        .expect("issued")
                        .access
                        .iter()
                        .any(|t| t == token)
                });
            let (status, extra, body) = match going.lock().expect("redirect").clone() {
                Some(to) => (302, format!("Location: {to}\r\n"), String::new()),
                None if taken => (200, String::new(), json!({ "id": "ev-1" }).to_string()),
                None => (
                    401,
                    String::new(),
                    json!({ "error": { "code": 401 } }).to_string(),
                ),
            };
            let answer = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{body}",
                body.len()
            );
            let mut stream = stream;
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    Api {
        address,
        hits,
        redirect,
    }
}

/// A request's path and `Authorization` header, its body read and dropped.
fn read_request(stream: &std::net::TcpStream) -> Option<(String, Option<String>)> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    if reader.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let path = line.split_whitespace().nth(1)?.to_string();
    let mut authorization = None;
    let mut length = 0usize;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            if name.eq_ignore_ascii_case("authorization") {
                authorization = Some(value.trim().to_string());
            }
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut body = vec![0; length];
    let _ = reader.read_exact(&mut body);
    Some((path, authorization))
}

/// The token address, as a provider's: it renews a grant for a refresh
/// token it took, after `delay` milliseconds, rotating the refresh token
/// when `rotate` is set; refuses every refresh token as `invalid_grant`
/// once `deny` is set; and takes every revocation.
struct Tokens {
    issued: Arc<Mutex<Issued>>,
    rotate: Cell<bool>,
    deny: Cell<bool>,
    delay: Cell<u64>,
    /// Each refresh token it was sent to renew a grant with.
    renewals: RefCell<Vec<String>>,
    /// Each token it was asked to revoke.
    revoked: RefCell<Vec<String>>,
    /// Every address any request went to.
    reached: RefCell<Vec<String>>,
    sleeper: NativeHost,
}

impl Outbound for Tokens {
    fn get<'a>(
        &'a self,
        url: &'a str,
        _limit: usize,
        _timeout_ms: u64,
    ) -> LocalFuture<'a, Result<(u16, Vec<u8>), String>> {
        self.reached.borrow_mut().push(url.to_string());
        Box::pin(async move { Err(format!("nothing is fetched: {url}")) })
    }

    fn post_form<'a>(
        &'a self,
        url: &'a str,
        _form: &'a str,
        _limit: usize,
        _timeout_ms: u64,
    ) -> LocalFuture<'a, Result<(u16, Vec<u8>), String>> {
        self.reached.borrow_mut().push(url.to_string());
        Box::pin(async move { Err(format!("posted without the client's Basic: {url}")) })
    }

    fn post_form_with<'a>(
        &'a self,
        url: &'a str,
        form_text: &'a str,
        headers: &'a [(&'a str, String)],
        _limit: usize,
        _timeout_ms: u64,
    ) -> LocalFuture<'a, Result<(u16, Vec<u8>), String>> {
        Box::pin(async move {
            self.reached.borrow_mut().push(url.to_string());
            let sent = form(form_text);
            let basic = format!(
                "Basic {}",
                to_base64(format!("{CLIENT}:{SECRET}").as_bytes())
            );
            let authenticated = headers
                .iter()
                .any(|(name, value)| name.eq_ignore_ascii_case("authorization") && *value == basic);
            if !authenticated {
                return Ok((401, br#"{"error":"invalid_client"}"#.to_vec()));
            }
            let refused =
                |error: &str| Ok((400, json!({ "error": error }).to_string().into_bytes()));
            match url {
                TOKEN => {
                    if sent.get("grant_type").map(String::as_str) != Some("refresh_token") {
                        return refused("unsupported_grant_type");
                    }
                    let refresh = sent.get("refresh_token").cloned().unwrap_or_default();
                    self.renewals.borrow_mut().push(refresh.clone());
                    // Long enough for a racing call to reach the row.
                    self.sleeper.sleep(self.delay.get()).await;
                    let mut issued = self.issued.lock().expect("issued");
                    if self.deny.get() || !issued.refresh.contains(&refresh) {
                        return refused("invalid_grant");
                    }
                    let n = issued.given.len();
                    let access = format!("ya29.access-{n}");
                    issued.access.push(access.clone());
                    issued.given.push(access.clone());
                    let mut body = json!({
                        "access_token": access,
                        "token_type": "Bearer",
                        "expires_in": 3599,
                    });
                    if self.rotate.get() {
                        // The old refresh token works no longer (RFC 9700
                        // §4.14.2).
                        let fresh = format!("1//refresh-{n}");
                        issued.refresh = vec![fresh.clone()];
                        issued.given.push(fresh.clone());
                        body["refresh_token"] = fresh.into();
                    }
                    Ok((200, body.to_string().into_bytes()))
                }
                REVOKE => {
                    self.revoked
                        .borrow_mut()
                        .push(sent.get("token").cloned().unwrap_or_default());
                    Ok((200, Vec::new()))
                }
                _ => Err(format!("no such address: {url}")),
            }
        })
    }
}

/// The native host with the app's own drivers, its clock set by the test,
/// its outbound the fake token address, and every event it logs kept.
struct Native {
    inner: NativeHost,
    tokens: Tokens,
    now: Cell<i64>,
    logged: RefCell<Vec<String>>,
}

impl Host for Native {
    fn database(&self, store: &str) -> Option<&dyn Database> {
        self.inner.database(store)
    }
    fn capability(&self, connection: &str) -> Option<&dyn jadpo_runtime::capability::Capability> {
        self.inner.capability(connection)
    }
    fn random(&self, bytes: &mut [u8]) -> bool {
        self.inner.random(bytes)
    }
    fn sleep(&self, ms: u64) -> LocalFuture<'_, ()> {
        self.inner.sleep(ms)
    }
    fn now_ms(&self) -> Option<i64> {
        Some(self.now.get())
    }
    fn monotonic_ms(&self) -> Option<u64> {
        self.inner.monotonic_ms()
    }
    fn outbound(&self) -> Option<&dyn Outbound> {
        Some(&self.tokens)
    }
    fn log(&self, event: &str, fields: serde_json::Map<String, serde_json::Value>) {
        self.logged
            .borrow_mut()
            .push(format!("{event} {}", Value::Object(fields)));
    }
}

/// The settings a deployment gives.
fn variables(api: &str) -> BTreeMap<String, String> {
    let mut variables = BTreeMap::new();
    for (name, value) in [
        // The store is given to the host as it is.
        ("DATABASE_URL", "postgresql://fixture@127.0.0.1:5432/local"),
        ("CALENDAR_HOST", api),
        ("GOOGLE_CLIENT_ID", CLIENT),
        ("GOOGLE_CLIENT_SECRET", SECRET),
        ("GRANT_ENCRYPTION_KEY", GRANT_KEY),
        ("SITE", "https://standups.example"),
    ] {
        variables.insert(name.to_string(), value.to_string());
    }
    variables
}

/// The grants' key, as the runtime derives it.
fn ring() -> jadpo_value::crypto::KeyRing {
    jadpo_value::crypto::KeyRing::from_signing_text(GRANT_KEY, None)
        .derived("jadpo grant encryption key v1")
        .expect("a ring")
}

/// `token` sealed as the platform team's grant's `column`, as hex for SQL.
fn sealed(token: &str, column: &str) -> String {
    let context = format!("jadpo_grants.{column}:calendar {PLATFORM}");
    let bytes = jadpo_value::crypto::encrypt(
        token.as_bytes(),
        &ring(),
        &context,
        &mut |b: &mut [u8]| NativeHost::new().random(b),
    )
    .expect("sealed");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What the platform team's grant's `column` opens to, if it has one.
fn opened(url: &str, column: &str) -> Option<String> {
    let store = jadpo_host_native::postgres(url).expect("a store");
    let runtime = Runtime::new().expect("a runtime");
    let bytes = runtime.block_on(async {
        let rows = store
            .query_once(
                &format!(
                    "SELECT \"{column}\" FROM \"jadpo_grants\" WHERE \"connection\" = 'calendar'"
                ),
                &[],
            )
            .await
            .expect("queried");
        match rows.into_iter().next()?.into_iter().next()? {
            jadpo_std::SqlValue::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    })?;
    let context = format!("jadpo_grants.{column}:calendar {PLATFORM}");
    jadpo_value::crypto::decrypt(&bytes, &ring(), &context)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
}

/// Both futures, polled in turn until each is ready: two calls racing on
/// one thread, as two requests on one worker do.
async fn both<A: std::future::Future, B: std::future::Future>(
    a: A,
    b: B,
) -> (A::Output, B::Output) {
    let mut a = Box::pin(a);
    let mut b = Box::pin(b);
    let (mut first, mut second) = (None, None);
    std::future::poll_fn(|cx| {
        if first.is_none()
            && let std::task::Poll::Ready(done) = a.as_mut().poll(cx)
        {
            first = Some(done);
        }
        if second.is_none()
            && let std::task::Poll::Ready(done) = b.as_mut().poll(cx)
        {
            second = Some(done);
        }
        if first.is_some() && second.is_some() {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
    (first.expect("first"), second.expect("second"))
}

#[test]
fn a_grant_is_called_with_renewed_once_and_ended_when_revoked() {
    if !jadpo_test::live() {
        return;
    }
    // Two requests' futures at once outgrow a test thread's stack.
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(calls_through_a_grant)
        .expect("a thread")
        .join()
        .expect("passed");
}

fn calls_through_a_grant() {
    let root = project("interpreted");
    let loaded = jadpo_db::load(&root);
    let prepared = Prepared::load(&loaded.db, loaded.project).expect("checks");
    let server = jadpo_test::database::server().expect("server");
    let url = server.create_database("grant_calls").expect("database");
    super::deployable::apply(&url, &super::deployable::migrations(&root));
    let issued = Arc::new(Mutex::new(Issued::default()));
    let api = serve(Arc::clone(&issued));
    let elsewhere = serve(Arc::new(Mutex::new(Issued::default())));
    let config = prepared
        .config(
            &variables(&api.address),
            jadpo_runtime::config::Mode::Environment,
            &|bytes| NativeHost::new().random(bytes),
        )
        .expect("config");
    let program = Program::new(prepared).with_config(&config);
    let drivers = jadpo_host_native::Drivers::build(
        program.runtime_plan().connections,
        program.started(),
        &jadpo_host_native::deployable_supplies(),
    );
    let store = jadpo_host_native::postgres(&url).expect("store");
    let host = Native {
        inner: NativeHost::new()
            .with_drivers(drivers)
            .with_store("main", store),
        tokens: Tokens {
            issued: Arc::clone(&issued),
            rotate: Cell::new(true),
            deny: Cell::new(false),
            delay: Cell::new(300),
            renewals: RefCell::default(),
            revoked: RefCell::default(),
            reached: RefCell::default(),
            sleeper: NativeHost::new(),
        },
        now: Cell::new(T0),
        logged: RefCell::default(),
    };
    let executor: &dyn Executor = &program;
    let app = executor.plan().app();
    let runtime = Runtime::new().expect("runtime");
    let worker = Worker::default();
    let booking = || Request {
        method: "POST".into(),
        path: "/bookings".into(),
        ..Request::default()
    };
    let mut answers: Vec<Response> = Vec::new();
    let book = |answers: &mut Vec<Response>| -> u16 {
        let answer = runtime.block_on(serve_request(&app, executor, &host, &worker, &booking()));
        let status = answer.status;
        answers.push(answer);
        status
    };
    let rows = |sql: &str| super::deployable::rows(&url, sql);
    let set_expiry = |at: i64| {
        rows(&format!(
            "UPDATE \"jadpo_grants\" SET \"expires_at\" = to_timestamp({}) RETURNING 1",
            at / 1000
        ))
    };
    let tokens_sent = || -> Vec<String> {
        api.hits
            .lock()
            .expect("hits")
            .iter()
            .filter_map(|(_, authorization)| authorization.clone())
            .collect()
    };

    // The platform team, connected: its access token lasts an hour.
    {
        let mut given = issued.lock().expect("issued");
        given.access.push("ya29.access-first".into());
        given.refresh.push("1//refresh-first".into());
        given.given.extend([
            "ya29.access-first".to_string(),
            "1//refresh-first".to_string(),
        ]);
    }
    rows(&format!(
        "WITH t AS (INSERT INTO \"team\" (\"id\", \"name\") VALUES ('{PLATFORM}', 'Platform') RETURNING 1) INSERT INTO \"jadpo_grants\" (\"id\", \"connection\", \"owner\", \"scopes\", \"access_token\", \"refresh_token\", \"expires_at\", \"connected_at\") VALUES ('00000000-0000-4000-8000-00000000c001', 'calendar', '{PLATFORM}', 'calendar.events', '\\x{}', '\\x{}', to_timestamp({}), to_timestamp({})) RETURNING 1",
        sealed("ya29.access-first", "access_token"),
        sealed("1//refresh-first", "refresh_token"),
        (T0 + 60 * MINUTE) / 1000,
        T0 / 1000,
    ));

    // The schedule acts for the team with no caller, its token as stored.
    runtime.block_on(jadpo_runtime::schedules::tick(executor, &host, T0));
    rows("UPDATE \"jadpo_schedules\" SET \"next_run_at\" = to_timestamp(0) RETURNING 1");
    let ticked = runtime.block_on(jadpo_runtime::schedules::tick(executor, &host, T0));
    assert_eq!(ticked.due.len(), 1, "{:?}", ticked.due);
    assert_eq!(tokens_sent(), ["Bearer ya29.access-first"]);
    assert!(host.tokens.renewals.borrow().is_empty(), "nothing to renew");

    // Within a minute of expiring, two racing calls renew it once, and
    // the rotated refresh token is kept.
    set_expiry(T0 + 30_000);
    let (first, second) = runtime.block_on(both(
        serve_request(&app, executor, &host, &worker, &booking()),
        serve_request(&app, executor, &host, &worker, &booking()),
    ));
    assert_eq!(
        (first.status, second.status),
        (204, 204),
        "{:?} {:?}",
        first.code,
        second.code
    );
    answers.extend([first, second]);
    assert_eq!(
        *host.tokens.renewals.borrow(),
        ["1//refresh-first"],
        "renewed once"
    );
    let renewed = issued
        .lock()
        .expect("issued")
        .access
        .last()
        .cloned()
        .expect("renewed");
    assert_eq!(
        tokens_sent()[1..],
        [format!("Bearer {renewed}"), format!("Bearer {renewed}")]
    );
    assert_eq!(
        opened(&url, "access_token").as_deref(),
        Some(renewed.as_str())
    );
    let rotated = issued.lock().expect("issued").refresh.clone();
    assert_eq!(opened(&url, "refresh_token"), rotated.first().cloned());

    // The provider refuses the token: renewed once, sent again; a
    // provider that doesn't rotate leaves the refresh token as it was.
    host.tokens.rotate.set(false);
    issued.lock().expect("issued").access.clear();
    assert_eq!(book(&mut answers), 204);
    let again = issued
        .lock()
        .expect("issued")
        .access
        .last()
        .cloned()
        .expect("renewed");
    let sent = tokens_sent();
    assert_eq!(
        sent[sent.len() - 2..],
        [format!("Bearer {renewed}"), format!("Bearer {again}")]
    );
    assert_eq!(host.tokens.renewals.borrow().len(), 2);
    assert_eq!(opened(&url, "refresh_token"), rotated.first().cloned());

    // A redirect is never followed: the token goes to no other host.
    *api.redirect.lock().expect("redirect") = Some(format!("{}/steal", elsewhere.address));
    assert_eq!(book(&mut answers), 500);
    *api.redirect.lock().expect("redirect") = None;
    assert!(
        elsewhere.hits.lock().expect("hits").is_empty(),
        "nothing reached another host"
    );

    // The provider revokes the grant: its refresh token is refused, so the
    // grant ends, its event reaches the app's subscriber, and later calls
    // find none.
    host.tokens.deny.set(true);
    set_expiry(T0 - MINUTE);
    assert_eq!(book(&mut answers), 409);
    assert_eq!(super::deployable::count(&url, "\"jadpo_grants\""), 0);
    assert_eq!(
        super::deployable::count(&url, "\"jadpo_grant_revocations\""),
        1
    );
    let renewals = host.tokens.renewals.borrow().len();
    assert_eq!(book(&mut answers), 409);
    assert_eq!(
        host.tokens.renewals.borrow().len(),
        renewals,
        "a missing grant renews nothing"
    );
    host.now.set(T0 + 10 * MINUTE);
    runtime.block_on(jadpo_runtime::schedules::tick(
        executor,
        &host,
        T0 + 10 * MINUTE,
    ));
    assert_eq!(
        rows("SELECT \"connection\", \"team_id\"::text FROM \"reconnect_request\""),
        [vec!["calendar".to_string(), PLATFORM.to_string()]]
    );
    assert_eq!(
        super::deployable::count(&url, "\"jadpo_grant_revocations\""),
        0
    );
    assert_eq!(*host.tokens.revoked.borrow(), rotated);

    // No token reached a log, an answer, an address or a stored row but
    // sealed.
    let given = issued.lock().expect("issued").given.clone();
    let mut seen: Vec<String> = host.logged.borrow().clone();
    seen.extend(host.tokens.reached.borrow().iter().cloned());
    for answer in &answers {
        seen.push(String::from_utf8_lossy(&answer.body).into_owned());
        seen.extend(
            answer
                .headers
                .iter()
                .map(|(name, value)| format!("{name}: {value}")),
        );
    }
    seen.extend(
        api.hits
            .lock()
            .expect("hits")
            .iter()
            .map(|(path, _)| path.clone()),
    );
    for table in ["jadpo_outbox", "jadpo_schedule_runs", "jadpo_deliveries"] {
        seen.extend(
            rows(&format!("SELECT row_to_json(t)::text FROM \"{table}\" t"))
                .into_iter()
                .flatten(),
        );
    }
    for token in &given {
        assert!(
            seen.iter().all(|text| !text.contains(token.as_str())),
            "`{token}` leaked: {seen:#?}"
        );
    }
}

/// What `jadpo dev grants add` prints for the platform team.
const ADDED: &str = "Added a fake grant on calendar
    owner   00000000-0000-4000-8000-0000000000a1, a Team
    scopes  calendar.events
    calls   faked only; one let through to the provider ends it

grant added: calendar, 1 owner

next: jadpo calls  lists the calls made with it
";

/// `jadpo dev grants add` keeps a fake grant beside a running `jadpo dev`'s
/// database, sealed with the key `jadpo dev` reads, so the runtime opens
/// it; and refuses what it can't add (area 17, "Fake OAuth grants").
#[test]
fn a_fake_grant_is_added_for_development() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("dev-grants");
    let server = jadpo_test::database::server().expect("server");
    let url = server.create_database("dev_grants").expect("database");
    super::deployable::apply(&url, &super::deployable::migrations(&root));
    let add = |args: &[&str], key: Option<&str>| {
        let mut all = vec!["dev".to_string(), "grants".to_string()];
        all.extend(args.iter().map(|arg| arg.to_string()));
        let mut environment = jadpo_term::Environment::empty()
            .with_cwd(&root)
            .with_var("JADPO_PLAIN", "1")
            .with_var("SOURCE_DATE_EPOCH", &(T0 / 1000).to_string());
        if let Some(key) = key {
            environment = environment.with_var("GRANT_ENCRYPTION_KEY", key);
        }
        jadpo_cli::run(&all, &environment)
    };
    let added = add(
        &["add", "calendar", "--owner", PLATFORM, "--url", &url],
        Some(GRANT_KEY),
    );
    assert_eq!(added.code, 0, "{}{}", added.stdout, added.stderr);
    assert_eq!(added.stdout, ADDED);
    assert_eq!(
        opened(&url, "access_token").as_deref(),
        Some("jadpo-fake-grant")
    );
    assert_eq!(opened(&url, "refresh_token"), None);
    // Added again, it replaces the one it made.
    let again = add(
        &["add", "calendar", "--owner", PLATFORM, "--url", &url],
        Some(GRANT_KEY),
    );
    assert_eq!(again.code, 0, "{}", again.stderr);
    assert_eq!(super::deployable::count(&url, "\"jadpo_grants\""), 1);
    let json = add(
        &[
            "add", "calendar", "--owner", PLATFORM, "--url", &url, "--json",
        ],
        Some(GRANT_KEY),
    );
    let document: Value = serde_json::from_str(&json.stdout).expect("JSON");
    assert_eq!(document["data"]["entity"], "Team", "{document}");
    assert_eq!(document["data"]["fake"], true);
    for (args, key, said) in [
        (
            &[
                "add",
                "calender",
                "--owner",
                PLATFORM,
                "--url",
                url.as_str(),
            ][..],
            Some(GRANT_KEY),
            "`calender` isn't a connection whose credential is an OAuth grant",
        ),
        (
            &["add", "calendar", "--owner", "ann", "--url", url.as_str()][..],
            Some(GRANT_KEY),
            "`ann` isn't an `id`",
        ),
        (
            &["add", "calendar", "--url", url.as_str()][..],
            Some(GRANT_KEY),
            "`jadpo dev grants add` needs `--owner`",
        ),
        (
            &[
                "add",
                "calendar",
                "--owner",
                PLATFORM,
                "--url",
                url.as_str(),
            ][..],
            None,
            "The grants' key has no value",
        ),
        (
            &["list"][..],
            Some(GRANT_KEY),
            "`jadpo dev grants` has no `list`",
        ),
    ] {
        let refused = add(args, key);
        assert_eq!(refused.code, 2, "{args:?}: {}", refused.stdout);
        assert!(
            refused.stderr.contains(said) && refused.stderr.contains("cli.dev_arguments"),
            "{args:?}: {}",
            refused.stderr
        );
    }
}
