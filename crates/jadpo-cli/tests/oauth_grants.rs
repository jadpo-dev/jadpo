//! OAuth grants connected, listed and disconnected the way a deployable
//! does (area 11, "OAuth grants" to "Disconnecting"; area 15, "What
//! erasure reaches"; chunk K12), on the interpreter and on compiled code,
//! over real PostgreSQL. The provider is a fake authorisation server on
//! the host's outbound seam that answers only the package's own token and
//! revocation addresses and checks what the runtime sends as RFC 6749,
//! RFC 7636 and RFC 7009 say a provider does; no network is used.
//!
//! Each property a grant's tokens are held to has its own check: the
//! `state` is kept on the server, digested, and works once, for the
//! connection and the caller's session it was started for; PKCE's S256
//! challenge is sent and its verifier proves it; the client authenticates
//! with HTTP Basic and its secret goes nowhere else; the tokens are kept
//! only sealed, bound to their connection, owner and column; nothing
//! reaches any address but the provider's token and revocation addresses,
//! and no redirect is followed; no token reaches a log, a response or an
//! address; and a disconnection, or an erasure, revokes the grant at the
//! provider, retried until it is taken.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use jadpo_host_native::{NativeHost, Runtime};
use jadpo_interp::{Prepared, Program};
use jadpo_runtime::http::{Request, Response, Worker, serve_request};
use jadpo_runtime::{Database, Executor, Host, LocalFuture, Outbound};
use jadpo_value::encoding::{to_base64, to_base64url};
use serde_json::{Value, json};

use super::provider_sign_in::{form, header};

pub(super) const AUTHORIZE: &str = "https://accounts.google.example/o/oauth2/v2/auth";
pub(super) const TOKEN: &str = "https://oauth2.google.example/token";
pub(super) const REVOKE: &str = "https://oauth2.google.example/revoke";
pub(super) const CLIENT: &str = "1077-app.apps.example";
pub(super) const SECRET: &str = "the-google-client-secret";
pub(super) const SITE: &str = "https://bookings.example";
pub(super) const GRANT_KEY: &str = "a-grant-encryption-key-of-forty-characters";
pub(super) const SESSION_KEY: &str = "a-session-signing-key-of-forty-characters";
const CALLBACK: &str = "https://bookings.example/connections/calendar/callback";

/// 2026-10-19T09:00:00Z.
pub(super) const T0: i64 = 1_792_400_400_000;
pub(super) const MINUTE: i64 = 60_000;

const ANN: &str = "00000000-0000-4000-8000-0000000000a1";
const BO: &str = "00000000-0000-4000-8000-0000000000b2";

const FILES: [(&str, &str); 14] = [
    (
        "app.jadpo",
        r#"use accounts/entities { Member }

application {
    display_name: "Bookings"
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        erasures: {
            driver: Driver.disk
            path: "/var/lib/bookings/erasures"
        }
        calendar: {
            package: GoogleCalendar.v3
            domains: [accounts]
            environment: config.calendar_environment
            credential: OAuthGrant {
                owner: Member
                client_id: config.google_client_id
                client_secret: config.google_client_secret
                scopes: ["calendar.events", "calendar.readonly"]
                return_to: "/settings/integrations"
            }
        }
    }
    grants: {
        encryption_key: config.grant_encryption_key
    }
    privacy: {
        erasure_log: {
            store: erasures
        }
    }
}

principal {
    user: {
        subject: Member.handle
        active: Member.active == true
    }
}
"#,
    ),
    (
        "config.jadpo",
        r#"config {
    database_url: PostgresUrl
    google_client_id: Text
    google_client_secret: Text {
        secret: true
    }
    grant_encryption_key: SigningKey
    session_key: SigningKey
    site: Url
    calendar_environment: ProviderEnvironment
}
"#,
    ),
    (
        "authentication.jadpo",
        r#"authentication {
    browser_session: {
        cookie: "bookings_session"
        origin: config.site
        signing_key: config.session_key
    }
    api_token: {
        signing_key: config.session_key
    }
}
"#,
    ),
    (
        "domains/accounts/entities/member.jadpo",
        r#"entity Member {
    id: Uuid
    handle: Text {
        unique: true
    }
    active: Bool
    person: true

    policy: {
        create: [Access.system]
        read: [id, Access.system]
        update: [id]
        delete: [id]
    }
}
"#,
    ),
    (
        "domains/accounts/failures/not_a_member.jadpo",
        r#"/// The caller isn't a member.
type NotAMember = Failure {
    kind: FailureKind.not_found
}
"#,
    ),
    (
        "domains/accounts/types/member_card.jadpo",
        r#"use accounts/entities { Member }

type MemberCard = Output {
    pick: [Member.id, Member.handle]
}
"#,
    ),
    (
        "domains/accounts/queries/me.jadpo",
        r#"use accounts/entities { Member }
use accounts/types { MemberCard }
use accounts/failures { NotAMember }

/// The signed-in member.
query me(user: Principal.user) fails NotAMember -> MemberCard {
    from: Member
    where: Member.id == user.id
    missing: NotAMember
}
"#,
    ),
    (
        "domains/accounts/actions/forget_me.jadpo",
        r#"use accounts/entities { Member, MemberNotFound }

/// Erases the signed-in member, and with them their grants.
action forget_me(me: Principal.user) fails MemberNotFound -> Unit {
    attempt Member.erase(me.id)
}
"#,
    ),
    (
        "domains/accounts/routes/account.jadpo",
        r#"use accounts/types { MemberCard }
use accounts/queries { me }
use accounts/actions { forget_me }

/// What a signed-in member reaches.
routes Account {
    prefix: /account
    GET / {
        output: MemberCard
        run: me(current_principal.user)
    }
    POST /forget {
        status: SuccessStatus.no_content
        run: forget_me(current_principal.user)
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
        r#"/// Google Calendar's API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://calendar.google.example"
        sandbox: "https://calendar.google.example"
    }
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
        "shared/providers/google_calendar/v3/types/new_event.jadpo",
        r#"/// An event to add.
public type NewEvent = Object {
    summary: Text {
        personal: none
    }
}
"#,
    ),
    (
        "shared/providers/google_calendar/v3/types/added_event.jadpo",
        r#"/// An event added.
public type AddedEvent = Object {
    id: Text
}
"#,
    ),
];

