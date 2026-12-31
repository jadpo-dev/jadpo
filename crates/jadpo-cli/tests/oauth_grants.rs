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
//! connection and the caller's session it was started for; a consent
//! completes only for the caller who started it, in the browser that
//! started it or by the same API token posting the completion code, so a
//! consent link one member starts and another follows connects nothing;
//! PKCE's S256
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
/// The cookie binding a start to the browser that made it.
const BINDING: &str = "__Host-bookings_session_grant";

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
        font: None,
        script: None,
        map: None,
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
    // A start made with an API token completes only once that token posts
    // the completion code the callback's redirect gives.
    let complete = |token: &str, completion: &str| {
        post(
            "/connections/calendar/complete",
            Some(token),
            json!({ "completion": completion }),
        )
    };
    let completion_of = |response: &Response| -> String {
        let at = location(response);
        at.strip_prefix("/settings/integrations?completion=")
            .unwrap_or_else(|| panic!("a completion code: {at}"))
            .to_string()
    };
    let connect = |token: &str, asked: &BTreeMap<String, String>, code: &str| -> Response {
        let back = callback(&format!("code={code}&state={}", asked["state"]));
        assert_eq!(back.status, 303, "{:?}", back.code);
        complete(token, &completion_of(&back))
    };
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
        "SELECT \"state\", \"owner\"::text, \"session\"::text, coalesce(\"binding\", 'none'), \"caller\" FROM \"jadpo_grant_starts\"",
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
    assert_eq!(kept[0][3], "none", "an API token's start sets no cookie");
    assert_eq!(kept[0][4], format!("user \"{ANN}\""), "and Ann started it");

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

    // The owner consents. The start was made with an API token, so the
    // callback exchanges nothing and keeps nothing yet: it redirects with a
    // completion code, which it keeps only as its digest, beside the
    // provider's code sealed.
    host.provider.consent("c-1", &asked, true);
    let connected = callback(&format!("code=c-1&state={}", asked["state"]));
    assert_eq!(connected.status, 303, "{:?}", connected.code);
    let completion = completion_of(&connected);
    assert_eq!(completion.len(), 64, "32 random bytes");
    assert_eq!(header(&connected, "referrer-policy"), ["no-referrer"]);
    assert_eq!(header(&connected, "cache-control"), ["no-store"]);
    assert!(host.provider.exchanged.borrow().is_empty());
    assert!(grants().is_empty());
    assert_eq!(super::deployable::count(&url, "\"jadpo_grant_starts\""), 0);
    let waiting = super::deployable::rows(
        &url,
        "SELECT \"completion\", \"owner\"::text, \"session\"::text, \"caller\", encode(\"code\", 'escape') FROM \"jadpo_grant_completions\"",
    );
    assert_eq!(waiting.len(), 1);
    assert_eq!(
        waiting[0][0],
        jadpo_runtime::http::identity::verifier(&completion)
    );
    assert_eq!(waiting[0][1], ANN);
    assert_eq!(waiting[0][2], "00000000-0000-4000-8000-00000000c0a1");
    assert_eq!(waiting[0][3], format!("user \"{ANN}\""));
    assert!(!waiting[0][4].contains("c-1"), "the code is kept sealed");
    // Completing needs a signed-in caller; Ann's token posts the code, and
    // the code is exchanged with the verifier, the client authenticating
    // with HTTP Basic, and the grant kept.
    let unsigned = post(
        "/connections/calendar/complete",
        None,
        json!({ "completion": completion }),
    );
    assert_eq!(unsigned.status, 401, "{:?}", unsigned.code);
    let completed = complete(&ann_token, &completion);
    assert_eq!(completed.status, 204, "{:?}", completed.code);
    assert_eq!(header(&completed, "cache-control"), ["no-store"]);
    assert_eq!(
        super::deployable::count(&url, "\"jadpo_grant_completions\""),
        0
    );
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
        "SELECT string_agg(t::text, ' ') FROM (SELECT * FROM \"jadpo_grants\") t UNION ALL SELECT string_agg(t::text, ' ') FROM (SELECT * FROM \"jadpo_grant_starts\") t UNION ALL SELECT string_agg(t::text, ' ') FROM (SELECT * FROM \"jadpo_grant_completions\") t",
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

    // The same consent again: its state worked once, and so did its
    // completion code.
    let replayed = callback(&format!("code=c-1&state={}", asked["state"]));
    assert_eq!(
        location(&replayed),
        "/settings/integrations?error=grant_failed"
    );
    let twice = complete(&ann_token, &completion);
    assert_eq!(
        (twice.status, twice.code.as_deref()),
        (403, Some("grant_failed"))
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
    let wrong = connect(&ann_token, &refused, "not-a-code");
    assert_eq!(
        (wrong.status, wrong.code.as_deref()),
        (403, Some("grant_failed"))
    );

    // Connecting again with no refresh token in the answer keeps the one
    // given before.
    let again = begin(&ann_token, ANN);
    host.provider.consent("c-2", &again, false);
    let reconnected = connect(&ann_token, &again, "c-2");
    assert_eq!(reconnected.status, 204, "{:?}", reconnected.code);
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
    assert_eq!(connect(&ann_token, &third, "c-3").status, 204);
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
    for answer in [&connected, &completed, &disconnected, &forged, &said_no] {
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
    let back = send(Request {
        method: "GET".into(),
        path: "/connections/calendar/callback".into(),
        query: Some(format!("code=c-1&state={}", asked["state"])),
        ..Request::default()
    });
    let completion = header(&back, "location").join(",");
    let completion = completion
        .strip_prefix("/settings/integrations?completion=")
        .expect("a completion code");
    let connected = post(
        "/connections/calendar/complete",
        &json!({ "completion": completion }).to_string(),
    );
    assert_eq!(connected.status, 204, "{:?}", connected.code);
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

/// A consent completes only for the caller who started it (area 11,
/// "Connecting"). Bo starting a connection for Bo's own record and sending
/// its consent address to Ann connects nothing when Ann follows it: a
/// start made in Bo's browser refuses a browser without its binding
/// cookie, and one made with Bo's API token waits for that token to post
/// the completion code, which only the browser that came back holds. Ann's
/// grant is never kept under Bo's record, and the provider is never asked
/// for tokens. The start and completion are the runtime's own, the same
/// compiled, so this runs on the interpreter.
#[test]
fn a_consent_completes_only_for_the_caller_who_started_it() {
    if !jadpo_test::live() {
        return;
    }
    let root = project("bound");
    let loaded = jadpo_db::load(&root);
    let prepared = Prepared::load(&loaded.db, loaded.project).expect("checks");
    let server = jadpo_test::database::server().expect("server");
    let url = server
        .create_database("oauth_grants_bound")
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
    // Ann and Bo each have a browser session and an API token; Bo has a
    // second API token.
    let browser = |n: &str| (n.repeat(32), format!("c{n}d").repeat(16));
    let (ann_session, ann_csrf) = browser("a1");
    let (bo_session, bo_csrf) = browser("b2");
    let ann_token = "a3".repeat(32);
    let bo_token = "b4".repeat(32);
    let bo_other = "b5".repeat(32);
    let verifier = jadpo_runtime::http::identity::verifier;
    let token_row = |id: &str, owner: &str, token: &str| {
        format!(
            "('{id}', '{owner}', '{}', NULL, TIMESTAMPTZ '2026-10-19 08:00:00+00', TIMESTAMPTZ '2026-11-19 08:00:00+00')",
            verifier(&format!("jadpo_token_{token}"))
        )
    };
    let browser_row = |id: &str, owner: &str, session: &str, csrf: &str| {
        format!(
            "('{id}', '{owner}', '{}', '{}', TIMESTAMPTZ '2026-10-19 08:00:00+00', TIMESTAMPTZ '2026-11-19 08:00:00+00')",
            verifier(session),
            verifier(csrf)
        )
    };
    super::deployable::rows(
        &url,
        &format!(
            "WITH m AS (INSERT INTO \"member\" (\"id\", \"handle\", \"active\") VALUES ('{ANN}', 'ann', true), ('{BO}', 'bo', true) RETURNING 1) INSERT INTO \"jadpo_sessions\" (\"id\", \"principal_id\", \"verifier\", \"csrf_verifier\", \"started_at\", \"ends_at\") VALUES {}, {}, {}, {}, {} RETURNING 1",
            browser_row(
                "00000000-0000-4000-8000-00000000c0a1",
                ANN,
                &ann_session,
                &ann_csrf
            ),
            browser_row(
                "00000000-0000-4000-8000-00000000c0b2",
                BO,
                &bo_session,
                &bo_csrf
            ),
            token_row("00000000-0000-4000-8000-00000000c1a3", ANN, &ann_token),
            token_row("00000000-0000-4000-8000-00000000c1b4", BO, &bo_token),
            token_row("00000000-0000-4000-8000-00000000c1b5", BO, &bo_other),
        ),
    );
    let json_post = |path: &str, mut headers: Vec<(String, String)>, body: Value| {
        headers.push(("content-type".to_string(), "application/json".to_string()));
        send(Request {
            method: "POST".into(),
            path: path.into(),
            headers,
            body: body.to_string().into_bytes(),
            ..Request::default()
        })
    };
    // A request from a member's browser: their session's cookie, its CSRF
    // token and the site's origin, with the binding cookie it holds.
    let from_browser = |(session, csrf): (&str, &str), binding: Option<&str>| {
        let mut cookie = format!("bookings_session={session}");
        if let Some(binding) = binding {
            cookie.push_str(&format!("; {BINDING}={binding}"));
        }
        vec![
            ("cookie".to_string(), cookie),
            ("origin".to_string(), SITE.to_string()),
            ("x-jadpo-csrf".to_string(), csrf.to_string()),
        ]
    };
    let with_token = |token: &str| {
        vec![(
            "authorization".to_string(),
            format!("Bearer jadpo_token_{token}"),
        )]
    };
    let ann = (ann_session.as_str(), ann_csrf.as_str());
    let bo = (bo_session.as_str(), bo_csrf.as_str());
    // A start: the consent address's query, and the binding cookie set.
    let begin = |headers: Vec<(String, String)>, owner: &str| {
        let started = json_post(
            "/connections/calendar/start",
            headers,
            json!({ "owner": owner }),
        );
        assert_eq!(
            started.status,
            200,
            "{:?}",
            String::from_utf8_lossy(&started.body)
        );
        let answer: Value = serde_json::from_slice(&started.body).expect("JSON");
        let address = answer["address"].as_str().expect("an address").to_string();
        let asked = form(address.split_once('?').expect("a query").1);
        // The browser session's own cookie may be renewed beside it.
        let set: Vec<String> = header(&started, "set-cookie")
            .into_iter()
            .filter(|cookie| cookie.starts_with(BINDING))
            .map(str::to_string)
            .collect();
        (asked, set)
    };
    let bound = |set: &[String]| -> String {
        let [cookie] = set else {
            panic!("one binding cookie: {set:?}")
        };
        let (pair, attributes) = cookie.split_once("; ").expect("attributes");
        assert_eq!(
            attributes,
            "Path=/; Max-Age=600; HttpOnly; Secure; SameSite=Lax"
        );
        let value = pair
            .strip_prefix(&format!("{BINDING}="))
            .unwrap_or_else(|| panic!("the binding cookie: {cookie}"));
        assert_eq!(value.len(), 64, "32 random bytes");
        value.to_string()
    };
    // The provider sends a browser back, holding `binding` when it does.
    let callback = |code: &str, asked: &BTreeMap<String, String>, binding: Option<&str>| {
        let mut headers = Vec::new();
        if let Some(binding) = binding {
            headers.push(("cookie".to_string(), format!("{BINDING}={binding}")));
        }
        send(Request {
            method: "GET".into(),
            path: "/connections/calendar/callback".into(),
            query: Some(format!("code={code}&state={}", asked["state"])),
            headers,
            ..Request::default()
        })
    };
    let complete = |headers: Vec<(String, String)>, completion: &str| {
        json_post(
            "/connections/calendar/complete",
            headers,
            json!({ "completion": completion }),
        )
    };
    let location = |response: &Response| header(response, "location").join(",");
    let completion_of = |response: &Response| -> String {
        let at = location(response);
        at.strip_prefix("/settings/integrations?completion=")
            .unwrap_or_else(|| panic!("a completion code: {at}"))
            .to_string()
    };
    let owners = || {
        super::deployable::rows(
            &url,
            "SELECT \"owner\"::text FROM \"jadpo_grants\" ORDER BY \"owner\"",
        )
        .into_iter()
        .map(|row| row[0].clone())
        .collect::<Vec<_>>()
    };
    let exchanges = || host.provider.exchanged.borrow().len();
    let refused = |response: &Response| (response.status, response.code.clone());
    let grant_failed = (403, Some("grant_failed".to_string()));

    // Ann connects in Ann's own browser: the start sets the binding
    // cookie, kept on the server only as its digest, and the callback that
    // brings it back keeps Ann's grant.
    let (asked, set) = begin(from_browser(ann, None), ANN);
    let ann_binding = bound(&set);
    let kept = super::deployable::rows(&url, "SELECT \"binding\" FROM \"jadpo_grant_starts\"");
    assert_eq!(kept, [[verifier(&ann_binding)]]);
    host.provider.consent("a-1", &asked, true);
    let connected = callback("a-1", &asked, Some(&ann_binding));
    assert_eq!(connected.status, 303, "{:?}", connected.code);
    assert_eq!(location(&connected), "/settings/integrations");
    assert_eq!(owners(), [ANN]);
    assert_eq!(exchanges(), 1);

    // Bo starts connecting Bo's own record in Bo's browser and sends Ann
    // the consent address. Ann consents, and Ann's browser comes back without
    // Bo's binding cookie: refused, nothing exchanged and nothing kept,
    // and the start used up, so Bo's own browser can't take it after.
    let (lure, set) = begin(from_browser(bo, None), BO);
    let bo_binding = bound(&set);
    assert_ne!(bo_binding, ann_binding);
    host.provider.consent("b-1", &lure, true);
    let followed = callback("b-1", &lure, Some(&ann_binding));
    assert_eq!(
        location(&followed),
        "/settings/integrations?error=grant_other_browser"
    );
    assert_eq!(followed.code.as_deref(), Some("grant_other_browser"));
    assert_eq!(owners(), [ANN], "nothing kept under Bo's record");
    assert_eq!(exchanges(), 1, "the provider was never asked");
    let after = callback("b-1", &lure, Some(&bo_binding));
    assert_eq!(
        location(&after),
        "/settings/integrations?error=grant_failed"
    );
    assert_eq!(owners(), [ANN]);

    // A browser that brings no binding cookie back, or another value, is
    // refused alike.
    for brought in [None, Some("0f".repeat(32))] {
        let (lure, _) = begin(from_browser(bo, Some(&bo_binding)), BO);
        host.provider.consent("b-2", &lure, true);
        let back = callback("b-2", &lure, brought.as_deref());
        assert_eq!(
            location(&back),
            "/settings/integrations?error=grant_other_browser",
            "{brought:?}"
        );
    }
    assert_eq!(owners(), [ANN]);
    assert_eq!(exchanges(), 1);

    // A browser that already holds a binding cookie keeps it, so two
    // connections started at once both complete there.
    let (first, set) = begin(from_browser(bo, Some(&bo_binding)), BO);
    assert_eq!(bound(&set), bo_binding);
    let (second, set) = begin(from_browser(bo, Some(&bo_binding)), BO);
    assert_eq!(bound(&set), bo_binding);
    host.provider.consent("b-3", &first, true);
    host.provider.consent("b-4", &second, true);
    assert_eq!(
        location(&callback("b-3", &first, Some(&bo_binding))),
        "/settings/integrations"
    );
    assert_eq!(
        location(&callback("b-4", &second, Some(&bo_binding))),
        "/settings/integrations"
    );
    assert_eq!(owners(), [ANN, BO]);
    assert_eq!(exchanges(), 3);
    // Bo disconnects, for what follows.
    let ended = json_post(
        "/connections/calendar/disconnect",
        with_token(&bo_token),
        json!({ "owner": BO }),
    );
    assert_eq!(ended.status, 204);
    assert_eq!(owners(), [ANN]);

    // Bo starts with an API token instead, and Ann follows the consent
    // address. The callback can't tell whose browser came back, so it
    // keeps nothing: it redirects with a completion code. Ann's page
    // posting that code with Ann's own session is refused, keeping nothing,
    // and uses the code up, so Bo can't complete it either.
    let (lure, set) = begin(with_token(&bo_token), BO);
    assert!(
        set.is_empty(),
        "an API token's start sets no cookie: {set:?}"
    );
    host.provider.consent("b-5", &lure, true);
    let followed = callback("b-5", &lure, Some(&ann_binding));
    let code = completion_of(&followed);
    assert_eq!(owners(), [ANN]);
    assert_eq!(exchanges(), 3);
    let anns = complete(from_browser(ann, Some(&ann_binding)), &code);
    assert_eq!(refused(&anns), grant_failed);
    let anns_token = complete(with_token(&ann_token), &code);
    assert_eq!(refused(&anns_token), grant_failed);
    let bos = complete(with_token(&bo_token), &code);
    assert_eq!(refused(&bos), grant_failed, "used up");
    assert_eq!(owners(), [ANN]);
    assert_eq!(exchanges(), 3, "the provider was never asked");

    // Only the same API token completes, not another of Bo's own.
    let (asked, _) = begin(with_token(&bo_token), BO);
    host.provider.consent("b-6", &asked, true);
    let code = completion_of(&callback("b-6", &asked, None));
    let other = complete(with_token(&bo_other), &code);
    assert_eq!(refused(&other), grant_failed);
    assert_eq!(owners(), [ANN]);
    let (asked, _) = begin(with_token(&bo_token), BO);
    host.provider.consent("b-7", &asked, true);
    let code = completion_of(&callback("b-7", &asked, None));
    let completed = complete(with_token(&bo_token), &code);
    assert_eq!(completed.status, 204, "{:?}", completed.code);
    assert_eq!(owners(), [ANN, BO]);
    assert_eq!(exchanges(), 4);
    // A code works once.
    let again = complete(with_token(&bo_token), &code);
    assert_eq!(refused(&again), grant_failed);
    assert_eq!(exchanges(), 4);

    // A completion code lasts five minutes, and is kept only as its digest,
    // the provider's code only sealed.
    let (asked, _) = begin(with_token(&bo_token), BO);
    host.provider.consent("b-8-code", &asked, true);
    let code = completion_of(&callback("b-8-code", &asked, None));
    let dumped = super::deployable::rows(
        &url,
        "SELECT string_agg(t::text, ' ') FROM (SELECT \"completion\", encode(\"verifier\", 'escape') AS v, encode(\"code\", 'escape') AS c FROM \"jadpo_grant_completions\") t",
    );
    let dumped = format!("{dumped:?}");
    assert!(!dumped.contains(&code), "{dumped}");
    assert!(!dumped.contains("b-8-code"), "{dumped}");
    host.now.set(T0 + 6 * MINUTE);
    let late = complete(with_token(&bo_token), &code);
    assert_eq!(refused(&late), grant_failed);
    assert_eq!(exchanges(), 4);
    // Nothing is kept for a body that isn't one completion code.
    for body in [
        json!({}),
        json!({ "completion": "" }),
        json!({ "completion": code, "owner": BO }),
    ] {
        let malformed = json_post(
            "/connections/calendar/complete",
            with_token(&bo_token),
            body,
        );
        assert_eq!(malformed.status, 400, "{:?}", malformed.code);
    }
    // Nothing the binding or completion was made of reached a log.
    let logged = host.logged.borrow().join("\n");
    assert!(!logged.contains(&ann_binding), "{logged}");
    assert!(!logged.contains(&code), "{logged}");
}