/// The project, in a folder of `name`'s own, migrated.
fn project(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("oauth-grants-{name}"));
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

/// A form the token address was sent, and the headers it came with.
type Exchanged = (BTreeMap<String, String>, Vec<(String, String)>);

/// A code the fake provider gave, and the challenge it was given for.
struct Consent {
    challenge: String,
    redirect_uri: String,
    /// Whether the token address gives a refresh token for it.
    refresh: bool,
}

/// The provider as the runtime reaches it: its token and revocation
/// addresses, each checking what it is sent as a provider does.
#[derive(Default)]
pub(super) struct Provider {
    consents: RefCell<BTreeMap<String, Consent>>,
    /// Every form the token address was sent, and its headers.
    pub(super) exchanged: RefCell<Vec<Exchanged>>,
    /// Every token given out, access and refresh.
    pub(super) given: RefCell<Vec<String>>,
    /// Each revocation the provider took: the token and its hint.
    pub(super) revoked: RefCell<Vec<(String, String)>>,
    /// What the revocation address answers with instead of `200`.
    pub(super) revoke_status: Cell<Option<u16>>,
    /// Every address any request went to.
    pub(super) reached: RefCell<Vec<String>>,
}

impl Provider {
    /// The client's HTTP Basic, as RFC 6749 §2.3.1 writes it.
    fn basic() -> String {
        format!(
            "Basic {}",
            to_base64(format!("{CLIENT}:{SECRET}").as_bytes())
        )
    }

    fn authenticated(headers: &[(&str, String)]) -> bool {
        headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("authorization") && *value == Self::basic()
        })
    }

    /// The person consents at the address the start gave: a code for its
    /// challenge.
    pub(super) fn consent(&self, code: &str, asked: &BTreeMap<String, String>, refresh: bool) {
        self.consents.borrow_mut().insert(
            code.to_string(),
            Consent {
                challenge: asked["code_challenge"].clone(),
                redirect_uri: asked["redirect_uri"].clone(),
                refresh,
            },
        );
    }
}

impl Outbound for Provider {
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
            let refused =
                |error: &str| Ok((400, json!({ "error": error }).to_string().into_bytes()));
            if !Self::authenticated(headers) {
                return Ok((401, br#"{"error":"invalid_client"}"#.to_vec()));
            }
            match url {
                TOKEN => {
                    self.exchanged.borrow_mut().push((
                        sent.clone(),
                        headers
                            .iter()
                            .map(|(name, value)| (name.to_string(), value.clone()))
                            .collect(),
                    ));
                    if sent.get("grant_type").map(String::as_str) != Some("authorization_code") {
                        return refused("unsupported_grant_type");
                    }
                    // A code works once (RFC 6749 §4.1.2).
                    let Some(consent) = self.consents.borrow_mut().remove(&sent["code"]) else {
                        return refused("invalid_grant");
                    };
                    // The verifier proves the start (RFC 7636 §4.6), and the
                    // address is the one consented to (RFC 6749 §4.1.3).
                    let verifier = sent.get("code_verifier").cloned().unwrap_or_default();
                    let challenge = to_base64url(&jadpo_value::hash::sha256(verifier.as_bytes()));
                    if challenge != consent.challenge
                        || sent.get("redirect_uri") != Some(&consent.redirect_uri)
                    {
                        return refused("invalid_grant");
                    }
                    let n = self.given.borrow().len();
                    let access = format!("ya29.access-{n}");
                    let refresh = format!("1//refresh-{n}");
                    self.given.borrow_mut().push(access.clone());
                    let mut body = json!({
                        "access_token": access,
                        "token_type": "Bearer",
                        "expires_in": 3599,
                        "scope": "calendar.events calendar.readonly",
                    });
                    if consent.refresh {
                        self.given.borrow_mut().push(refresh.clone());
                        body["refresh_token"] = refresh.into();
                    }
                    Ok((200, body.to_string().into_bytes()))
                }
                REVOKE => {
                    if let Some(status) = self.revoke_status.get() {
                        return Ok((status, br#"{"error":"temporarily_unavailable"}"#.to_vec()));
                    }
                    self.revoked.borrow_mut().push((
                        sent.get("token").cloned().unwrap_or_default(),
                        sent.get("token_type_hint").cloned().unwrap_or_default(),
                    ));
                    Ok((200, Vec::new()))
                }
                _ => Err(format!("no such address: {url}")),
            }
        })
    }
}

/// The native host, its clock set by the test, its outbound the fake
/// provider, and every event it logs kept.
pub(super) struct Native {
    pub(super) inner: NativeHost,
    pub(super) provider: Provider,
    pub(super) now: Cell<i64>,
    pub(super) logged: RefCell<Vec<String>>,
}

impl Host for Native {
    fn database(&self, store: &str) -> Option<&dyn Database> {
        self.inner.database(store)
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
        Some(&self.provider)
    }
    fn log(&self, event: &str, fields: serde_json::Map<String, serde_json::Value>) {
        self.logged
            .borrow_mut()
            .push(format!("{event} {}", Value::Object(fields)));
    }
}

/// The settings a deployment gives.
pub(super) fn variables() -> BTreeMap<String, String> {
    let mut variables = BTreeMap::new();
    for (name, value) in [
        ("DATABASE_URL", "postgresql://fixture@127.0.0.1:5432/local"),
        ("GOOGLE_CLIENT_ID", CLIENT),
        ("GOOGLE_CLIENT_SECRET", SECRET),
        ("GRANT_ENCRYPTION_KEY", GRANT_KEY),
        ("SESSION_KEY", SESSION_KEY),
        ("SITE", SITE),
        ("CALENDAR_ENVIRONMENT", "sandbox"),
    ] {
        variables.insert(name.to_string(), value.to_string());
    }
    variables
}

/// The compiled executor on `program`'s plan, as generated code holds it:
/// the grant routes are the runtime's own, so no callable is given.
pub(super) fn compiled(
    program: &Program,
    values: &jadpo_runtime::config::ConfigValues,
) -> jadpo_runtime::compiled::Program {
    use jadpo_runtime::compiled::{Code, Shared};
    let bytes = program
        .plan()
        .runtime()
        .encode_deployable()
        .expect("the plan's bytes");
    let code: &'static Code = Box::leak(Box::new(Code {
        plan: Box::leak(bytes.into_boxed_slice()),
        places: &[],
        callable: |_| None,
        row: |_, _| None,
        routes: |_| None,
        shared: Box::leak(Box::new(Shared::new())),
    }));
    jadpo_runtime::compiled::Program::new(code)
        .expect("the plan decodes")
        .with_config(values)
}

/// What a grant's sealed token opens to, with the key the deployment
/// gives, bound to `connection`, `owner` and `column`; `None` when it
/// doesn't open there.
fn opened(sealed: &[u8], owner: &str, column: &str) -> Option<String> {
    let ring = jadpo_value::crypto::KeyRing::from_signing_text(GRANT_KEY, None)
        .derived("jadpo grant encryption key v1")
        .expect("a ring");
    let context = format!("jadpo_grants.{column}:calendar {owner}");
    jadpo_value::crypto::decrypt(sealed, &ring, &context)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
}

/// The bytes column `column` of every row of `table`, in `id` order.
fn sealed(url: &str, table: &str, column: &str) -> Vec<Vec<u8>> {
    let store = jadpo_host_native::postgres(url).expect("a store");
    let runtime = Runtime::new().expect("a runtime");
    runtime.block_on(async {
        let mut transaction = store.begin().await.expect("begun");
        let rows = transaction
            .query(
                &format!("SELECT \"{column}\" FROM \"{table}\" ORDER BY \"id\""),
                &[],
            )
            .await
            .expect("queried");
        transaction.commit().await.expect("committed");
        rows.into_iter()
            .filter_map(|row| match row.into_iter().next() {
                Some(jadpo_std::SqlValue::Bytes(bytes)) => Some(bytes),
                _ => None,
            })
            .collect()
    })
}

#[test]
fn a_grant_is_connected_listed_and_disconnected_on_the_interpreter() {
    if !jadpo_test::live() {
        return;
    }
    connects_lists_and_disconnects("interpreted", false);
}

#[test]
fn a_grant_is_connected_listed_and_disconnected_compiled() {
    if !jadpo_test::live() {
        return;
    }
    connects_lists_and_disconnects("compiled", true);
}

/// The whole of connecting and disconnecting, run by the interpreter or,
/// with `compiled_too`, by compiled code from the plan's canonical bytes.
fn connects_lists_and_disconnects(name: &str, compiled_too: bool) {
    let root = project(name);
    let loaded = jadpo_db::load(&root);
    let prepared = Prepared::load(&loaded.db, loaded.project).expect("checks");
    let server = jadpo_test::database::server().expect("server");
    let url = server
        .create_database(&format!("oauth_grants_{name}"))
        .expect("database");
    super::deployable::apply(&url, &super::deployable::migrations(&root));
    let store = jadpo_host_native::postgres(&url).expect("store");
    let host = Native {
        inner: NativeHost::new().with_store("main", store),
        provider: Provider::default(),
        now: Cell::new(T0),
        logged: RefCell::default(),
    };
    let config = prepared
        .config(
            &variables(),
            jadpo_runtime::config::Mode::Environment,
            &|bytes| host.random(bytes),
        )
        .expect("config");
    let program = Program::new(prepared).with_config(&config);
    let made = compiled_too.then(|| compiled(&program, &config));
    let executor: &dyn Executor = match &made {
        Some(made) => made,
        None => &program,
    };
    let app = executor.plan().app();
    let runtime = Runtime::new().expect("runtime");
    let worker = Worker::default();
    let send = |request: Request| -> Response {
        runtime.block_on(serve_request(&app, executor, &host, &worker, &request))
    };
    // Ann and Bo are members, each signed in with an API token.
    let ann_token = "a1".repeat(32);
    let bo_token = "b2".repeat(32);
    super::deployable::rows(
        &url,
        &format!(
            "WITH m AS (INSERT INTO \"member\" (\"id\", \"handle\", \"active\") VALUES ('{ANN}', 'ann', true), ('{BO}', 'bo', true) RETURNING 1) INSERT INTO \"jadpo_sessions\" (\"id\", \"principal_id\", \"verifier\", \"started_at\", \"ends_at\") VALUES ('00000000-0000-4000-8000-00000000c0a1', '{ANN}', '{}', TIMESTAMPTZ '2026-10-19 08:00:00+00', TIMESTAMPTZ '2026-11-19 08:00:00+00'), ('00000000-0000-4000-8000-00000000c0b2', '{BO}', '{}', TIMESTAMPTZ '2026-10-19 08:00:00+00', TIMESTAMPTZ '2026-11-19 08:00:00+00') RETURNING 1",
            jadpo_runtime::http::identity::verifier(&format!("jadpo_token_{ann_token}")),
            jadpo_runtime::http::identity::verifier(&format!("jadpo_token_{bo_token}")),
        ),
    );
    let post = |path: &str, token: Option<&str>, body: Value| {
        let mut headers = vec![("content-type".to_string(), "application/json".to_string())];
        if let Some(token) = token {
            headers.push((
                "authorization".to_string(),
                format!("Bearer jadpo_token_{token}"),
            ));
        }
        send(Request {
            method: "POST".into(),
            path: path.into(),
            headers,
            body: body.to_string().into_bytes(),
            ..Request::default()
        })
    };
    let start = |token: Option<&str>, owner: &str| {
        post(
            "/connections/calendar/start",
            token,
            json!({ "owner": owner }),
        )
    };
    let callback = |query: &str| {
        send(Request {
            method: "GET".into(),
            path: "/connections/calendar/callback".into(),
            query: Some(query.to_string()),
            ..Request::default()
        })
    };
    let begin = |token: &str, owner: &str| -> BTreeMap<String, String> {
        let started = start(Some(token), owner);
        assert_eq!(
            started.status,
            200,
            "{:?}",
            String::from_utf8_lossy(&started.body)
        );
        let answer: Value = serde_json::from_slice(&started.body).expect("JSON");
        let address = answer["address"].as_str().expect("an address").to_string();
        let (at, query) = address.split_once('?').expect("a query");
        assert_eq!(at, AUTHORIZE);
        form(query)
    };
    let location = |response: &Response| header(response, "location").join(",");
    let grants = || {
        super::deployable::rows(
            &url,
            "SELECT \"connection\", \"owner\"::text, \"scopes\", (\"refresh_token\" IS NOT NULL)::text, (extract(epoch from \"expires_at\" - \"connected_at\"))::bigint::text FROM \"jadpo_grants\" ORDER BY \"owner\"",
        )
    };

    // Starting needs a signed-in caller, who may update the owner's record.
    let anonymous = start(None, ANN);
    assert_eq!(anonymous.status, 401, "{:?}", anonymous.code);
    let not_hers = start(Some(&ann_token), BO);
    assert_eq!(
        (not_hers.status, not_hers.code.as_deref()),
        (403, Some("not_permitted"))
    );
    let nobody = start(Some(&ann_token), "00000000-0000-4000-8000-0000000000ff");
    assert_eq!(
        (nobody.status, nobody.code.as_deref()),
        (403, Some("not_permitted"))
    );
    let unread = post(
        "/connections/calendar/start",
        Some(&ann_token),
        json!({ "owner": ANN, "return_to": "https://elsewhere.example" }),
    );
    assert_eq!(unread.status, 400, "{:?}", unread.code);
    assert_eq!(
        super::deployable::count(&url, "\"jadpo_grant_starts\""),
        0,
        "a refused start keeps nothing"
    );

    // The start: the provider's consent address, asking for the
    // connection's scopes, with a state and an S256 challenge, its own
    // `access_type=offline` kept, and never the client's secret.
    let asked = begin(&ann_token, ANN);
    assert_eq!(asked["response_type"], "code");
    assert_eq!(asked["client_id"], CLIENT);
    assert_eq!(asked["redirect_uri"], CALLBACK);
    assert_eq!(asked["scope"], "calendar.events calendar.readonly");
    assert_eq!(asked["code_challenge_method"], "S256");
    assert_eq!(asked["access_type"], "offline");
    assert_eq!(asked["state"].len(), 64, "32 random bytes");
    assert_eq!(asked["code_challenge"].len(), 43, "SHA-256, Base64url");
    assert!(!asked.contains_key("client_secret"), "{asked:?}");
    // The state is kept on the server only as its digest, and the PKCE
    // verifier only sealed.
    let kept = super::deployable::rows(
        &url,
        "SELECT \"state\", \"owner\"::text, \"session\"::text FROM \"jadpo_grant_starts\"",
    );
    assert_eq!(kept.len(), 1);
    assert_ne!(kept[0][0], asked["state"]);
    assert_eq!(
        kept[0][0],
        jadpo_runtime::http::identity::verifier(&asked["state"])
    );
    assert_eq!(kept[0][1], ANN);
    assert_eq!(
        kept[0][2], "00000000-0000-4000-8000-00000000c0a1",
        "bound to Ann's token"
    );

    // A state the server never gave, or none, connects nothing.
    let forged = callback(&format!("code=c-0&state={}", "f0".repeat(32)));
    assert_eq!(
        location(&forged),
        "/settings/integrations?error=grant_failed"
    );
    let stateless = callback("code=c-0");
    assert_eq!(
        location(&stateless),
        "/settings/integrations?error=grant_failed"
    );

    // The owner consents: the callback exchanges the code with the
    // verifier, the client authenticating with HTTP Basic, and keeps the
    // grant.
    host.provider.consent("c-1", &asked, true);
    let connected = callback(&format!("code=c-1&state={}", asked["state"]));
    assert_eq!(connected.status, 303, "{:?}", connected.code);
    assert_eq!(location(&connected), "/settings/integrations");
    assert_eq!(header(&connected, "referrer-policy"), ["no-referrer"]);
    assert_eq!(header(&connected, "cache-control"), ["no-store"]);
    let (exchanged, sent_headers) = host
        .provider
        .exchanged
        .borrow()
        .last()
        .cloned()
        .expect("an exchange");
    assert_eq!(exchanged["redirect_uri"], CALLBACK);
    assert_eq!(
        to_base64url(&jadpo_value::hash::sha256(
            exchanged["code_verifier"].as_bytes()
        )),
        asked["code_challenge"]
    );
    assert!(!exchanged.contains_key("client_secret"), "{exchanged:?}");
    assert!(!exchanged.contains_key("client_id"), "{exchanged:?}");
    assert!(
        sent_headers
            .iter()
            .any(|(name, value)| name == "authorization" && *value == Provider::basic())
    );

    // Listed: one grant, Ann's, with the scopes granted, a refresh token
    // and when its access token expires.
    assert_eq!(
        grants(),
        [[
            "calendar".to_string(),
            ANN.to_string(),
            "calendar.events calendar.readonly".to_string(),
            "true".to_string(),
            "3599".to_string()
        ]]
    );
    assert_eq!(super::deployable::count(&url, "\"jadpo_grant_starts\""), 0);
    // Its tokens are kept only sealed: no token's text is in any table, and
    // each opens only as its own column of its own connection and owner.
    let dumped = super::deployable::rows(
        &url,
        "SELECT string_agg(t::text, ' ') FROM (SELECT * FROM \"jadpo_grants\") t UNION ALL SELECT string_agg(t::text, ' ') FROM (SELECT * FROM \"jadpo_grant_starts\") t",
    );
    let dumped = format!("{dumped:?}");
    for given in host.provider.given.borrow().iter() {
        assert!(!dumped.contains(given.as_str()), "{dumped}");
        let hex: String = given.bytes().map(|b| format!("{b:02x}")).collect();
        assert!(!dumped.contains(&hex), "{dumped}");
    }
    assert!(!dumped.contains(SECRET), "{dumped}");
    let access = sealed(&url, "jadpo_grants", "access_token");
    let refresh = sealed(&url, "jadpo_grants", "refresh_token");
    assert_eq!(
        opened(&access[0], ANN, "access_token").as_deref(),
        Some("ya29.access-0")
    );
    assert_eq!(
        opened(&refresh[0], ANN, "refresh_token").as_deref(),
        Some("1//refresh-0")
    );
    assert_eq!(
        opened(&access[0], BO, "access_token"),
        None,
        "bound to its owner"
    );
    assert_eq!(
        opened(&access[0], ANN, "refresh_token"),
        None,
        "bound to its column"
    );

    // The same consent again: its state worked once.
    let replayed = callback(&format!("code=c-1&state={}", asked["state"]));
    assert_eq!(
        location(&replayed),
        "/settings/integrations?error=grant_failed"
    );

    // The owner says no at the provider.
    let declined = begin(&ann_token, ANN);
    let said_no = callback(&format!("error=access_denied&state={}", declined["state"]));
    assert_eq!(
        location(&said_no),
        "/settings/integrations?error=grant_declined"
    );

    // A consent ten minutes old has expired.
    let late = begin(&ann_token, ANN);
    host.provider.consent("c-late", &late, true);
    host.now.set(T0 + 11 * MINUTE);
    let expired = callback(&format!("code=c-late&state={}", late["state"]));
    assert_eq!(
        location(&expired),
        "/settings/integrations?error=grant_failed"
    );

    // A consent started from a session that has since ended completes for
    // no one.
    let bos = begin(&bo_token, BO);
    host.provider.consent("c-bo", &bos, true);
    super::deployable::rows(
        &url,
        "UPDATE \"jadpo_sessions\" SET \"ends_at\" = TIMESTAMPTZ '2026-10-19 09:05:00+00' WHERE \"principal_id\" = '00000000-0000-4000-8000-0000000000b2' RETURNING 1",
    );
    let ended = callback(&format!("code=c-bo&state={}", bos["state"]));
    assert_eq!(
        location(&ended),
        "/settings/integrations?error=grant_failed"
    );

    // A provider that refuses the code connects nothing.
    let refused = begin(&ann_token, ANN);
    let wrong = callback(&format!("code=not-a-code&state={}", refused["state"]));
    assert_eq!(
        location(&wrong),
        "/settings/integrations?error=grant_failed"
    );

    // Connecting again with no refresh token in the answer keeps the one
    // given before.
    let again = begin(&ann_token, ANN);
    host.provider.consent("c-2", &again, false);
    let reconnected = callback(&format!("code=c-2&state={}", again["state"]));
    assert_eq!(location(&reconnected), "/settings/integrations");
    assert_eq!(grants().len(), 1);
    let access = sealed(&url, "jadpo_grants", "access_token");
    let refresh = sealed(&url, "jadpo_grants", "refresh_token");
    assert_eq!(
        opened(&access[0], ANN, "access_token").as_deref(),
        Some("ya29.access-2")
    );
    assert_eq!(
        opened(&refresh[0], ANN, "refresh_token").as_deref(),
        Some("1//refresh-0")
    );

    // Disconnecting needs the same update grant; Ann's own deletes her
    // grant and revokes its refresh token at the provider at once.
    let bo_back = "b3".repeat(32);
    super::deployable::rows(
        &url,
        &format!(
            "INSERT INTO \"jadpo_sessions\" (\"id\", \"principal_id\", \"verifier\", \"started_at\", \"ends_at\") VALUES ('00000000-0000-4000-8000-00000000c0b3', '{BO}', '{}', TIMESTAMPTZ '2026-10-19 08:00:00+00', TIMESTAMPTZ '2026-11-19 08:00:00+00') RETURNING 1",
            jadpo_runtime::http::identity::verifier(&format!("jadpo_token_{bo_back}")),
        ),
    );
    let not_his = post(
        "/connections/calendar/disconnect",
        Some(&bo_back),
        json!({ "owner": ANN }),
    );
    assert_eq!(
        (not_his.status, not_his.code.as_deref()),
        (403, Some("not_permitted"))
    );
    assert_eq!(grants().len(), 1);
    let disconnected = post(
        "/connections/calendar/disconnect",
        Some(&ann_token),
        json!({ "owner": ANN }),
    );
    assert_eq!(disconnected.status, 204, "{:?}", disconnected.code);
    assert!(grants().is_empty());
    assert_eq!(
        host.provider.revoked.borrow().clone(),
        [("1//refresh-0".to_string(), "refresh_token".to_string())]
    );
    assert_eq!(
        super::deployable::count(&url, "\"jadpo_grant_revocations\""),
        0
    );
    // Disconnecting what isn't connected leaves it so.
    let twice = post(
        "/connections/calendar/disconnect",
        Some(&ann_token),
        json!({ "owner": ANN }),
    );
    assert_eq!(twice.status, 204);

    // A provider that can't take a revocation yet: the grant is gone at
    // once, and its revocation waits, sealed, for the tick.
    let third = begin(&ann_token, ANN);
    host.provider.consent("c-3", &third, true);
    assert_eq!(
        location(&callback(&format!("code=c-3&state={}", third["state"]))),
        "/settings/integrations"
    );
    host.provider.revoke_status.set(Some(503));
    let waiting = post(
        "/connections/calendar/disconnect",
        Some(&ann_token),
        json!({ "owner": ANN }),
    );
    assert_eq!(waiting.status, 204);
    assert!(grants().is_empty());
    assert_eq!(
        super::deployable::rows(
            &url,
            "SELECT \"attempts\"::text FROM \"jadpo_grant_revocations\""
        ),
        [["1"]]
    );
    let started = executor.started().expect("started");
    let grants_plan = app
        .table
        .identity
        .as_ref()
        .and_then(|identity| identity.grants.as_ref())
        .expect("the grants plan");
    // Not due yet; then due, and taken.
    let early = runtime
        .block_on(jadpo_runtime::http::grants::revoke_due(
            &host,
            grants_plan,
            &started,
            host.now.get(),
        ))
        .expect("revoked");
    assert_eq!(early, Default::default());
    host.provider.revoke_status.set(None);
    host.now.set(host.now.get() + 5 * MINUTE);
    let taken = runtime
        .block_on(jadpo_runtime::http::grants::revoke_due(
            &host,
            grants_plan,
            &started,
            host.now.get(),
        ))
        .expect("revoked");
    assert_eq!(taken.revoked, 1, "{taken:?}");
    assert_eq!(
        super::deployable::count(&url, "\"jadpo_grant_revocations\""),
        0
    );
    assert_eq!(
        host.provider.revoked.borrow().last().cloned(),
        Some(("1//refresh-3".to_string(), "refresh_token".to_string()))
    );

    // Nothing but the provider's token and revocation addresses was
    // reached, and no token, secret or state is in any event logged or any
    // answer given.
    assert!(
        host.provider
            .reached
            .borrow()
            .iter()
            .all(|at| [TOKEN, REVOKE].contains(&at.as_str())),
        "{:?}",
        host.provider.reached.borrow()
    );
    let logged = host.logged.borrow().join("\n");
    assert!(logged.contains("grant.revocation_failed"), "{logged}");
    for given in host.provider.given.borrow().iter() {
        assert!(!logged.contains(given.as_str()), "{logged}");
    }
    assert!(!logged.contains(SECRET), "{logged}");
    assert!(!logged.contains(GRANT_KEY), "{logged}");
    assert!(!logged.contains(&asked["state"]), "{logged}");
    for answer in [&connected, &disconnected, &forged, &said_no] {
        let text = format!("{answer:?}");
        for given in host.provider.given.borrow().iter() {
            assert!(!text.contains(given.as_str()), "{text}");
        }
        assert!(!text.contains(SECRET), "{text}");
    }
}

/// Erasing a member deletes their grant in the erasure's own statement and
/// revokes it at the provider once it commits (area 15, "What erasure
/// reaches"). The erasure is an action the app wrote, so it runs on the
/// interpreter; the statement is the plan's, the same compiled.
#[test]
fn erasing_an_owner_deletes_and_revokes_their_grant() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("erasure");
    let loaded = jadpo_db::load(&root);
    let prepared = Prepared::load(&loaded.db, loaded.project).expect("checks");
    let server = jadpo_test::database::server().expect("server");
    let url = server
        .create_database("oauth_grants_erasure")
        .expect("database");
    super::deployable::apply(&url, &super::deployable::migrations(&root));
    let store = jadpo_host_native::postgres(&url).expect("store");
    let host = Native {
        inner: NativeHost::new().with_store("main", store),
        provider: Provider::default(),
        now: Cell::new(T0),
        logged: RefCell::default(),
    };
    let config = prepared
        .config(
            &variables(),
            jadpo_runtime::config::Mode::Environment,
            &|bytes| host.random(bytes),
        )
        .expect("config");
    let program = Program::new(prepared).with_config(&config);
    let app = program.app();
    let runtime = Runtime::new().expect("runtime");
    let worker = Worker::default();
    let send = |request: Request| -> Response {
        runtime.block_on(serve_request(&app, &program, &host, &worker, &request))
    };
    let token = "a1".repeat(32);
    super::deployable::rows(
        &url,
        &format!(
            "WITH m AS (INSERT INTO \"member\" (\"id\", \"handle\", \"active\") VALUES ('{ANN}', 'ann', true) RETURNING 1) INSERT INTO \"jadpo_sessions\" (\"id\", \"principal_id\", \"verifier\", \"started_at\", \"ends_at\") VALUES ('00000000-0000-4000-8000-00000000c0a1', '{ANN}', '{}', TIMESTAMPTZ '2026-10-19 08:00:00+00', TIMESTAMPTZ '2026-11-19 08:00:00+00') RETURNING 1",
            jadpo_runtime::http::identity::verifier(&format!("jadpo_token_{token}")),
        ),
    );
    let post = |path: &str, body: &str| {
        send(Request {
            method: "POST".into(),
            path: path.into(),
            headers: vec![
                ("content-type".to_string(), "application/json".to_string()),
                (
                    "authorization".to_string(),
                    format!("Bearer jadpo_token_{token}"),
                ),
            ],
            body: body.as_bytes().to_vec(),
            ..Request::default()
        })
    };
    let started = post(
        "/connections/calendar/start",
        &json!({ "owner": ANN }).to_string(),
    );
    assert_eq!(started.status, 200);
    let answer: Value = serde_json::from_slice(&started.body).expect("JSON");
    let asked = form(
        answer["address"]
            .as_str()
            .expect("address")
            .split_once('?')
            .expect("query")
            .1,
    );
    host.provider.consent("c-1", &asked, true);
    let connected = send(Request {
        method: "GET".into(),
        path: "/connections/calendar/callback".into(),
        query: Some(format!("code=c-1&state={}", asked["state"])),
        ..Request::default()
    });
    assert_eq!(header(&connected, "location"), ["/settings/integrations"]);
    assert_eq!(super::deployable::count(&url, "\"jadpo_grants\""), 1);

    // Ann erases herself: her grant goes in the erasure's statement, kept
    // sealed only until the provider takes its revocation.
    let erased = post("/account/forget", "");
    assert_eq!(erased.status, 204, "{:?}", erased.code);
    assert_eq!(super::deployable::count(&url, "\"jadpo_grants\""), 0);
    assert_eq!(super::deployable::count(&url, "\"member\""), 0);
    assert_eq!(
        super::deployable::rows(
            &url,
            "SELECT \"connection\", \"owner\"::text FROM \"jadpo_grant_revocations\""
        ),
        [["calendar".to_string(), ANN.to_string()]]
    );
    let ticked = runtime.block_on(jadpo_runtime::schedules::tick(
        &program,
        &host,
        host.now.get(),
    ));
    assert_eq!(
        ticked.revoked.map(|revoked| revoked.revoked),
        Some(1),
        "{:?}",
        ticked.problems
    );
    assert_eq!(
        super::deployable::count(&url, "\"jadpo_grant_revocations\""),
        0
    );
    assert_eq!(
        host.provider.revoked.borrow().clone(),
        [("1//refresh-0".to_string(), "refresh_token".to_string())]
    );
}
